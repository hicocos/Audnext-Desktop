//! Search history is local to the current device, account and library.
//! Only a submitted term or an opened result is remembered, never live typing.
use super::{
    panels::{Command as Cmd, Entry, Panel},
    *,
};
use serde::{Deserialize, Serialize};

const AUTHORS: u32 = 256;
const NARRATORS: u32 = 512;
pub(super) const PEOPLE: u32 = AUTHORS | NARRATORS;
pub(super) const SUBMIT: u32 = 1024;
pub(super) const RETURN: u32 = 2048;
const LOCAL: u32 = 3;
const HISTORY: &str = "browse.searches";
const STALE: &str = "搜索记录已变更，请重新打开";

pub(super) fn people_kind(mode: u32) -> Option<&'static str> {
    match mode {
        AUTHORS => Some("authors"),
        NARRATORS => Some("narrators"),
        _ => None,
    }
}

fn mode_name(mode: u32) -> &'static str {
    match mode {
        AUTHORS => "作者",
        NARRATORS => "演播者",
        LOCAL => "本机下载",
        _ => "书目",
    }
}

#[derive(Default, Serialize, Deserialize)]
struct History {
    disabled: bool,
    groups: Vec<Group>,
}
#[derive(Serialize, Deserialize)]
struct Group {
    key: String,
    terms: Vec<Term>,
}
#[derive(Serialize, Deserialize)]
struct Term {
    text: String,
    mode: u32,
}

fn valid(term: &str) -> bool {
    (1..=128).contains(&term.chars().count())
        && !term.contains("://")
        && !term.chars().any(char::is_control)
}

impl History {
    fn add(&mut self, scope: String, query: &str, mode: u32) -> bool {
        let text = query.trim();
        if self.disabled || !valid(text) {
            return false;
        }
        let mut group = if let Some(i) = self.groups.iter().position(|g| g.key == scope) {
            self.groups.remove(i)
        } else {
            Group {
                key: scope,
                terms: vec![],
            }
        };
        group.terms.retain(|t| !t.text.eq_ignore_ascii_case(text));
        group.terms.insert(
            0,
            Term {
                text: text.into(),
                mode,
            },
        );
        group.terms.truncate(12);
        self.groups.insert(0, group);
        self.groups.truncate(16);
        true
    }
    fn terms(&self, scope: &str) -> &[Term] {
        self.groups
            .iter()
            .find(|g| g.key == scope)
            .map_or(&[], |g| &g.terms)
    }
    fn token(&self, scope: &str) -> String {
        let bytes =
            serde_json::to_vec(&(scope, self.disabled, self.terms(scope))).unwrap_or_default();
        digest(&SHA256, &bytes)
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }
}

impl Reader {
    pub fn works(
        &mut self,
        mode: u32,
        id: &str,
        query: &str,
        index: usize,
        options: u32,
        request: &PageRequest,
    ) -> Result<Books> {
        self.discard_expired();
        request.check()?;
        let id = library::id(id)?;
        let creator = match mode {
            AUTHORS => Contributor::Author(id),
            NARRATORS => Contributor::Narrator(id),
            _ => return Err(INVALID_PAGE),
        };
        let returning = options & RETURN != 0;
        if self.offline
            || options & PEOPLE != 0
            || query.contains("://")
            || (returning
                && (index == 0 || !query.is_empty() || self.browse.contributor != Some(creator)))
        {
            return Err(INVALID_PAGE);
        }
        if self.browse.contributor != Some(creator) {
            if index != 0
                || self.people_scope() != mode
                || !matches!(self.pages.scope, Some((Section::Catalog, _)))
                || !self.pages.items.iter().any(|row| row.0 == id)
            {
                return Err(INVALID_PAGE);
            }
            self.remember_query();
        }
        self.load_page(
            Section::Catalog,
            query,
            index,
            options,
            Some(creator),
            request,
        )
    }

