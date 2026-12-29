//! Reader endpoints. Keep server cursors opaque and scope them to one query.
use super::media::Cover;
use super::*;
use reqwest::Method;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Shelf,
    Listening,
    Catalog,
    Downloads,
    Home,
}

/// A directory selection identifies a specific contributor, even with namesakes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Contributor {
    Author(Uuid),
    Narrator(Uuid),
}

/// Only the library home feed is grouped. Other pages keep their own order.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum HomeGroup {
    #[default]
    Other = 0,
    Listening = 1,
    New = 2,
    Series = 3,
}

#[derive(Clone)]
pub struct Book {
    pub home_group: HomeGroup,
    pub portrait: Option<Uuid>,
    pub byline: Option<String>,
    /// Explicit site marker. Never infer it from a rounded playback fraction.
    pub completed: bool,
    pub duration_ms: Option<u64>,
    pub id: Uuid,
    pub title: String,
    pub subtitle: String,
    // The continue endpoint does not describe whether a book is a favorite.
    pub favorite: Option<bool>,
    pub completion_revision: Option<i64>,
    pub resume: Option<(u64, u64)>,
    // A display hint only. Recheck the album and playback permission before starting.
    pub quick_play: bool,
    pub cover: Option<Cover>,
}

#[derive(Clone)]
pub struct Books {
    pub items: Vec<Book>,
    pub next: Option<String>,
    pub numbers: Option<(u64, u64)>,
}

#[derive(Deserialize)]
struct Entries<T> {
    items: Vec<T>,
    next_cursor: Option<String>,
    current_page: Option<u64>,
    total_pages: Option<u64>,
}

#[derive(Deserialize)]
struct Entry {
    item: Item,
}

#[derive(Deserialize)]
struct Item {
    item_id: Uuid,
    title: String,
    card: Card,
    cover: Option<Cover>,
    duration_ms: Option<u64>,
    availability: String,
}

#[derive(Deserialize)]
struct Card {
    authors: Vec<String>,
    narrators: Vec<String>,
    favorite: bool,
    has_audio: bool,
    completed: bool,
    completion_revision: Option<i64>,
    series_volume: Option<u32>,
    progress_ms: Option<u64>,
}

#[derive(Deserialize)]
struct Recent {
    revision: Option<i64>,
    item_id: Uuid,
    title: String,
    position: Position,
    preview: Option<Preview>,
}

#[derive(Deserialize)]
struct Position {
    book_ms: u64,
}
#[derive(Deserialize)]
struct Preview {
    cover_url: Option<String>,
    duration_ms: Option<u64>,
}

fn progress(ms: u64, duration: Option<u64>) -> String {
    if let Some(total) = duration.filter(|&d| d > 0) {
        format!("已听 {}%", ms.min(total).saturating_mul(100) / total)
    } else {
        format!("已听 {} 分钟", ms / 60_000)
    }
}

impl From<Item> for Book {
    fn from(item: Item) -> Self {
        let card = item.card;
        let byline = if item.availability != "available" || !card.has_audio {
            None
        } else if !card.authors.is_empty() {
            Some(card.authors.join("、"))
        } else if !card.narrators.is_empty() {
            Some(format!("演播 {}", card.narrators.join("、")))
        } else {
            None
        };
        let mut parts = Vec::new();
        if let Some(volume) = card.series_volume.filter(|n| (1..=1_000_000).contains(n)) {
            parts.push(format!("第 {volume} 卷"));
        }
        if !card.authors.is_empty() {
            parts.push(card.authors.join("、"));
        }
        if !card.narrators.is_empty() {
            parts.push(format!("演播 {}", card.narrators.join("、")));
        }
        if card.completed {
            parts.push("已听完".into());
        } else if let Some(ms) = card.progress_ms {
            parts.push(progress(ms, item.duration_ms));
        }
        match item.availability.as_str() {
            "processing" => parts.push("处理中".into()),
            "available" if card.has_audio => {}
            "available" => parts.push("暂无音频".into()),
            _ => parts.push("暂不可用".into()),
        }
        if parts.is_empty() {
            parts.push("作者未标注".into());
        }
        Self {
            home_group: HomeGroup::Other,
            portrait: None,
            byline,
            completed: card.completed,
            duration_ms: item.duration_ms,
            id: item.item_id,
            title: item.title,
            subtitle: parts.join(" · "),
            favorite: Some(card.favorite),
            completion_revision: card
                .completion_revision
                .filter(|v| (0..=9_007_199_254_740_991).contains(v)),
            quick_play: item.availability == "available"
                && card.has_audio
                && !card.completed
                && item
                    .duration_ms
                    .is_some_and(|ms| card.progress_ms.unwrap_or(0) < ms),
            resume: card.progress_ms.zip(item.duration_ms),
            cover: item.cover,
        }
    }
}

