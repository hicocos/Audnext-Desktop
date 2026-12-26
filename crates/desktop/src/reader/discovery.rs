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
    pub(super) fn discover(
        &mut self,
        op: &str,
        key: &str,
        value: &str,
        _arg: i64,
    ) -> Result<Panel> {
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
            "discover.people" | "discover.search" => {
                let (kind, cursor) = key.split_once('/').unwrap_or((key, ""));
                let (people, next) = self.online(async |s| s.people(kind, value, cursor).await)?;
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
                if let Some(next) = next {
                    let mut c = Cmd::new("下一页", "discover.people").key(format!("{kind}/{next}"));
                    c.value = value.into();
                    p.actions.push(c);
                }
                for person in people {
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
                let books = self.online(async |s| s.related(kind, who, value).await)?;
                p.title = match kind {
                    "series" => "同系列 · 按卷序",
                    "authors" => "作者作品",
                    "narrators" => "演播作品",
                    _ => "还没听过",
                }
                .into();
                self.discovery.visible = books.items.iter().map(|b| b.id).collect();
                p.rows = books.items.iter().map(|b| row(b, false)).collect();
                if let Some(next) = books.next {
                    let mut c = Cmd::new("下一页", op).key(key);
                    c.value = next;
                    p.actions.push(c);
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
