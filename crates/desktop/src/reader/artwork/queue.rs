//! Native clients request an image, then poll it without holding up player
//! controls. Four reads may overlap, but the session rotates credentials serially.
//! Changing the page drops the response channels. It does not cancel a token
//! rotation or write a stale response to another page's cache.
use super::*;
use std::{
    collections::{HashMap, VecDeque},
    sync::atomic::{AtomicBool, Ordering},
};
use tokio::sync::{mpsc, oneshot};

const PARALLEL: usize = 4;
const PAGE_BYTES: usize = 12 * 1024 * 1024;

// A row may be realized more than once on the current page, or used by
// both the banner and the wall. Only reuse an already authorized rendering
// for that page. Never reuse a no-store image, portrait or offline copy.
struct Rendering {
    item: Uuid,
    side: u32,
    resource: String,
    png: Vec<u8>,
}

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
    rendered: VecDeque<Rendering>,
    pending: HashMap<u64, Pending>,
    books: HashMap<String, (Uuid, Cover)>,
}

impl Thumbnails {
    pub(in crate::reader) fn cancel_pending(&mut self) {
        self.pending.clear();
        self.books.clear();
    }
    pub(in crate::reader) fn reset(&mut self) {
        self.cancel_pending();
        self.rendered.clear();
    }

    pub(in crate::reader) fn merge_home(&mut self, books: &Books, grid: bool) {
        let side = if grid { 240 } else { 120 };
        let resources: HashMap<_, _> = books
            .items
            .iter()
            .filter_map(|b| {
                let c = b.cover.as_ref()?;
                Some((b.id, format!("{}/{}", c.media_version_id, c.resource_id)))
            })
            .collect();
        self.books.clear();
        self.rendered
            .retain(|v| v.side == side && resources.get(&v.item) == Some(&v.resource));
        // In-flight work can be adopted, but old UI tickets must go stale.
        let old = std::mem::take(&mut self.pending);
        for job in old
            .into_values()
            .filter(|v| !v.panel && v.side == side && resources.get(&v.item) == Some(&v.resource))
        {
            self.pending
                .insert((Uuid::new_v4().as_u128() as u64).max(1), job);
        }
    }

    pub(in crate::reader) fn displayed(&self, item: Uuid, cover: &Cover) -> Option<&[u8]> {
        let resource = format!("{}/{}", cover.media_version_id, cover.resource_id);
        self.rendered
            .iter()
            .filter(|v| v.item == item && v.resource == resource)
            .max_by_key(|v| v.side)
            .map(|v| v.png.as_slice())
    }

    pub(in crate::reader) fn forget(&mut self, id: Uuid) {
        self.rendered.retain(|v| v.item != id);
        self.pending.retain(|_, v| v.item != id);
    }

    fn display(&mut self, item: Uuid, side: u32, resource: String, png: &[u8]) {
        self.rendered.retain(|v| v.item != item || v.side != side);
        let mut bytes = self.rendered.iter().map(|v| v.png.len()).sum::<usize>() + png.len();
        while bytes > PAGE_BYTES {
            let Some(oldest) = self.rendered.pop_front() else {
                return;
            };
            bytes -= oldest.png.len();
        }
        self.rendered.push_back(Rendering {
            item,
            side,
            resource,
            png: png.to_vec(),
        });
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
            let mut running = tokio::task::JoinSet::new();
            while let Some(mut job) = jobs.recv().await {
                if job.answer.is_closed() {
                    continue;
                }
                if running.len() >= PARALLEL {
                    running.join_next().await;
                }
                let session = session.clone();
                running.spawn(async move {
                    if !job.answer.is_closed() {
                        let result = job.fetch(&session).await;
                        let _ = job.answer.send(result);
                    }
                });
            }
            // Never abort an in-progress rotation when leaving an account.
            while running.join_next().await.is_some() {}
        });
        Self { inbox, task }
    }
}

impl Work {
    async fn fetch(&mut self, session: &Mutex<Session>) -> Result<Picture> {
        let check = || {
            if self.answer.is_closed() {
                Err(UNAVAILABLE)
            } else {
                Ok(())
            }
        };
        let account = MediaReader::interruptible(session, &check);
        if !self.visible.load(Ordering::Acquire) && !downloads::network::unmetered() {
            return Ok(Picture::Deferred);
        }
        let mut retry = true;
        let response = loop {
            let tag = self.cached.as_ref().map(|hit| hit.tag.as_str());
            let result = match &self.cover {
                Thumbnail::Jacket(cover) => account.artwork(cover, self.side, tag).await,
                Thumbnail::Portrait(id) => account
                    .portrait(*id)
                    .await
                    .map(|data| Artwork::Fresh { data, etag: None }),
            };
            if self.answer.is_closed() {
                return Err(UNAVAILABLE);
            }
            match result {
                Err(error)
                    if retry
                        && self.visible.load(Ordering::Acquire)
                        && audnext_site::media::retryable(error) =>
                {
                    retry = false;
                    tokio::time::sleep(Duration::from_millis(220)).await;
                    if self.answer.is_closed() {
                        return Err(UNAVAILABLE);
                    }
                }
                other => break other?,
            }
        };
        match response {
            Artwork::Current => self
                .cached
                .take()
                .map(|hit| Picture::Cached(hit.png))
                .ok_or(UNAVAILABLE),
            Artwork::Fresh { data, etag } => {
                let side = self.side;
                let png = tokio::task::spawn_blocking(move || album::png(data, side))
                    .await
                    .unwrap_or(Err(UNAVAILABLE))?;
                Ok(match self.cover {
                    Thumbnail::Jacket(_) => Picture::Decoded(png, etag),
                    Thumbnail::Portrait(_) => Picture::Local(png),
                })
            }
        }
    }
}

impl Reader {
    pub fn home_cover_retained(&self, index: usize) -> bool {
        self.active()
            && matches!(self.pages.scope, Some((Section::Home, _)))
            && self
                .pages
                .items
                .get(index)
                .is_some_and(|(item, _)| self.thumbnails.rendered.iter().any(|v| v.item == *item))
    }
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
            if let Thumbnail::Jacket(c) = &cover {
                resource = format!("{}/{}", c.media_version_id, c.resource_id);
            }
            if let Some(hit) = self
                .thumbnails
                .rendered
                .iter()
                .find(|v| v.item == item && v.side == side && v.resource == resource)
            {
                let _ = tx.send(Ok(Picture::Local(hit.png.clone())));
            } else {
                let cached = self
                    .artwork
                    .as_ref()
                    .filter(|_| !resource.is_empty())
                    .and_then(|cache| cache.lookup(&item.to_string(), side, &resource));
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
                    self.thumbnails.display(item, side, resource, &png);
                }
                Ok(Some(png))
            }
            Ok(Picture::Decoded(png, tag)) => {
                if let Some(cache) = &mut self.artwork {
                    if let Some(tag) = tag
                        && cache.enabled
                    {
                        let _ = cache.save(&key, side, &resource, &tag, &png);
                        self.thumbnails.display(item, side, resource, &png);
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
                self.invalidate_denied(error);
                if !resource.is_empty() && !audnext_site::media::retryable(error) {
                    self.remove_artwork(item);
                }
                Err(error)
            }
        }
    }
}