impl From<Entry> for Book {
    fn from(entry: Entry) -> Self {
        entry.item.into()
    }
}

impl From<Recent> for Book {
    fn from(item: Recent) -> Self {
        Self {
            home_group: HomeGroup::Other,
            portrait: None,
            byline: None,
            completed: false,
            duration_ms: item.preview.as_ref().and_then(|p| p.duration_ms),
            id: item.item_id,
            title: item.title,
            subtitle: progress(
                item.position.book_ms,
                item.preview.as_ref().and_then(|v| v.duration_ms),
            ),
            favorite: None,
            completion_revision: None,
            quick_play: item
                .preview
                .as_ref()
                .and_then(|p| p.duration_ms)
                .is_some_and(|ms| item.position.book_ms < ms),
            resume: item
                .preview
                .as_ref()
                .and_then(|p| p.duration_ms)
                .map(|ms| (item.position.book_ms, ms)),
            cover: item
                .preview
                .and_then(|p| p.cover_url)
                .and_then(|u| Cover::parse(&u)),
        }
    }
}

impl<T> Entries<T> {
    fn numbers(&self) -> Option<(u64, u64)> {
        self.current_page
            .zip(self.total_pages)
            .filter(|(n, t)| *n > 0 && n <= t)
    }
}

impl<T: Into<Book>> Entries<T> {
    fn books(self, cursor: Option<&str>, limit: usize) -> Result<Books> {
        if self.items.len() > limit
            || self.next_cursor.as_deref().is_some_and(|next| {
                next.is_empty()
                    || next.len() > 1024
                    || next.contains('\0')
                    || Some(next) == cursor
                    || self.items.is_empty()
            })
        {
            return Err(INVALID_RESPONSE);
        }
        let numbers = self.numbers();
        let mut items: Vec<Book> = self.items.into_iter().map(Into::into).collect();
        if items.iter().any(|book| {
            book.id.is_nil()
                || book.title.trim().is_empty()
                || book.title.contains('\0')
                || book.subtitle.contains('\0')
        }) {
            return Err(INVALID_RESPONSE);
        }
        let mut seen = std::collections::HashSet::new();
        items.retain(|b| seen.insert(b.id));
        Ok(Books {
            items,
            numbers,
            next: self.next_cursor,
        })
    }
}

// An interactive page holds the account lock only while authorizing the
// request. Existing callers inside a serialized operation use the same query
// builder and response checks with their existing session borrow.
enum Source<'a> {
    Exclusive(&'a mut Session),
    Shared(&'a media::MediaReader<'a>),
}

pub struct Catalog<'a> {
    source: Source<'a>,
    library: Option<Uuid>,
    recent_item_sort: bool,
    no_totals: bool,
}

impl media::MediaReader<'_> {
    pub async fn catalog(&self) -> Result<Catalog<'_>> {
        let s = self.wait(async { Ok(self.account.lock().await) }).await?;
        Ok(Catalog {
            source: Source::Shared(self),
            library: s.library,
            recent_item_sort: s.rules().recent_item_sort,
            no_totals: s.no_totals,
        })
    }
}

