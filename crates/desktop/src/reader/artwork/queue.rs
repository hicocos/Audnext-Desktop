//! Native clients request an image, then poll it without holding up player
//! controls. One task per account submits at most one authorized GET at once.
//! Changing the page drops the response channels. It does not cancel a token
//! rotation or write a stale response to another page's cache.
use super::*;
use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
};
use tokio::sync::{mpsc, oneshot};

struct Work {
    cover: Thumbnail,
    side: u32,
    cached: Option<Hit>,
    visible: Arc<AtomicBool>,
    answer: oneshot::Sender<Result<Picture>>,
}
enum Picture {
    Cached(Vec<u8>),
    Decoded(Vec<u8>, Option<String>),
    Local(Vec<u8>),
    Deferred,
}
struct Pending {
    panel: bool,
    item: Uuid,
    side: u32,
    resource: String,
    visible: Arc<AtomicBool>,
    answer: oneshot::Receiver<Result<Picture>>,
}
struct Worker {
    inbox: mpsc::UnboundedSender<Work>,
    task: tokio::task::JoinHandle<()>,
}
#[derive(Default)]
pub(in crate::reader) struct Thumbnails {
    worker: Option<Worker>,
    pending: HashMap<u64, Pending>,
    books: HashMap<String, (Uuid, Cover)>,
}

impl Thumbnails {
    pub(in crate::reader) fn reset(&mut self) {
        self.pending.clear();
        self.books.clear();
    }

    pub(in crate::reader) fn reading(&mut self, page: &mut Panel, offline: bool) {
        self.pending.retain(|_, task| !task.panel);
        self.books.clear();
        if offline {
            return;
        }
        let scope = Uuid::new_v4();
        for paper in page.rows.iter_mut().filter_map(|row| row.paper.as_mut()) {
            if paper.cover.is_empty()
                && let Some((id, cover)) = paper.online.take()
            {
                let key = format!("reading/{scope}/{id}");
                self.books.insert(key.clone(), (id, cover));
                paper.cover = key;
            }
        }
    }

    pub(in crate::reader) fn close(&mut self, rt: &Runtime) {
        self.reset();
        if let Some(worker) = self.worker.take() {
            drop(worker.inbox);
            let _ = rt.block_on(worker.task);
        }
    }
}

impl Worker {
    fn new(rt: &Runtime, session: Arc<Mutex<Session>>) -> Self {
        let (inbox, mut jobs) = mpsc::unbounded_channel::<Work>();
        let task = rt.spawn(async move {
            while let Some(job) = jobs.recv().await {
                if job.answer.is_closed() {
                    continue;
                }
                let data = {
                    let mut account = session.lock().await;
                    if job.answer.is_closed() {
                        continue;
                    }
                    if !job.visible.load(Ordering::Acquire) && !downloads::network::unmetered() {
                        let _ = job.answer.send(Ok(Picture::Deferred));
                        continue;
                    }
                    let tag = job.cached.as_ref().map(|hit| hit.tag.as_str());
                    match &job.cover {
                        Thumbnail::Jacket(cover) => account.artwork(cover, job.side, tag).await,
                        Thumbnail::Portrait(id) => account
                            .portrait(*id)
                            .await
                            .map(|data| Artwork::Fresh { data, etag: None }),
                    }
                };
                if job.answer.is_closed() {
                    continue;
                }
                // The session lock has been released before rasterizing.
                let picture = match data {
                    Ok(Artwork::Current) => job
                        .cached
                        .map(|hit| Picture::Cached(hit.png))
                        .ok_or(UNAVAILABLE),
                    Ok(Artwork::Fresh { data, etag }) => {
                        let side = job.side;
                        tokio::task::spawn_blocking(move || album::png(data, side))
                            .await
                            .unwrap_or(Err(UNAVAILABLE))
                            .map(|png| match job.cover {
                                Thumbnail::Jacket(_) => Picture::Decoded(png, etag),
                                // Portraits are transient and never share a cover cache key.
                                Thumbnail::Portrait(_) => Picture::Local(png),
                            })
                    }
                    Err(error) => Err(error),
                };
                let _ = job.answer.send(picture);
            }
        });
        Self { inbox, task }
    }
}

impl Reader {
    pub fn warm_home(&mut self) {
        if !matches!(self.pages.scope, Some((Section::Home, _)))
            || self.pages.index != 0
            || !downloads::network::unmetered()
            || !self.artwork.as_ref().is_some_and(|c| c.enabled)
        {
            return;
        }
        for id in self.pages.first_row.clone() {
            let _ = self.enqueue_thumbnail(id, false, None);
        }
    }

