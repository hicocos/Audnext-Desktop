//! Only combine authenticated results from one account and library. A slow
//! section must not delay usable books or turn a temporary outage into an
//! empty shelf. A permission failure still invalidates the entire page.
use super::*;
use crate::reader::pending::Pending;
use audnext_site::{Home, media::retryable, sync::MISSING};

pub(super) struct Feed {
    library: Option<Uuid>,
    started: Instant,
    listening: Option<Books>,
    overview: Option<Home>,
    recent_get: Option<Pending<Books>>,
    overview_get: Option<Pending<Home>>,
}
impl Feed {
    fn loading(&self) -> bool {
        self.recent_get.is_some() || self.overview_get.is_some()
    }
    fn ready(&self) -> bool {
        self.recent_get.as_ref().is_some_and(Pending::ready)
            || self.overview_get.as_ref().is_some_and(Pending::ready)
    }
    fn start_missing(&mut self, reader: &Reader) -> Result<()> {
        let session = reader.session.as_ref().ok_or(SIGN_IN)?;
        let library = self.library;
        if self.listening.is_none() {
            let account = session.clone();
            self.recent_get = Some(Pending::start(&reader.rt, |cancel| async move {
                let live = || cancel.check();
                MediaReader::interruptible(&account, &live)
                    .home_listening(library, PAGE_SIZE)
                    .await
            }));
        }
        if self.overview.is_none() {
            let account = session.clone();
            self.overview_get = Some(Pending::start(&reader.rt, |cancel| async move {
                let live = || cancel.check();
                MediaReader::interruptible(&account, &live)
                    .home_overview(library)
                    .await
            }));
        }
        Ok(())
    }
}

impl Reader {
    pub fn home_status(&self) -> i32 {
        match &self.browse.feed {
            Some(feed) if feed.ready() => 2,
            Some(feed) if feed.loading() => 1,
            _ => 0,
        }
    }

    pub(super) fn home_books(&mut self, fresh: bool, request: &PageRequest) -> Result<Books> {
        if !self.browse.modern {
            self.browse.counts.clear();
            return self.read_page(request, async |r| r.shelf(PAGE_SIZE).await);
        }
        let library = self.browse.selected.as_ref().map(|v| v.library_id);
        let previous = self.browse.feed.take().filter(|f| {
            f.library == library && f.started.elapsed() < AGE && (!fresh || !f.loading())
        });
        let continuing = previous.is_some() && !fresh;
        let mut feed = previous.unwrap_or_else(|| Feed {
            library,
            started: Instant::now(),
            listening: if fresh {
                None
            } else {
                self.browse
                    .get(&Key::first(Section::Listening))
                    .map(|p| p.books.clone())
            },
            overview: None,
            recent_get: None,
            overview_get: None,
        });
        if !continuing {
            self.thumbnails.reset();
            feed.start_missing(self)?;
        }

        // Coalesce normal pairs into a single paint. Wait for the first
        // successful result, then allow at most 60 ms for its peer.
        let mut until = continuing.then(Instant::now);
        let mut failure = None;
        let mut old_site = false;
        while feed.loading() {
            request.check()?;
            if feed.overview.is_some() || feed.listening.is_some() {
                until.get_or_insert_with(|| Instant::now() + Duration::from_millis(60));
            }
            let now = Instant::now();
            let tick = now + Duration::from_millis(20);
            let wait = Some(until.map_or(tick, |end| end.min(tick)));
            if let Some(reply) = Pending::collect(&mut feed.recent_get, wait) {
                match reply {
                    Ok(books) => {
                        self.browse.set(Key::first(Section::Listening), &books);
                        feed.listening = Some(books);
                    }
                    Err(e) if retryable(e) => failure = Some(e),
                    Err(e) => return Err(e),
                }
            }
            if let Some(reply) = Pending::collect(&mut feed.overview_get, wait) {
                match reply {
                    Ok(overview) => feed.overview = Some(overview),
                    Err(MISSING) if library.is_none() => old_site = true,
                    Err(e) if retryable(e) => failure = Some(e),
                    Err(e) => return Err(e),
                }
            }
            if !old_site && until.is_some_and(|end| Instant::now() >= end) {
                break;
            }
        }
        request.check()?;
        if !self.active() {
            return Err(SIGN_IN);
        }
        if old_site {
            self.thumbnails.reset();
            self.browse.counts.clear();
            return self.read_page(request, async |r| r.shelf(PAGE_SIZE).await);
        }
        if feed.listening.is_none() && feed.overview.is_none() {
            return Err(failure.unwrap_or(INVALID_PAGE));
        }
        let overview = feed
            .overview
            .clone()
            .unwrap_or_else(|| Home::partial(library));
        let empty = Books {
            items: Vec::new(),
            next: None,
            numbers: None,
        };
        let (home, mut counts) =
            overview.compose(library, feed.listening.as_ref().unwrap_or(&empty))?;
        if feed.listening.is_none() || feed.overview.is_none() {
            let section = if feed.listening.is_none() {
                "接着听"
            } else {
                "书库概览"
            };
            let state = if feed.loading() {
                "加载中…"
            } else {
                "暂不可用，点刷新重试"
            };
            if !counts.is_empty() {
                counts.push_str("  ·  ");
            }
            counts.push_str(section);
            counts.push_str(state);
            self.browse.feed = Some(feed);
        } else if self.browse.remember_home
            && let Some(c) = &self.artwork
        {
            let titles = home
                .items
                .iter()
                .filter(|book| book.home_group == audnext_site::HomeGroup::New)
                .take(5)
                .map(|book| {
                    book.title
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(22)
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
                .join("\n");
            let _ = c.save_home(&self.home_scope(), &counts, &titles);
        }
        self.browse.counts = counts;
        Ok(home)
    }
}