impl Catalog<'_> {
    async fn get<T: DeserializeOwned>(&mut self, path: &str, q: &[(&str, &str)]) -> Result<T> {
        match &mut self.source {
            Source::Exclusive(session) => session.get(path, q).await,
            Source::Shared(reader) => reader.get(path, q).await,
        }
    }

    async fn numbered<T: DeserializeOwned>(
        &mut self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<Entries<T>> {
        if !self.no_totals {
            let mut numbered = query.to_vec();
            numbered.push(("include_total", "true"));
            match self.get(path, &numbered).await {
                Err(BAD_QUERY) if !query.iter().any(|(k, _)| *k == "cursor") => {
                    let page = self.get(path, query).await?;
                    self.no_totals = true;
                    match &mut self.source {
                        Source::Exclusive(s) => s.no_totals = true,
                        Source::Shared(reader) => reader.account.lock().await.no_totals = true,
                    }
                    return Ok(page);
                }
                other => return other,
            }
        }
        self.get(path, query).await
    }

    pub async fn filtered_by(
        &mut self,
        section: Section,
        search: &str,
        cursor: Option<&str>,
        limit: usize,
        options: u32,
        contributor: Option<Contributor>,
    ) -> Result<Books> {
        let search = search.trim();
        if !(1..=100).contains(&limit)
            || search.chars().count() > 128
            || ((!search.is_empty() || contributor.is_some()) && section != Section::Catalog)
        {
            return Err("请在书库搜索，最多输入 128 个字符");
        }
        let size = limit.to_string();
        let mut query = vec![("limit", size.as_str())];
        if let Some(token) = cursor {
            query.push(("cursor", token));
        }
        let library = self.library.map(|id| id.to_string());
        if matches!(section, Section::Listening | Section::Catalog)
            && let Some(v) = library.as_deref()
        {
            query.push(("library_id", v));
        }
        match section {
            Section::Home => Err("首页需要汇总续听与新书"),
            Section::Downloads => Err("本机下载需从本地存储读取"),
            Section::Shelf => {
                query.extend([("cards", "true"), ("recent", "true")]);
                self.get::<Entries<Entry>>("me/shelf", &query)
                    .await?
                    .books(cursor, limit)
            }
            Section::Listening => {
                query.push(("preview", "true"));
                self.get::<Entries<Recent>>("me/continue", &query)
                    .await?
                    .books(cursor, limit)
            }
            Section::Catalog => {
                query.extend([("cards", "true"), ("has_audio", "true")]);
                let person;
                if let Some(creator) = contributor {
                    let (field, id) = match creator {
                        Contributor::Author(id) => ("author_id", id),
                        Contributor::Narrator(id) => ("narrator_id", id),
                    };
                    if id.is_nil() {
                        return Err(BAD_QUERY);
                    }
                    person = id.to_string();
                    // Match the available-only entity counts from discovery.
                    query.extend([(field, person.as_str()), ("availability", "available")]);
                }
                query.push((
                    "sort",
                    if options & 16 != 0 && self.recent_item_sort {
                        "recent"
                    } else if search.is_empty() || options & 4 != 0 {
                        "title"
                    } else {
                        "relevance"
                    },
                ));
                if !search.is_empty() {
                    query.push(("q", search));
                }
                if let Some(state) = match options & 3 {
                    1 => Some("not_started"),
                    2 => Some("in_progress"),
                    3 => Some("completed"),
                    _ => None,
                } {
                    query.push(("listening", state));
                }
                let page: Entries<Item> = if limit == 24 {
                    self.numbered("items", &query).await?
                } else {
                    self.get("items", &query).await?
                };
                page.books(cursor, limit)
            }
        }
    }

    /// Only follow same-site, granted catalog relationships. Series links
    /// appear on book details, never as an independent discovery category.
    pub async fn related(&mut self, kind: &str, id: Option<Uuid>, cursor: &str) -> Result<Books> {
        let mut q = vec![
            ("cards", "true"),
            ("has_audio", "true"),
            ("availability", "available"),
            ("limit", "24"),
        ];
        let library = self.library.map(|id| id.to_string());
        if let Some(v) = library.as_deref() {
            q.push(("library_id", v));
        }
        let identity = id.map(|v| v.to_string());
        match (kind, identity.as_deref()) {
            ("new", None) => q.push(("listening", "not_started")),
            ("any", None) => {}
            ("authors", Some(id)) => q.push(("author_id", id)),
            ("narrators", Some(id)) => q.push(("narrator_id", id)),
            ("series", Some(id)) => {
                q.push(("series_id", id));
                q.push(("sort", "volume"));
            }
            _ => return Err(INVALID_RESPONSE),
        }
        let cursor = (!cursor.is_empty()).then_some(cursor);
        if let Some(v) = cursor {
            q.push(("cursor", v));
        }
        self.numbered::<Item>("items", &q).await?.books(cursor, 24)
    }
    pub async fn people(&mut self, kind: &str, query: &str, cursor: &str) -> Result<People> {
        if !matches!(kind, "authors" | "narrators") || query.chars().count() > 128 {
            return Err("请输入不超过 128 字的名称");
        }
        let mut q = vec![
            ("kind", kind),
            ("limit", "24"),
            ("availability", "available"),
        ];
        let library = self.library.map(|id| id.to_string());
        if let Some(v) = library.as_deref() {
            q.push(("library_id", v));
        }
        if !query.trim().is_empty() {
            q.push(("q", query.trim()));
        }
        if !cursor.is_empty() {
            q.push(("cursor", cursor));
        }
        let mut page: Entries<Entity> = self.numbered("discovery/entities", &q).await?;
        if page.items.len() > 24
            || page.next_cursor.as_deref().is_some_and(|v| {
                v == cursor
                    || v.is_empty()
                    || v.len() > 1024
                    || v.contains('\0')
                    || page.items.is_empty()
            })
            || page
                .items
                .iter()
                .any(|e| e.entity_id.is_nil() || e.name.trim().is_empty() || e.name.contains('\0'))
        {
            return Err(INVALID_RESPONSE);
        }
        let mut seen = std::collections::HashSet::new();
        page.items.retain(|p| seen.insert(p.entity_id));
        Ok(People {
            numbers: page.numbers(),
            items: page.items,
            next: page.next_cursor,
        })
    }
}