    fn search_history(&self) -> Result<History> {
        let raw = self.preference(HISTORY)?;
        if raw.is_empty() {
            return Ok(History::default());
        }
        serde_json::from_str(&raw).map_err(|_| "本机搜索记录无法读取")
    }
    fn save_history(&self, history: &History) -> Result<()> {
        self.prefer(
            HISTORY,
            &serde_json::to_string(history).map_err(|_| STORAGE)?,
        )
    }
    fn query_scope(&self, local: bool) -> String {
        if local {
            "local".into()
        } else {
            self.home_scope()
        }
    }
    pub(super) fn remember_query(&self) {
        // Inside a person's works a term is a refinement, not a standalone
        // search. Replaying it without its contributor would change meaning.
        if self.browse.contributor.is_some() {
            return;
        }
        let Some((section, term)) = &self.pages.scope else {
            return;
        };
        let mode = match section {
            Section::Downloads => LOCAL,
            Section::Catalog => self.people_scope(),
            _ => return,
        };
        if !valid(term) {
            return;
        }
        if let Ok(mut h) = self.search_history()
            && h.add(self.query_scope(mode == LOCAL), term, mode)
        {
            let _ = self.save_history(&h);
        }
    }
    pub(super) fn search_panel(&mut self, op: &str, key: &str, arg: i64) -> Result<Panel> {
        if op == "search.works" {
            let kind = people_kind(self.people_scope()).ok_or(INVALID_PAGE)?;
            let who = library::id(key)?;
            if self.offline
                || !self.pages.items.iter().any(|r| r.0 == who)
                || !matches!(self.pages.scope, Some((Section::Catalog, _)))
            {
                return Err(INVALID_PAGE);
            }
            self.remember_query();
            return self.discover("discover.related", &format!("{kind}/{who}"), "", 0);
        }
        // Low bit indicates a local search. Remaining bits identify a visible term.
        let local = self.offline || arg & 1 != 0;
        let scope = self.query_scope(local);
        let mut h = self.search_history()?;
        if op != "search.history" && h.token(&scope) != key {
            return Err(STALE);
        }
        match op {
            "search.history" => (),
            "search.choose" | "search.remove" => {
                let index = usize::try_from(arg >> 1).map_err(|_| STALE)?;
                let group = h.groups.iter_mut().find(|g| g.key == scope).ok_or(STALE)?;
                let item = group.terms.get(index).ok_or(STALE)?;
                if op == "search.choose" {
                    if !valid(&item.text)
                        || (item.mode == LOCAL) != local
                        || !matches!(item.mode, 0 | AUTHORS | NARRATORS | LOCAL)
                    {
                        return Err(STALE);
                    }
                    return Ok(Panel {
                        navigate: "search".into(),
                        note: item.text.clone(),
                        value: item.mode.into(),
                        ..Default::default()
                    });
                }
                group.terms.remove(index);
            }
            "search.clear" => h.groups.retain(|g| g.key != scope),
            "search.disable" => {
                h.groups.clear();
                h.disabled = true;
            }
            "search.enable" => h.disabled = false,
            _ => return Err(INVALID_PAGE),
        }
        if op != "search.history" {
            self.save_history(&h)?;
            self.browse.clear_pages();
        }
        let terms = h.terms(&scope);
        let token = h.token(&scope);
        let area = if local {
            "本机下载"
        } else {
            self.library_name()
        };
        let mut p = Panel {
            title: format!("最近搜索  ·  {area}"),
            note: if h.disabled {
                "已关闭本机搜索记录。"
            } else {
                "仅记录按回车提交或打开结果的关键词。各书库分别保留最近 12 个，分享链接不保存。"
            }
            .into(),
            ..Default::default()
        };
        let button = |title: &str, op: &str, n: usize| {
            Cmd::new(title, op)
                .key(&token)
                .arg(((n as i64) << 1) | i64::from(local))
        };
        if h.disabled {
            p.actions.push(button("开启记录", "search.enable", 0));
            return Ok(p);
        }
        if !terms.is_empty() {
            p.actions
                .push(button("清空当前记录", "search.clear", 0).confirm("清空此范围内的搜索词？"));
        }
        p.actions.push(
            button("关闭并清空", "search.disable", 0)
                .confirm("关闭当前账号在本机的搜索记录，并清空所有书库和本机下载的搜索词？"),
        );
        if terms.is_empty() {
            p.rows.push(Entry {
                title: "还没有搜索记录".into(),
                ..Default::default()
            });
        }
        for (i, t) in terms.iter().enumerate() {
            p.rows.push(Entry {
                title: t.text.clone(),
                info: mode_name(t.mode).into(),
                actions: vec![
                    button("重新搜索", "search.choose", i),
                    button("移除", "search.remove", i),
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
    fn history_is_scoped_capped_and_excludes_links() {
        let mut h = History::default();
        assert!(!h.add("a".into(), "https://books.example/book/1", 0));
        for i in 0..20 {
            assert!(h.add("a".into(), &format!("词{i}"), 0));
        }
        let old = h.token("a");
        h.add("a".into(), " 词9 ", AUTHORS);
        h.add("b".into(), "词9", NARRATORS);
        assert_eq!(h.terms("a").len(), 12);
        assert_ne!(old, h.token("a"));
        assert_eq!(h.terms("a")[0].mode, AUTHORS);
        assert_eq!(h.terms("b").len(), 1);
        assert!(h.terms("local").is_empty());
        h.disabled = true;
        assert!(!h.add("local".into(), "unused", LOCAL));
    }
}
