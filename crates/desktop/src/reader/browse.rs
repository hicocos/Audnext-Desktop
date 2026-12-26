//! Short-lived first pages belong to one login only.
use super::*;
use std::time::Instant;
struct First {
    when: Instant,
    section: Section,
    options: u32,
    books: Books,
}
#[derive(Default)]
pub(super) struct Browse {
    first: Vec<First>,
    pub options: u32,
    pub selected: Option<audnext_site::Library>,
    pub counts: String,
    pub recent: bool,
    pub remember_home: bool,
}
impl Browse {
    pub fn clear_pages(&mut self) {
        self.first.clear()
    }
    fn get(&self, section: Section, options: u32) -> Option<Books> {
        self.first
            .iter()
            .find(|p| {
                p.section == section
                    && p.options == options
                    && p.when.elapsed() < Duration::from_secs(30)
            })
            .map(|p| p.books.clone())
    }
    fn set(&mut self, section: Section, options: u32, books: &Books) {
        self.first.retain(|p| p.section != section);
        self.first.push(First {
            when: Instant::now(),
            section,
            options,
            books: books.clone(),
        })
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
    fn home_scope(&self) -> String {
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
            && self.browse.get(Section::Home, 0).is_none()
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
    fn preferred_order(&self, query: &str, options: u32, index: usize) -> Result<u32> {
        let searching = !query.is_empty();
        let mut saved = self.preference("browse.sort")?;
        if options & 64 != 0 {
            if index != 0 {
                return Err(INVALID_PAGE);
            }
            saved = match options & 20 {
                0 if searching && saved.starts_with("recent") => "recent:relevance",
                0 if searching => "title:relevance",
                4 => "title",
                16 if self.browse.recent => "recent",
                _ => return Err(INVALID_PAGE),
            }
            .into();
            self.prefer("browse.sort", &saved)?;
        }
        Ok(order(&saved, searching, self.browse.recent))
    }
    pub(super) fn fetch(
        &mut self,
        section: Section,
        query: &str,
        index: usize,
        options: u32,
    ) -> Result<Books> {
        let filter = if section == Section::Catalog {
            if options & 96 != 0 {
                options & 3 | self.preferred_order(query, options, index)?
            } else {
                options & 23
            }
        } else {
            0
        };
        let fresh = options & 8 != 0;
        if index > 0 && self.browse.options != filter {
            return Err(INVALID_PAGE);
        }
        self.browse.options = filter;
        let reusable = query.is_empty() && index == 0;
        if reusable
            && !fresh
            && let Some(page) = self.browse.get(section, filter)
        {
            return Ok(page);
        }
        let cursor = self.pages.cursor(section, query, index)?.map(str::to_owned);
        let result = if section == Section::Home {
            let cached = (!fresh)
                .then(|| self.browse.get(Section::Listening, 0))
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
                Ok((data, Some(recent)))
            })?;
            if self.browse.remember_home
                && let Some(c) = &self.artwork
            {
                let titles = home
                    .items
                    .iter()
                    .filter(|book| book.resume.is_none() && book.subtitle.starts_with("最近入库"))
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
                self.browse.set(Section::Listening, 0, &recent);
            }
            Ok(home)
        } else {
            self.online(async |s| {
                let limit = if section == Section::Catalog {
                    24
                } else {
                    PAGE_SIZE
                };
                s.filtered(section, query, cursor.as_deref(), limit, filter)
                    .await
            })
        };
        if let Ok(books) = &result
            && reusable
        {
            self.browse.set(section, filter, books)
        }
        if result.is_err() {
            self.browse.clear_pages()
        }
        result
    }
}

impl Reader {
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
    pub fn grid_layout(&self) -> bool {
        let Ok(section) = self.layout_section() else {
            return false;
        };
        match self.preference(&format!("grid.{section}")) {
            Ok(v) if v == "1" => true,
            Ok(v) if v == "0" => false,
            _ => section == 4,
        }
    }
    pub(super) fn set_layout(&self, key: &str, section: i64) -> Result<panels::Panel> {
        if self.layout_section()? as i64 != section || !matches!(key, "0" | "1") {
            return Err(INVALID_PAGE);
        }
        self.prefer(&format!("grid.{section}"), key)?;
        Ok(panels::Panel {
            navigate: "layout".into(),
            flags: i32::from(key == "1"),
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
        self.pages = Pages::default();
        self.browse.clear_pages();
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