impl Session {
    fn catalog(&mut self) -> Catalog<'_> {
        Catalog {
            library: self.library,
            recent_item_sort: self.rules().recent_item_sort,
            no_totals: self.no_totals,
            source: Source::Exclusive(self),
        }
    }
    pub async fn books(
        &mut self,
        section: Section,
        search: &str,
        cursor: Option<&str>,
        limit: usize,
    ) -> Result<Books> {
        self.filtered(section, search, cursor, limit, 0).await
    }
    pub async fn filtered(
        &mut self,
        section: Section,
        search: &str,
        cursor: Option<&str>,
        limit: usize,
        options: u32,
    ) -> Result<Books> {
        self.filtered_by(section, search, cursor, limit, options, None)
            .await
    }

    pub async fn filtered_by(
        &mut self,
        section: Section,
        search: &str,
        cursor: Option<&str>,
        limit: usize,
        options: u32,
        contributor: Option<Contributor>,
    ) -> Result<Books> {
        self.catalog()
            .filtered_by(section, search, cursor, limit, options, contributor)
            .await
    }

    pub async fn related(&mut self, kind: &str, id: Option<Uuid>, cursor: &str) -> Result<Books> {
        self.catalog().related(kind, id, cursor).await
    }

    pub async fn people(&mut self, kind: &str, query: &str, cursor: &str) -> Result<People> {
        self.catalog().people(kind, query, cursor).await
    }

    /// History management is account-wide. Keep it independent of the active
    /// library and of the catalog's general "completed" filter.
    pub async fn recent_records(
        &mut self,
        completed: bool,
        cursor: &str,
    ) -> Result<records::RecentPage> {
        if cursor.len() > 1024 || cursor.contains('\0') {
            return Err(BAD_QUERY);
        }
        let cursor = (!cursor.is_empty()).then_some(cursor);
        let mut query = vec![("limit", "24")];
        if let Some(v) = cursor {
            query.push(("cursor", v));
        }
        let mut revisions = std::collections::HashMap::new();
        let books = if completed {
            query.extend([
                ("cards", "true"),
                ("listening", "completed_history"),
                ("sort", "title"),
            ]);
            let entries: Entries<Item> = self.catalog().numbered("items", &query).await?;
            for item in &entries.items {
                if !item.card.completed {
                    return Err(INVALID_RESPONSE);
                }
                if let Some(revision) = item.card.completion_revision.filter(|n| *n >= 0) {
                    revisions.insert(item.item_id, revision);
                }
            }
            entries.books(cursor, 24)?
        } else {
            query.push(("preview", "true"));
            let entries: Entries<Recent> = self.catalog().numbered("me/continue", &query).await?;
            for item in &entries.items {
                if let Some(revision) = item.revision.filter(|n| *n >= 0) {
                    revisions.insert(item.item_id, revision);
                }
            }
            entries.books(cursor, 24)?
        };
        Ok(records::RecentPage { books, revisions })
    }

    pub async fn set_favorite(&mut self, id: Uuid, favorite: bool) -> Result<()> {
        #[derive(Deserialize)]
        struct Added {
            item: Summary,
        }
        let path = format!("me/shelf/{id}");
        if favorite {
            let added: Added = read(self.change(Method::PUT, &path, StatusCode::OK).await?).await?;
            if added.item.item_id != id {
                return Err(INVALID_RESPONSE);
            }
        } else {
            self.change(Method::DELETE, &path, StatusCode::NO_CONTENT)
                .await?;
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct HomeItem {
    item_id: Uuid,
    availability: Option<String>,
    duration_ms: Option<u64>,
    media_version_id: Option<Uuid>,
    series_id: Option<Uuid>,
    series_name: Option<String>,
    series_volume: Option<u32>,
    title: String,
    cover: Option<Cover>,
    authors: Vec<media::Person>,
}
#[derive(Deserialize)]
struct Home {
    library_id: Option<Uuid>,
    counts: Option<Counts>,
    recently_added: Vec<HomeItem>,
    continue_series: Vec<HomeItem>,
}

impl Session {
    /// Scope this request to the playing item's library even if the user
    /// browsed to a different collection while listening in the background.
    pub async fn next_volume(
        &mut self,
        library: Uuid,
        series: Uuid,
        volume: u32,
        item: Uuid,
    ) -> Result<Option<(Uuid, u32)>> {
        if library.is_nil() || series.is_nil() || volume == 0 {
            return Ok(None);
        }
        let filter = library.to_string();
        let home: Home = self
            .get(
                "me/library-home",
                &[("library_id", &filter), ("recent_limit", "1")],
            )
            .await?;
        if home.library_id != Some(library) {
            return Err(INVALID_RESPONSE);
        }
        let mut matches = home.continue_series.into_iter().filter_map(|b| {
            let next = b.series_volume?;
            (b.series_id == Some(series)
                && next > volume
                && next <= 1_000_000
                && !b.item_id.is_nil()
                && b.item_id != item)
                .then_some((b.item_id, next))
        });
        let next = matches.next();
        Ok(next.filter(|_| matches.next().is_none()))
    }
    pub async fn home(&mut self, listening: &Books) -> Result<(Books, String)> {
        let scope = self.library.map(|id| id.to_string());
        let home: Home = self
            .get("me/library-home", &home_args(scope.as_deref()))
            .await?;
        home.compose(self.library, listening)
    }
}

fn home_args(scope: Option<&str>) -> Vec<(&str, &str)> {
    let mut args = vec![("recent_limit", "12")];
    if let Some(library) = scope {
        args.push(("library_id", library));
    }
    args
}

impl media::MediaReader<'_> {
    async fn shelf(&self, limit: usize) -> Result<Books> {
        self.catalog()
            .await?
            .filtered_by(Section::Shelf, "", None, limit, 0, None)
            .await
    }

    /// Load both halves of the home page at the same library scope. The
    /// full listening page is also used by the separate "在听" tab.
    pub async fn home_page(
        &self,
        cached: Option<Books>,
        limit: usize,
    ) -> Result<((Books, String), Option<Books>)> {
        if !(1..=100).contains(&limit) {
            return Err(BAD_QUERY);
        }
        let (library, modern) = {
            let s = self.wait(async { Ok(self.account.lock().await) }).await?;
            (s.library, s.rules().name.is_some())
        };
        // Old sites without a public name support only the original shelf.
        if !modern {
            return Ok(((self.shelf(limit).await?, String::new()), None));
        }
        let size = limit.to_string();
        let scope = library.map(|id| id.to_string());
        let args = home_args(scope.as_deref());
        let fetch = cached.is_none();
        // Dropping a losing future could discard a one-use refresh credential.
        // Always finish both reads, including on rejection.
        let (recent, overview) = tokio::join!(
            async {
                if let Some(page) = cached {
                    return Ok(page);
                }
                let mut q = vec![("limit", size.as_str()), ("preview", "true")];
                if let Some(id) = scope.as_deref() {
                    q.push(("library_id", id));
                }
                self.get::<Entries<Recent>>("me/continue", &q)
                    .await?
                    .books(None, limit)
            },
            self.get::<Home>("me/library-home", &args)
        );
        let recent = recent?;
        let home = match overview {
            Ok(home) => home.compose(library, &recent)?,
            Err(sync::MISSING) => (self.shelf(limit).await?, String::new()),
            Err(e) => return Err(e),
        };
        Ok((home, fetch.then_some(recent)))
    }
}

impl Home {
    fn compose(self, library: Option<Uuid>, listening: &Books) -> Result<(Books, String)> {
        if self.library_id != library {
            return Err(INVALID_RESPONSE);
        }
        let mut items: Vec<_> = listening
            .items
            .iter()
            .take(5)
            .cloned()
            .map(|mut item| {
                item.home_group = HomeGroup::Listening;
                item.subtitle = match item.resume {
                    Some((at, total)) if total > 0 => {
                        let clock = |ms: u64| {
                            format!(
                                "{:02}:{:02}:{:02}",
                                ms / 3_600_000,
                                ms / 60_000 % 60,
                                ms / 1_000 % 60
                            )
                        };
                        format!(
                            "{}  ·  {} / {}",
                            item.subtitle,
                            clock(at.min(total)),
                            clock(total)
                        )
                    }
                    _ => item.subtitle,
                };
                item
            })
            .collect();
        let counts = self
            .counts
            .map(|v| {
                format!(
                    "共 {} 本  ·  在听 {}  ·  已听完 {}",
                    v.readable_items, v.in_progress_items, v.completed_items
                )
            })
            .unwrap_or_default();
        for (group, list) in [
            (HomeGroup::Series, self.continue_series),
            (HomeGroup::New, self.recently_added),
        ] {
            for entry in list {
                if items.len() >= 50 {
                    break;
                }
                if entry.item_id.is_nil()
                    || items.iter().any(|b| b.id == entry.item_id)
                    || entry.title.trim().is_empty()
                {
                    continue;
                }
                let label = match (entry.series_name.as_deref(), entry.series_volume) {
                    (Some(series), Some(volume))
                        if !series.trim().is_empty() && (1..=1_000_000).contains(&volume) =>
                    {
                        format!("{series}  ·  第 {volume} 卷")
                    }
                    _ => String::new(),
                };
                let authors = entry
                    .authors
                    .into_iter()
                    .map(|v| v.name)
                    .collect::<Vec<_>>()
                    .join("、");
                let subtitle = match (label.is_empty(), authors.is_empty()) {
                    (true, true) => "作者未标注".into(),
                    (true, _) => authors,
                    (_, true) => label,
                    _ => format!("{label}  ·  {authors}"),
                };
                if subtitle.contains('\0') || entry.title.contains('\0') {
                    continue;
                }
                items.push(Book {
                    home_group: group,
                    portrait: None,
                    byline: None,
                    completed: false,
                    duration_ms: entry.duration_ms,
                    id: entry.item_id,
                    title: entry.title,
                    subtitle,
                    favorite: None,
                    completion_revision: None,
                    resume: None,
                    quick_play: entry.availability.as_deref() == Some("available")
                        && entry.duration_ms.is_some_and(|ms| ms > 0)
                        && entry.media_version_id.is_some_and(|id| !id.is_nil()),
                    cover: entry.cover,
                });
            }
        }
        Ok((
            Books {
                items,
                next: None,
                numbers: None,
            },
            counts,
        ))
    }
}

pub struct People {
    pub items: Vec<Entity>,
    pub next: Option<String>,
    pub numbers: Option<(u64, u64)>,
}
#[derive(Deserialize)]
pub struct Entity {
    pub entity_id: Uuid,
    pub name: String,
    pub item_count: u32,
    #[serde(default, rename = "avatar", deserialize_with = "portrait")]
    pub portrait: Option<Uuid>,
}

// Only the same-site, authenticated image resource is eligible. A missing,
// malformed or externally hosted image leaves the native monogram in place.
fn portrait<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Option<Uuid>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(value["url"]
        .is_null()
        .then(|| value["avatar_id"].as_str()?.parse::<Uuid>().ok())
        .flatten()
        .filter(|id| !id.is_nil()))
}

