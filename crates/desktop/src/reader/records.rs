//! Only the visible, authorized record set can be edited. Single removals
//! use the exact revision/event originally displayed. Bulk operations use
//! the server's preview and a one-use local confirmation ticket.
use super::{
    panels::{Command as Cmd, Entry, Panel, RowMeter},
    *,
};
use audnext_site::records::{CHANGED, Scope, Selection};
use std::time::Instant;

struct Row {
    ticket: Uuid,
    id: Uuid,
    revision: i64,
}

pub(super) struct Records {
    scope: Scope,
    version: Option<Uuid>,
    name: String,
    rows: Vec<Row>,
    review: Uuid,
    preview: Option<(Uuid, Selection, Instant)>,
}
impl Records {
    pub(super) fn new(scope: Scope, version: Option<Uuid>, name: String) -> Self {
        Self {
            scope,
            version,
            name,
            rows: vec![],
            review: Uuid::new_v4(),
            preview: None,
        }
    }
    pub(super) fn review(&self) -> Cmd {
        Cmd::new("预览清理范围", "records.review").key(self.review)
    }
    pub(super) fn remove(&mut self, id: Uuid, revision: i64, label: &str, confirm: &str) -> Cmd {
        let ticket = Uuid::new_v4();
        self.rows.push(Row {
            ticket,
            id,
            revision,
        });
        Cmd::new(label, "records.remove")
            .key(ticket)
            .confirm(confirm)
    }
    fn refresh(&self) -> Cmd {
        match self.scope {
            Scope::Recent(done) => Cmd::new("查看最近收听", "recent").arg(i64::from(done)),
            Scope::History(_) => Cmd::new("查看收听明细", "history"),
            Scope::Inbox { unread, .. } => Cmd::new("返回消息中心", "inbox").arg(i64::from(unread)),
        }
    }
    fn affected(&self) -> String {
        match self.scope {
            Scope::Recent(done) => format!(
                "当前账号 · 全部书库 · {}",
                if done {
                    "已听完记录"
                } else {
                    "在听记录"
                }
            ),
            Scope::History(_) => format!("《{}》的个人收听明细", self.name),
            Scope::Inbox { unread, messages } => format!(
                "当前账号 · {}{}",
                if unread { "未读" } else { "全部" },
                if messages {
                    "站内消息及反馈通知"
                } else {
                    "反馈通知"
                }
            ),
        }
    }
    fn explanation(&self) -> &'static str {
        match self.scope {
            Scope::Recent(_) => {
                "仅从最近收听列表移除。进度、完听标记、书签、明细和统计保留。新记录会再次出现。"
            }
            Scope::History(_) => "移除本书的收听区间。续播位置、书签、最近收听和统计保留。",
            Scope::Inbox { .. } => "会从当前账号的收件箱删除对应通知。站点公告和原反馈内容保留。",
        }
    }
}

