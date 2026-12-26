use super::{
    library::id,
    panels::{Command as Cmd, Entry, Panel},
    *,
};
use audnext_site::Book;
#[derive(Default)]
pub(super) struct Discover {
    carousel: Vec<Book>,
    strip: Vec<Book>,
    cursor: String,
    people: Option<(String, String, Vec<String>)>,
    related: Option<(String, Vec<String>)>,
    any: bool,
    index: usize,
    pub(super) visible: Vec<Uuid>,
    pub next: Option<Uuid>,
}
fn row(book: &Book, feature: bool) -> Entry {
    let mut actions = vec![Cmd::new("打开专辑", "discover.open").key(book.id)];
    if feature {
        actions.push(Cmd::new("换一本", "discover.flip"));
    }
    Entry {
        title: book.title.clone(),
        info: book.subtitle.clone(),
        actions,
        flags: i32::from(feature),
        ..Default::default()
    }
}
fn tabs() -> Vec<Cmd> {
    vec![
        Cmd::new("随心听", "discover"),
        Cmd::new("还没听过", "discover.related").key("new"),
        Cmd::new("按作者", "discover.people").key("authors"),
        Cmd::new("按演播者", "discover.people").key("narrators"),
    ]
}
impl Reader {
    pub(super) fn discover(&mut self, op: &str, key: &str, value: &str, arg: i64) -> Result<Panel> {
        let mut p = Panel {
            title: "发现好书".into(),
            actions: tabs(),
            ..Default::default()
        };
        match op {
            "discover.open" => {
                let chosen = id(key)?;
                if !self.discovery.visible.contains(&chosen) {
                    return Err(INVALID_PAGE);
                }
                self.discovery.next = Some(chosen);
                p.navigate = "detail".into();
                p.next = key.into();
            }
            "discover.people" | "discover.search" | "discover.page" => {
                let kind = key;
                let value = value.trim();
                let mut index = if op == "discover.page" {
                    usize::try_from(arg).map_err(|_| INVALID_PAGE)?
                } else {
                    0
                };
                let cursor = if index == 0 {
                    String::new()
                } else {
                    self.discovery
                        .people
                        .as_ref()
                        .filter(|(k, q, _)| k == kind && q == value)
                        .and_then(|(_, _, c)| c.get(index - 1))
                        .cloned()
                        .ok_or(INVALID_PAGE)?
                };
                let result = self.online(async |s| s.people(kind, value, &cursor).await);
                let people = if index > 0
                    && (matches!(result, Err(audnext_site::BAD_QUERY))
                        || result.as_ref().is_ok_and(|p| p.items.is_empty()))
                {
                    index = 0;
                    self.online(async |s| s.people(kind, value, "").await)?
                } else {
                    result?
                };
                if index == 0 {
                    self.discovery.people = Some((kind.into(), value.into(), Vec::new()));
                }
                let (_, _, trail) = self.discovery.people.as_mut().ok_or(INVALID_PAGE)?;
                trail.truncate(index);
                p.note = people.numbers.map_or_else(
                    || format!("第 {} 页", index + 1),
                    |(n, total)| format!("第 {n} / {total} 页"),
                );
                let nav = |label: &str, n: usize| {
                    let mut c = Cmd::new(label, "discover.page").key(kind).arg(n as i64);
                    c.value = value.into();
                    c
                };
                p.title = if kind == "authors" {
                    "作者"
                } else {
                    "演播者"
                }
                .into();
                p.actions.push(
                    Cmd::new("搜索名称", "discover.search")
                        .key(kind)
                        .prompt("输入姓名，留空显示全部", value),
                );
                if index > 0 {
                    p.actions.push(nav("上一页", index - 1));
                }
                if let Some(next) = people.next
                    && !trail.contains(&next)
                {
                    trail.push(next);
                    p.actions.push(nav("下一页", index + 1));
                }
                for person in people.items {
                    p.rows.push(Entry {
                        title: person.name,
                        info: format!("{} 本", person.item_count),
                        actions: vec![
                            Cmd::new("作品", "discover.related")
                                .key(format!("{kind}/{}", person.entity_id)),
                        ],
                        ..Default::default()
                    });
                }
                if p.rows.is_empty() {
                    p.note = "没有匹配的名字".into()
                }
            }
            "discover.related" => {
                let (kind, who) = key.split_once('/').unwrap_or((key, ""));
                let who = if who.is_empty() { None } else { Some(id(who)?) };
                let mut index = usize::try_from(arg).map_err(|_| INVALID_PAGE)?;
                let cursor = if index == 0 {
                    String::new()
                } else {
                    self.discovery
                        .related
                        .as_ref()
                        .filter(|(scope, _)| scope == key)
                        .and_then(|(_, trail)| trail.get(index - 1))
                        .cloned()
                        .ok_or(INVALID_PAGE)?
                };
                let response = self.online(async |s| s.related(kind, who, &cursor).await);
                let books = if index > 0
                    && (matches!(response, Err(audnext_site::BAD_QUERY))
                        || response.as_ref().is_ok_and(|p| p.items.is_empty()))
                {
                    index = 0;
                    self.online(async |s| s.related(kind, who, "").await)?
                } else {
                    response?
                };
                if index == 0 {
                    self.discovery.related = Some((key.into(), vec![]));
                }
                let (_, trail) = self.discovery.related.as_mut().ok_or(INVALID_PAGE)?;
                trail.truncate(index);
                p.note = books.numbers.map_or_else(
                    || format!("第 {} 页", index + 1),
                    |(n, total)| format!("第 {n} / {total} 页"),
                );
                p.value = index as i64;
                p.title = match kind {
                    "series" => "同系列 · 按卷序",
                    "authors" => "作者作品",
                    "narrators" => "演播作品",
                    _ => "还没听过",
                }
                .into();
                self.discovery.visible = books.items.iter().map(|b| b.id).collect();
                p.rows = books.items.iter().map(|b| row(b, false)).collect();
                if index > 0 {
                    p.actions
                        .push(Cmd::new("上一页", op).key(key).arg(index as i64 - 1));
                }
                if let Some(next) = books.next
                    && !trail.contains(&next)
                {
                    trail.push(next);
                    p.actions
                        .push(Cmd::new("下一页", op).key(key).arg(index as i64 + 1));
                }
                if p.rows.is_empty() {
                    p.note = "没有更多可收听的内容".into()
                }
            }
            "discover" | "discover.flip" => {
                let initial = op == "discover" || self.discovery.carousel.is_empty();
                let more = !initial
                    && self.discovery.index + 1 >= self.discovery.carousel.len()
                    && !self.discovery.cursor.is_empty();
                if initial || more {
                    if initial {
                        self.discovery = Default::default();
                    }
                    let cursor = self.discovery.cursor.clone();
                    let kind = if self.discovery.any { "any" } else { "new" };
                    let mut page = self.online(async |s| s.related(kind, None, &cursor).await)?;
                    if initial && page.items.is_empty() {
                        self.discovery.any = true;
                        page = self.online(async |s| s.related("any", None, "").await)?;
                    }
                    let day = time::OffsetDateTime::now_utc().unix_timestamp() / 86400;
                    page.items
                        .sort_by_cached_key(|b| device_key(&day.to_string(), &b.id.to_string()));
                    let d = &mut self.discovery;
                    d.cursor = page.next.unwrap_or_default();
                    if initial && page.items.len() > 1 {
                        let n = (page.items.len() / 2)
                            .clamp(3, 12)
                            .min(page.items.len() - 1);
                        d.strip = page.items[1..=n].to_vec();
                        if page.items.len() > n + 1 {
                            page.items.drain(1..=n);
                        }
                    }
                    d.carousel.extend(page.items);
                    if d.carousel.len() > 180 {
                        d.carousel.drain(0..30);
                        d.index = d.index.saturating_sub(30);
                    }
                }
                let d = &mut self.discovery;
                if d.carousel.is_empty() {
                    p.note = "当前书库暂无可收听的内容".into();
                    return Ok(p);
                }
                if !initial {
                    d.index = (d.index + 1) % d.carousel.len();
                }
                let book = &d.carousel[d.index];
                p.rows.push(row(book, true));
                d.visible = std::iter::once(book.id)
                    .chain(d.strip.iter().map(|b| b.id))
                    .collect();
                p.note = if d.any {
                    "随心听  ·  从可收听的作品中挑选"
                } else {
                    "随心听  ·  为你挑选还没听过的作品"
                }
                .into();
                p.rows.extend(d.strip.iter().map(|b| row(b, false)));
            }
            _ => return Err(INVALID_PAGE),
        }
        Ok(p)
    }
}