#[derive(Deserialize)]
struct Counts {
    readable_items: u64,
    completed_items: u64,
    in_progress_items: u64,
}

#[derive(Clone, Deserialize)]
pub struct Library {
    pub library_id: Uuid,
    pub name: String,
    pub availability: String,
}

impl Session {
    pub fn scope(&mut self, library: Option<Uuid>) {
        self.library = library;
    }

    pub async fn libraries(&mut self) -> Result<Vec<Library>> {
        let mut result = Vec::new();
        let mut cursor: Option<String> = None;
        let mut cursors = std::collections::HashSet::new();
        let mut ids = std::collections::HashSet::new();
        loop {
            let mut query = vec![("limit", "100")];
            if let Some(v) = cursor.as_deref() {
                query.push(("cursor", v));
            }
            let page: Entries<Library> = self.get("libraries", &query).await?;
            if page.items.len() > 100
                || page.items.iter().any(|v| {
                    v.library_id.is_nil()
                        || !ids.insert(v.library_id)
                        || v.name.trim().is_empty()
                        || v.name.contains('\0')
                })
            {
                return Err(INVALID_RESPONSE);
            }
            let count = page.items.len();
            result.extend(page.items);
            if let Some(next) = page.next_cursor {
                if count == 0
                    || next.is_empty()
                    || next.len() > 1024
                    || !cursors.insert(next.clone())
                    || cursors.len() >= 100
                {
                    return Err(INVALID_RESPONSE);
                }
                cursor = Some(next);
            } else {
                break;
            }
        }
        Ok(result)
    }
}
