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
impl Reader {
    pub(super) fn fetch(
        &mut self,
        section: Section,
        query: &str,
        index: usize,
        options: u32,
    ) -> Result<Books> {
        let filter = if section == Section::Catalog {
            options & 23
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
            self.browse.counts = counts;
            if let Some(recent) = continue_page {
                self.browse.set(Section::Listening, 0, &recent);
            }
            Ok(home)
        } else {
            self.online(async |s| {
                s.filtered(section, query, cursor.as_deref(), PAGE_SIZE, filter)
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