    pub fn request_thumbnail(&mut self, item: &str) -> Result<u64> {
        self.discard_expired();
        if item.starts_with("reading/") && self.active() && !self.offline {
            let (id, cover) = self.thumbnails.books.get(item).ok_or(INVALID_PAGE)?.clone();
            return self.queue_picture(id, Some(Thumbnail::Jacket(cover)), true, true, None);
        }
        self.enqueue_thumbnail(Uuid::parse_str(item).map_err(|_| INVALID_PAGE)?, true, None)
    }

    fn enqueue_thumbnail(&mut self, item: Uuid, visible: bool, reuse: Option<u64>) -> Result<u64> {
        let cover = self
            .pages
            .items
            .iter()
            .find(|(id, _)| *id == item)
            .map(|(_, c)| c)
            .ok_or(INVALID_PAGE)?;
        self.queue_picture(item, cover.clone(), false, visible, reuse)
    }
    fn queue_picture(
        &mut self,
        item: Uuid,
        cover: Option<Thumbnail>,
        panel: bool,
        visible: bool,
        reuse: Option<u64>,
    ) -> Result<u64> {
        let side = if !panel && self.grid_layout() {
            240
        } else {
            120
        };
        if let Some((&ticket, task)) = self
            .thumbnails
            .pending
            .iter()
            .find(|(_, task)| task.item == item && task.side == side && task.panel == panel)
        {
            if visible {
                task.visible.store(true, Ordering::Release);
            }
            return Ok(ticket);
        }
        if self.thumbnails.pending.len() >= PAGE_SIZE + 5 {
            return Err(UNAVAILABLE);
        }
        let (tx, answer) = oneshot::channel();
        let visible = Arc::new(AtomicBool::new(visible));
        let mut resource = String::new();
        if !panel && matches!(self.pages.scope, Some((Section::Downloads, _))) {
            let bytes = self
                .downloads
                .as_ref()
                .ok_or(SIGN_IN)?
                .catalog
                .artwork(item)?
                .ok_or("暂无封面")?;
            let _ = tx.send(Ok(Picture::Local(bytes)));
        } else {
            let cover = cover.ok_or("暂无封面")?;
            let cached = if let Thumbnail::Jacket(c) = &cover {
                resource = format!("{}/{}", c.media_version_id, c.resource_id);
                self.artwork
                    .as_ref()
                    .and_then(|cache| cache.lookup(&item.to_string(), side, &resource))
            } else {
                None
            };
            let session = self.session.as_ref().ok_or(SIGN_IN)?;
            let worker = self
                .thumbnails
                .worker
                .get_or_insert_with(|| Worker::new(&self.rt, session.clone()));
            worker
                .inbox
                .send(Work {
                    cover,
                    side,
                    cached,
                    visible: visible.clone(),
                    answer: tx,
                })
                .map_err(|_| UNAVAILABLE)?;
        }
        let token = reuse.unwrap_or_else(|| (Uuid::new_v4().as_u128() as u64).max(1));
        self.thumbnails.pending.insert(
            token,
            Pending {
                panel,
                item,
                side,
                resource,
                visible,
                answer,
            },
        );
        Ok(token)
    }

    pub fn poll_thumbnail(&mut self, token: u64) -> Result<Option<Vec<u8>>> {
        self.discard_expired();
        if !self.active() {
            return Err(SIGN_IN);
        }
        let task = self
            .thumbnails
            .pending
            .get_mut(&token)
            .ok_or(INVALID_PAGE)?;
        let result = match task.answer.try_recv() {
            Err(oneshot::error::TryRecvError::Empty) => return Ok(None),
            Err(_) => Err(UNAVAILABLE),
            Ok(result) => result,
        };
        let Pending {
            item,
            side,
            resource,
            ..
        } = self.thumbnails.pending.remove(&token).ok_or(INVALID_PAGE)?;
        let key = item.to_string();
        match result {
            Ok(Picture::Local(data)) => Ok(Some(data)),
            Ok(Picture::Cached(png)) => {
                if let Some(cache) = &self.artwork {
                    cache.touch(&key, side);
                }
                Ok(Some(png))
            }
            Ok(Picture::Decoded(png, tag)) => {
                if let Some(cache) = &mut self.artwork {
                    if let Some(tag) = tag {
                        let _ = cache.save(&key, side, &resource, &tag, &png);
                    } else {
                        cache.remove(&key);
                    }
                }
                Ok(Some(png))
            }
            Ok(Picture::Deferred) => {
                // A visible request arrived after the cost check.
                self.enqueue_thumbnail(item, true, Some(token))?;
                Ok(None)
            }
            Err(error) => {
                if audnext_site::download::denied(error) && error != audnext_site::sync::MISSING {
                    self.browse.clear_pages();
                    self.browse.forget_paths();
                    self.thumbnails.reset();
                }
                if !resource.is_empty() && !audnext_site::download::unavailable(error) {
                    self.remove_artwork(item);
                }
                Err(error)
            }
        }
    }
}
