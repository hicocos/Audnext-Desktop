//! A short-lived catalog cache belongs to one signed-in reader and library.
//! Cursors stay opaque. Only an identical page can reuse the native view.
use super::*;
use std::{
    collections::VecDeque,
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

const AGE: Duration = Duration::from_secs(30);
const MAX_PAGES: usize = 8;
const MIX: u32 = 4096;
const UNHEARD: u32 = 8192;
static NEXT_PAGE: AtomicU64 = AtomicU64::new(1);

#[derive(PartialEq, Eq)]
struct Key {
    section: Section,
    options: u32,
    contributor: Option<Contributor>,
    query: String,
    cursor: Option<String>,
}
impl Key {
    fn first(section: Section) -> Self {
        Self {
            section,
            options: 0,
            contributor: None,
            query: String::new(),
            cursor: None,
        }
    }
}
struct Cached {
    when: Instant,
    key: Key,
    books: Books,
    token: u64,
}

/// An explicit Back may restore the original shelf and then a directory
/// nested in a search. Save only opaque cursors, never old result rows.
struct Trail {
    section: Section,
    contributor: Option<Contributor>,
    query: String,
    filter: u32,
    cursors: Vec<String>,
}
#[derive(Default)]
pub(super) struct Browse {
    pages: VecDeque<Cached>,
    trails: VecDeque<Trail>,
    pub contributor: Option<Contributor>,
    pub options: u32,
    pub selected: Option<audnext_site::Library>,
    pub counts: String,
    pub recent: bool,
    pub remember_home: bool,
    pub token: u64,
    mix: Uuid,
}
impl Browse {
    pub fn leave_page(&mut self, page: &mut Pages) {
        let Some((section, query)) = page.scope.take() else {
            return;
        };
        if page.index == 0
            || page.cursors.is_empty()
            || section == Section::Downloads
            || page.link.is_some()
            || (!query.is_empty() && self.options & search::PEOPLE == 0)
        {
            return;
        }
        let filter = self.options;
        self.trails.retain(|p| {
            p.section != section
                || p.contributor != self.contributor
                || p.filter != filter
                || p.query != query
        });
        self.trails.push_front(Trail {
            section,
            contributor: self.contributor,
            query,
            filter,
            cursors: std::mem::take(&mut page.cursors),
        });
        self.trails.truncate(3);
    }
    fn restore(
        &mut self,
        page: &mut Pages,
        section: Section,
        query: &str,
        filter: u32,
        index: usize,
        contributor: Option<Contributor>,
    ) -> bool {
        if self.contributor == contributor
            && self.options == filter
            && page.cursor(section, query, index).is_ok()
        {
            return true;
        }
        let Some(i) = self.trails.iter().position(|p| {
            p.section == section
                && p.contributor == contributor
                && p.filter == filter
                && p.query == query
                && index <= p.cursors.len()
        }) else {
            return false;
        };
        let trail = self.trails.remove(i).unwrap();
        *page = Pages {
            scope: Some((section, trail.query)),
            cursors: trail.cursors,
            ..Default::default()
        };
        self.contributor = contributor;
        self.options = filter;
        true
    }
    pub fn forget_paths(&mut self) {
        self.trails.clear();
        self.contributor = None;
    }
    pub fn completion_revision(&self, item: Uuid) -> Option<i64> {
        self.pages
            .iter()
            .flat_map(|p| &p.books.items)
            .filter(|b| b.id == item)
            .filter_map(|b| b.completion_revision)
            .max()
    }
    pub fn clear_pages(&mut self) {
        self.pages.clear();
        self.token = 0;
    }
    fn get(&self, key: &Key) -> Option<&Cached> {
        self.pages
            .iter()
            .find(|p| p.key == *key && p.when.elapsed() < AGE)
    }
    fn set(&mut self, key: Key, books: &Books) -> u64 {
        self.pages
            .retain(|p| p.key != key && p.when.elapsed() < AGE);
        // A server can return very long metadata. Keep a hard bound on the
        // extra copies retained by the navigation cache.
        if books
            .items
            .iter()
            .map(|b| b.title.len() + b.subtitle.len() + b.byline.as_ref().map_or(0, String::len))
            .sum::<usize>()
            > 512 * 1024
        {
            return 0;
        }
        let token = NEXT_PAGE.fetch_add(1, Ordering::Relaxed);
        self.pages.push_front(Cached {
            when: Instant::now(),
            key,
            books: books.clone(),
            token,
        });
        self.pages.truncate(MAX_PAGES);
        token
    }
}
// Relevance is specific to keyword searches. Keep the ordinary browsing
// order when clearing a search or when an older site lacks newest-first.
fn order(saved: &str, search: bool, recent: bool) -> u32 {
    match saved {
        "title" => 4,
        "recent" if recent => 16,
        "recent:relevance" if recent && !search => 16,
        _ if search => 0,
        _ => 4,
    }
}

impl Reader {
    pub(super) fn home_scope(&self) -> String {
        self.browse
            .selected
            .as_ref()
            .map(|v| v.library_id.to_string())
            .unwrap_or_default()
    }
    pub(super) fn home_preview(&self) -> panels::Panel {
        let mut preview = panels::Panel::default();
        if !self.offline
            && self.browse.remember_home
            && self.browse.get(&Key::first(Section::Home)).is_none()
            && let Some((counts, titles)) = self
                .artwork
                .as_ref()
                .and_then(|c| c.home(&self.home_scope()))
        {
            preview.title = counts;
            preview.note = if titles.is_empty() {
                "正在更新首页…".into()
            } else {
                format!("最近入库  ·  正在更新\n\n{titles}")
            };
        }
        preview
    }
    fn preferred_order(&self, query: &str, options: u32, index: usize, works: bool) -> Result<u32> {
        let searching = !query.is_empty();
        // Returning to a cursor requires the original sort. An order chosen in
        // search or inside a contributor's works must not rewrite its parent.
        let key = match (works, searching) {
            (false, false) => "browse.catalog_sort",
            (false, true) => "browse.results_sort",
            (true, false) => "browse.works_sort",
            (true, true) => "browse.works_results_sort",
        };
        if options & 64 != 0 {
            if index != 0 {
                return Err(INVALID_PAGE);
            }
            let saved = match options & 20 {
                0 if searching => "relevance",
                4 => "title",
                16 if self.browse.recent => "recent",
                _ => return Err(INVALID_PAGE),
            };
            self.prefer(key, saved)?;
            return Ok(order(saved, searching, self.browse.recent));
        }
        let mut saved = self.preference(key)?;
        if saved.is_empty() {
            // 0.3 had a single choice, optionally suffixed with :relevance.
            saved = self.preference("browse.sort")?;
        }
        Ok(order(&saved, searching, self.browse.recent))
    }
    pub(super) fn fetch(
        &mut self,
        section: Section,
        query: &str,
        index: usize,
        options: u32,
        contributor: Option<Contributor>,
    ) -> Result<Books> {
        let discovery = options & (MIX | UNHEARD);
        let filter = if discovery != 0 {
            if !matches!(discovery, MIX | UNHEARD)
                || section != Section::Catalog
                || !query.is_empty()
                || contributor.is_some()
                || options & search::PEOPLE != 0
            {
                return Err(INVALID_PAGE);
            }
            discovery
        } else if section == Section::Catalog {
            if options & super::search::PEOPLE != 0 {
                let mode = options & super::search::PEOPLE;
                if mode == super::search::PEOPLE {
                    return Err(INVALID_PAGE);
                }
                mode
            } else if options & 96 != 0 {
                options & 3 | self.preferred_order(query, options, index, contributor.is_some())?
            } else {
                options & 23
            }
        } else {
            0
        };
        let fresh = options & 8 != 0;
        if index > 0 {
            if options & search::RETURN != 0
                && !self
                    .browse
                    .restore(&mut self.pages, section, query, filter, index, contributor)
            {
                // The browsing order may have changed while searching.
                return Err(audnext_site::BAD_QUERY);
            }
            if self.browse.options != filter || self.browse.contributor != contributor {
                return Err(INVALID_PAGE);
            }
        }
        self.browse.contributor = contributor;
        self.browse.options = filter;
        let cursor = self.pages.cursor(section, query, index)?.map(str::to_owned);
        let key = Key {
            section,
            options: filter,
            contributor,
            query: query.to_owned(),
            cursor,
        };
        if !fresh && let Some(cached) = self.browse.get(&key) {
            let books = cached.books.clone();
            self.browse.token = cached.token;
            return Ok(books);
        }
        if fresh && index == 0 {
            self.browse.pages.retain(|p| {
                p.key.section != section || p.key.options & (MIX | UNHEARD) != discovery
            });
        }
        let result = if discovery != 0 {
            if discovery == MIX && (self.browse.mix.is_nil() || (index == 0 && fresh)) {
                self.browse.mix = Uuid::new_v4();
            }
            self.discover_books(discovery == MIX, key.cursor.as_deref())
        } else if section == Section::Home {
            let cached = (!fresh)
                .then(|| {
                    self.browse
                        .get(&Key::first(Section::Listening))
                        .map(|p| p.books.clone())
                })
                .flatten();
            let ((home, counts), continue_page) = self.online(async |s| {
                // Early installations without the public site description only
                // expose the original reader endpoints.
                if s.rules().name.is_none() {
                    return Ok((
                        (
                            s.books(Section::Shelf, "", None, PAGE_SIZE).await?,
                            String::new(),
                        ),
                        None,
                    ));
                }
                let fetched = cached.is_none();
                let recent = if let Some(page) = cached {
                    page
                } else {
                    s.books(Section::Listening, "", None, PAGE_SIZE).await?
                };
                let data = match s.home(&recent).await {
                    Ok(v) => v,
                    Err(audnext_site::sync::MISSING) => (
                        s.books(Section::Shelf, "", None, PAGE_SIZE).await?,
                        String::new(),
                    ),
                    Err(e) => return Err(e),
                };
                Ok((data, fetched.then_some(recent)))
            })?;
            if self.browse.remember_home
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
            if let Some(recent) = continue_page {
                self.browse.set(Key::first(Section::Listening), &recent);
            }
            Ok(home)
        } else if let Some(kind) = super::search::people_kind(filter) {
            self.online(async |s| {
                let page = s
                    .people(kind, query, key.cursor.as_deref().unwrap_or_default())
                    .await?;
                Ok(Books {
                    items: page
                        .items
                        .into_iter()
                        .map(|e| audnext_site::Book {
                            home_group: Default::default(),
                            portrait: e.portrait,
                            byline: None,
                            completed: false,
                            duration_ms: None,
                            id: e.entity_id,
                            title: e.name,
                            subtitle: format!("{} 本作品", e.item_count),
                            favorite: None,
                            completion_revision: None,
                            resume: None,
                            quick_play: false,
                            cover: None,
                        })
                        .collect(),
                    next: page.next,
                    numbers: page.numbers,
                })
            })
        } else {
            self.online(async |s| {
                let limit = if section == Section::Catalog {
                    24
                } else {
                    PAGE_SIZE
                };
                s.filtered_by(
                    section,
                    query,
                    key.cursor.as_deref(),
                    limit,
                    filter,
                    contributor,
                )
                .await
            })
        };
        if let Ok(books) = &result {
            self.browse.token = self.browse.set(key, books);
        }
        if result.is_err() {
            self.browse.clear_pages()
        }
        result
    }
}

impl Reader {
    // The native discovery page uses the same selection, cache, cover,
    // paging and playback paths as other book grids. Only its source differs.
    fn discover_books(&mut self, mix: bool, cursor: Option<&str>) -> Result<Books> {
        let (kind, anchor) = match cursor {
            None => ("new", ""),
            Some(value) => value.split_once('/').ok_or(INVALID_PAGE)?,
        };
        if kind != "new" && !(mix && kind == "any") {
            return Err(INVALID_PAGE);
        }
        let mut result = self.online(async |s| {
            let mut source = kind;
            let mut books = s.related(source, None, anchor).await?;
            if mix && cursor.is_none() && books.items.is_empty() {
                source = "any";
                books = s.related(source, None, "").await?;
            }
            // Never send a fallback cursor to the unheard query, or vice versa.
            books.next = books.next.map(|opaque| format!("{source}/{opaque}"));
            Ok(books)
        })?;
        if mix {
            let seed = self.browse.mix.to_string();
            result
                .items
                .sort_by_cached_key(|book| device_key(&seed, &book.id.to_string()));
        }
        Ok(result)
    }

    fn layout_section(&self) -> Result<usize> {
        let scope = self.pages.scope.as_ref().ok_or(INVALID_PAGE)?.0;
        Ok(match scope {
            Section::Shelf => 0,
            Section::Listening => 1,
            Section::Catalog => 2,
            Section::Downloads => 3,
            Section::Home => 4,
        })
    }
    fn layout_key(&self, section: usize) -> String {
        if section == 2 {
            if self.browse.options & (MIX | UNHEARD) != 0 {
                return "grid.discovery".into();
            }
            let searching = self.pages.link.is_some()
                || self
                    .pages
                    .scope
                    .as_ref()
                    .is_some_and(|(_, query)| !query.is_empty());
            return if searching {
                "grid.results"
            } else {
                "grid.catalog"
            }
            .into();
        }
        format!("grid.{section}")
    }
    pub fn grid_layout(&self) -> bool {
        let Ok(section) = self.layout_section() else {
            return false;
        };
        if section == 2 && self.people_scope() != 0 {
            return false;
        }
        let key = self.layout_key(section);
        // Before 0.4 search and browse shared a setting. Use a prior
        // explicit choice until this particular view is changed.
        let choice = |key: &str| match self.preference(key).ok()?.as_str() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        };
        choice(&key)
            .or_else(|| {
                if section == 2 && key != "grid.discovery" {
                    choice("grid.2")
                } else {
                    None
                }
            })
            .unwrap_or(true)
    }
    pub(super) fn set_layout(&mut self, key: &str, section: i64) -> Result<panels::Panel> {
        if self.layout_section()? as i64 != section || (section == 2 && self.people_scope() != 0) {
            return Err(INVALID_PAGE);
        }
        let view = self.layout_key(section as usize);
        if matches!(key, "0" | "1") {
            self.prefer(&view, key)?;
        } else if section == 2
            && let Some(width) = key.strip_prefix("cover.")
        {
            self.choose_grid(&view, width.parse().map_err(|_| INVALID_PAGE)?)?;
        } else {
            return Err(INVALID_PAGE);
        }
        self.thumbnails.reset();
        Ok(panels::Panel {
            navigate: "layout".into(),
            flags: i32::from(key != "0"),
            value: section,
            ..Default::default()
        })
    }
    pub fn library_name(&self) -> &str {
        self.browse
            .selected
            .as_ref()
            .map_or("全部书库", |v| v.name.as_str())
    }
    pub fn library_counts(&self) -> &str {
        &self.browse.counts
    }
    pub fn has_recent_sort(&self) -> bool {
        self.browse.recent && !self.offline
    }

    pub(super) fn load_library(&mut self) {
        if self.offline {
            return;
        }
        let Ok(key) = self.preference("browse.library") else {
            return;
        };
        let Ok(saved) = Uuid::parse_str(&key) else {
            return;
        };
        if let Ok(libraries) = self.online(async |s| s.libraries().await) {
            let active = libraries.into_iter().find(|v| v.library_id == saved);
            if active.is_none() {
                let _ = self.prefer("browse.library", "");
            }
            let _ = self.change_library(active);
        }
    }

    pub(super) fn change_library(&mut self, selected: Option<audnext_site::Library>) -> Result<()> {
        let id = selected.as_ref().map(|v| v.library_id);
        self.prefer(
            "browse.library",
            &id.map(|v| v.to_string()).unwrap_or_default(),
        )?;
        self.online(async |s| {
            s.scope(id);
            Ok(())
        })?;
        self.thumbnails.reset();
        self.navigation = Default::default();
        self.pages = Pages::default();
        self.browse.clear_pages();
        self.browse.forget_paths();
        self.browse.counts.clear();
        self.discovery = Default::default();
        self.browse.selected = selected;
        Ok(())
    }

    pub(super) fn scope_panel(&mut self, action: &str, key: &str) -> Result<panels::Panel> {
        use panels::{Command, Entry, Panel};
        let libraries = self.online(async |s| s.libraries().await)?;
        if action == "library.select" {
            let selected = if key.is_empty() {
                None
            } else {
                let id = library::id(key)?;
                Some(
                    libraries
                        .into_iter()
                        .find(|v| v.library_id == id)
                        .ok_or("这座书库已不可用，请刷新重试")?,
                )
            };
            self.change_library(selected)?;
            return Ok(Panel {
                navigate: "library".into(),
                title: self.library_name().into(),
                ..Default::default()
            });
        }
        let selected = self.browse.selected.as_ref().map(|v| v.library_id);
        let mut p = Panel {
            title: "选择书库".into(),
            note: "影响首页、在听、书库和发现。收藏与本机下载始终显示当前账号的全部记录。".into(),
            ..Default::default()
        };
        p.rows.push(Entry {
            title: "全部书库".into(),
            info: format!("可访问 {} 个书库", libraries.len()),
            flags: i32::from(selected.is_none()),
            actions: vec![Command::new(
                if selected.is_none() {
                    "✓ 已选"
                } else {
                    "使用全部书库"
                },
                "library.select",
            )],
            ..Default::default()
        });
        for v in libraries {
            let chosen = selected == Some(v.library_id);
            let state = match v.availability.as_str() {
                "online" => "在线",
                "degraded" => "部分资源不可用",
                "offline" => "离线",
                _ => "状态未知",
            };
            p.rows.push(Entry {
                title: v.name,
                info: state.into(),
                flags: chosen.into(),
                actions: vec![
                    Command::new(if chosen { "✓ 已选" } else { "切换书库" }, "library.select")
                        .key(v.library_id),
                ],
                ..Default::default()
            });
        }
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_relevance_preserves_browsing_order() {
        assert_eq!(order("", false, true), 4);
        assert_eq!(order("", true, true), 0);
        assert_eq!(order("title", true, true), 4);
        assert_eq!(order("recent", true, true), 16);
        assert_eq!(order("recent:relevance", true, true), 0);
        assert_eq!(order("recent:relevance", false, true), 16);
        assert_eq!(order("recent", false, false), 4);
        assert_eq!(order("recent", true, false), 0);
    }
}