impl Reader {
    pub(super) fn recent_panel(&mut self, cursor: &str, arg: i64) -> Result<Panel> {
        if !matches!(arg, 0 | 1) || self.offline {
            return Err(INVALID_PAGE);
        }
        let done = arg == 1;
        let label = if done { "已听完" } else { "在听" };
        let page = self
            .online(async |s| s.recent_records(done, cursor).await)
            .map_err(|e| {
                if e == audnext_site::BAD_QUERY && done {
                    "站点暂不支持完听记录管理，请在书库筛选「已听完」"
                } else {
                    e
                }
            })?;
        let mut records = Records::new(Scope::Recent(done), None, String::new());
        let counts = page.books.numbers.map_or_else(String::new, |(n, total)| {
            format!("  ·  第 {n} / {total} 页")
        });
        let mut p = Panel {
            title: format!("最近收听  ·  {label}"),
            note: format!("当前账号的全部书库{counts}。从列表移除会保留收听进度和完听标记。"),
            actions: vec![
                Cmd::new(if done { "在听" } else { "✓ 在听" }, "recent"),
                Cmd::new(if done { "✓ 已听完" } else { "已听完" }, "recent").arg(1),
            ],
            ..Default::default()
        };
        if let Some(next) = page.books.next {
            p.actions
                .push(Cmd::new("下一页", "recent").key(next).arg(arg));
        }
        self.discovery.visible.clear();
        for book in page.books.items {
            self.discovery.visible.push(book.id);
            let mut actions = vec![Cmd::new("打开专辑", "discover.open").key(book.id)];
            if let Some(&revision) = page.revisions.get(&book.id) {
                actions.push(records.remove(
                    book.id,
                    revision,
                    "从列表移除",
                    &format!(
                        "把《{}》从账号的「{label}」列表移除？保留进度、完听标记、书签和统计。",
                        book.title
                    ),
                ));
            }
            p.rows.push(Entry {
                title: book.title,
                info: book.subtitle,
                emblem: if done { "book-open" } else { "headphones" },
                meter: book.resume.and_then(|(position, total)| {
                    crate::album::fraction(position, total)
                        .map(|fraction| RowMeter { state: 0, fraction })
                }),
                actions,
                ..Default::default()
            });
        }
        if p.rows.is_empty() {
            p.note = format!("全部书库中暂无更多{label}记录。");
        } else if !records.rows.is_empty() {
            p.actions.push(records.review());
        }
        self.records = Some(records);
        Ok(p)
    }
    pub(super) fn edit_records(&mut self, op: &str, key: &str) -> Result<Panel> {
        let ticket = Uuid::parse_str(key).map_err(|_| CHANGED)?;
        if ticket.is_nil() {
            return Err(CHANGED);
        }
        let mut records = self.records.take().ok_or(CHANGED)?;
        if let Scope::History(item) = records.scope {
            let current = self.album_context()?;
            if item != current.0 || records.version != Some(current.1) {
                return Err(CHANGED);
            }
        }
        let count = match op {
            "records.review" if ticket == records.review => {
                let scope = records.scope;
                let selected = self.online(async |s| s.clean_records(scope, None).await)?;
                let mut p = Panel {
                    title: "核对清理范围".into(),
                    note: "目前只做预览。确认后会同步到当前账号的其他设备，无法撤销。".into(),
                    actions: vec![records.refresh()],
                    ..Default::default()
                };
                let name = records.affected();
                let mut row = Entry {
                    title: name.clone(),
                    info: format!(
                        "{} 条记录{}",
                        selected.count,
                        if selected.more {
                            "  ·  超出本批的记录会保留"
                        } else {
                            ""
                        }
                    ),
                    detail: records.explanation().into(),
                    ..Default::default()
                };
                if selected.count > 0 {
                    let id = Uuid::new_v4();
                    row.actions.push(Cmd::new(&format!("清理 {} 条",selected.count),"records.confirm").key(id)
                        .confirm(&format!("清理「{name}」中的 {} 条记录？范围包含当前页以外的记录，确认后无法撤销。",selected.count)));
                    records.preview = Some((id, selected, Instant::now()));
                    records.rows.clear();
                    records.review = Uuid::nil();
                    self.records = Some(records);
                }
                p.rows.push(row);
                return Ok(p);
            }
            "records.confirm" => {
                let (id, preview, started) = records.preview.take().ok_or(CHANGED)?;
                if id != ticket || started.elapsed() > Duration::from_secs(180) {
                    return Err(CHANGED);
                }
                let scope = records.scope;
                self.online(async |s| s.clean_records(scope, Some(&preview)).await)?
                    .count
            }
            "records.remove" => {
                let row = records
                    .rows
                    .iter()
                    .find(|row| row.ticket == ticket)
                    .ok_or(CHANGED)?;
                match records.scope {
                    Scope::Recent(done) => {
                        self.online(async |s| s.remove_recent(done, row.id, row.revision).await)?
                    }
                    Scope::History(item) => {
                        self.online(async |s| s.remove_interval(item, row.id).await)?
                    }
                    _ => return Err(CHANGED),
                }
                1
            }
            _ => return Err(CHANGED),
        };
        if matches!(records.scope, Scope::Recent(_)) {
            self.browse.clear_pages();
            self.discovery.visible.clear();
            if let Some(c) = &self.artwork {
                let _ = c.clear_home();
            }
        }
        let notice = format!("已移除 {count} 条。{}", records.explanation());
        let refresh = records.refresh();
        match self.panel_data(&refresh.action, &refresh.key, "", refresh.arg) {
            Ok(mut panel) => {
                panel.note = format!("{notice}\n{}", panel.note);
                Ok(panel)
            }
            Err(_) if self.active() => Ok(Panel {
                title: "记录已移除".into(),
                note: format!("{notice} 暂时无法刷新列表。"),
                actions: vec![refresh],
                ..Default::default()
            }),
            Err(error) => Err(error),
        }
    }
}
