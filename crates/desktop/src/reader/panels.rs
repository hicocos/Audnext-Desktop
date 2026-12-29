//! Small, owned snapshots for auxiliary native panels. Keys belong to the
//! current account. Only fixed operations below can contact the service.
use super::*;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

#[derive(Serialize)]
pub(super) struct TransferSummary {
    pub ready: u32,
    pub refresh: u32,
    pub pending: u32,
    pub paused: u32,
    pub failed: u32,
    pub size: String,
    pub duration: String,
    pub free: String,
    pub count: u32,
    pub due: u32,
    pub query: String,
    pub location: String,
    pub offline: bool,
}
#[derive(Serialize)]
pub(super) struct TransferLine {
    pub label: String,
    pub caption: String,
    pub warning: bool,
    /// Listening progress only. The row meter is always the transfer.
    pub listened: i32,
}

#[derive(Serialize)]
pub(super) struct RowMeter {
    pub state: i32,
    /// 0–10000 for a known fraction. A negative number means unknown size.
    pub fraction: i32,
}

pub(super) fn location(page: usize, pages: usize, total: usize) -> String {
    if pages > 1 {
        format!("共 {total} 项  ·  第 {} / {pages} 页", page + 1)
    } else {
        format!("共 {total} 项")
    }
}

/// Presentation hints for book lists, track selection and local notes.
/// Access, edits and navigation are always decided by the commands.
#[derive(Default, Serialize)]
pub(super) struct Reading {
    pub kind: &'static str,
    pub headline: String,
    pub caption: String,
    pub query: String,
    pub placeholder: &'static str,
    pub location: String,
    pub empty: &'static str,
    pub guidance: &'static str,
}

#[derive(Default, Serialize)]
pub(super) struct Paper {
    pub badge: String,
    pub warning: bool,
    pub number: String,
    /// The native view sees a local edition key or a short-lived thumbnail
    /// ticket. It never receives a site URL or session credential.
    #[serde(skip)]
    pub online: Option<(Uuid, Cover)>,
    pub cover: String,
    pub progress: i32,
}

#[derive(Default, Serialize)]
pub(super) struct Panel {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reading: Option<Reading>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transfers: Option<TransferSummary>,
    pub title: String,
    pub note: String,
    pub next: String,
    pub value: i64,
    pub flags: i32,
    pub rows: Vec<Entry>,
    pub actions: Vec<Command>,
    pub navigate: String,
}

#[derive(Default, Serialize)]
pub(super) struct Entry {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paper: Option<Paper>,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub emblem: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meter: Option<RowMeter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transfer: Option<TransferLine>,
    pub actions: Vec<Command>,
    pub key: String,
    pub title: String,
    pub info: String,
    pub detail: String,
    pub at: i64,
    pub flags: i32,
}

impl Entry {
    // All options still carry ordinary commands for older native readers.
    // A switch always has a positive label, an explicit current state and
    // a single reversible action. Confirmation actions stay separate.
    pub const SWITCH: i32 = 71;
    pub const SEGMENTS: i32 = 72;
    pub const READING_SCALE: i32 = 73;

    pub fn toggle(title: &str, info: &str, action: &str, on: bool) -> Self {
        let verb = if on { "关闭" } else { "开启" };
        Self {
            title: title.into(),
            info: info.into(),
            flags: Self::SWITCH,
            at: i64::from(on),
            actions: vec![Command::new(&format!("{verb}{title}"), action).arg(i64::from(!on))],
            ..Self::default()
        }
    }
}

#[derive(Default, Serialize)]
pub(super) struct Command {
    pub label: String,
    // Presentation is additive. It must never decide whether a command is
    // allowed, requires a prompt or needs confirmation.
    pub icon: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub badge: Option<u32>,
    pub tone: &'static str,
    pub hint: String,
    /// Additional local search terms. Not shown or sent with the command.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub keywords: &'static str,
    /// A unique search hit may open this page on Return. Never opt in
    /// writes, destructive commands, confirmation or prompt actions.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub enter: bool,
    pub action: String,
    pub key: String,
    pub arg: i64,
    pub confirm: String,
    pub prompt: String,
    pub value: String,
}
impl Command {
    pub fn new(label: &str, action: &str) -> Self {
        let tone = match action {
            _ if label.starts_with('✓') => "selected",
            "notebook.delete"
            | "records.confirm"
            | "records.remove"
            | "marks.delete"
            | "list.delete"
            | "inbox.delete"
            | "list.remove"
            | "avatar.remove"
            | "account.revoke"
            | "account.others"
            | "transfers.remove"
            | "subtitles.clear"
            | "subtitles.remove"
            | "storage.clear"
            | "tracks.remove"
            | "home.remove"
            | "home.clear"
            | "account.email.clear" => "remove",
            "notebook.play" | "exact" | "order.start" | "bedtime.play" | "chapter.play"
            | "transfers.resume" | "transfers.play" => "primary",
            _ => "",
        };
        let icon = match action {
            _ if label.starts_with("刷新") => "rotate-cw",
            _ if label == "下一页" || label == "右移" => "chevron-right",
            _ if label == "上一页" || label == "左移" => "chevron-left",
            _ if label == "搜索" => "search",
            "notebook.play" | "exact" | "order.start" | "bedtime.play" | "chapter.play"
            | "transfers.play" => "play-fill",
            "transfers.resume" | "list.download" => "download",
            "transfers.pause" => "pause-fill",
            "transfers.renew" | "sync.run" => "rotate-cw",
            "discover.open" | "notebook.open" => "book-open",
            "notebook.export" => "download",
            "notebook.edit" | "marks.edit" | "list.rename" => "square-pen",
            "marks.add" => "bookmark",
            "marks.search" | "list.find" | "discover.search" => "search",
            "cue.repeat" | "chapter.loop" => "repeat",
            "inbox.announcement" => "bell",
            "feedback" => "square-pen",
            _ => "",
        };
        Self {
            label: label.into(),
            icon,
            tone,
            action: action.into(),
            ..Self::default()
        }
    }
    pub fn style(mut self, tone: &'static str, icon: &'static str) -> Self {
        self.tone = tone;
        self.icon = icon;
        self
    }
    pub fn filter(mut self, selected: bool, count: usize) -> Self {
        self.tone = if selected { "activeTab" } else { "tab" };
        self.badge = Some(count.min(u32::MAX as usize) as u32);
        self
    }
    pub fn search(mut self, text: &str) -> Self {
        self.value = text.into();
        self.tone = "search";
        self.icon = "search";
        self
    }
    pub fn key(mut self, k: impl ToString) -> Self {
        self.key = k.to_string();
        self
    }
    pub fn arg(mut self, a: i64) -> Self {
        self.arg = a;
        self
    }
    pub fn prompt(mut self, label: &str, value: &str) -> Self {
        self.prompt = label.into();
        self.value = value.into();
        self
    }
    pub fn confirm(mut self, c: &str) -> Self {
        self.confirm = c.into();
        self
    }
}

#[derive(Deserialize, Serialize)]
pub(super) struct Account {
    origin: String,
    name: String,
    user: Uuid,
    device: Uuid,
}
fn read_history(v: &Vault) -> Result<Vec<Account>> {
    let data = v.load()?;
    serde_json::from_slice(&data).map_err(|_| STORAGE)
}
fn save_history(v: &Vault, accounts: &[Account]) -> Result<()> {
    if accounts.is_empty() {
        v.clear()
    } else {
        let data = Zeroizing::new(serde_json::to_vec(accounts).map_err(|_| STORAGE)?);
        v.save(&data)
    }
}
impl Account {
    fn key(&self) -> String {
        device_key(&self.origin, &self.name)
    }
    fn matches(&self, s: &Session) -> bool {
        let (origin, user, device) = s.identity();
        user == self.user && origin == self.origin && device == self.device
    }
    pub(super) fn remember(s: &Session, name: &str) -> Result<()> {
        let (origin, user, device) = s.identity();
        let origin = origin.to_owned();
        let current = Self {
            origin,
            name: name.trim().to_owned(),
            user,
            device,
        };
        let vault = Vault::history(true)?.ok_or(STORAGE)?;
        let mut accounts = if vault.present() {
            read_history(&vault)?
        } else {
            vec![]
        };
        accounts.retain(|a| a.key() != current.key());
        accounts.insert(0, current);
        accounts.truncate(8);
        save_history(&vault, &accounts)
    }
}

impl Reader {
    fn accounts(&mut self, remove: Option<&str>) -> Result<Panel> {
        let mut p = Panel {
            title: "最近使用".into(),
            note: "仅在本机记录站点和账号，不保存密码。".into(),
            ..Panel::default()
        };
        let Some(vault) = Vault::history(false)? else {
            return Ok(p);
        };
        let mut list = read_history(&vault)?;
        if let Some(key) = remove {
            let index = list
                .iter()
                .position(|a| a.key() == key)
                .ok_or(INVALID_PAGE)?;
            let target = &list[index];
            let current = self
                .session
                .as_ref()
                .is_some_and(|s| self.rt.block_on(async { target.matches(&*s.lock().await) }));
            if current {
                let result = self.logout();
                p.flags = 1;
                if let Err(e) = result {
                    p.note = e.into();
                }
            } else if !self.active()
                && let Some(login) = Vault::open(false)?
                && Session::saved_for(login.as_ref(), &target.origin, target.user, target.device)?
            {
                login.clear()?;
            }
            list.remove(index);
            save_history(&vault, &list)?;
        }
        for a in list {
            let current = self
                .session
                .as_ref()
                .is_some_and(|s| self.rt.block_on(async { a.matches(&*s.lock().await) }));
            let mut info = a.origin.clone();
            if let Some(raw) = info.strip_prefix("http://")
                && (raw.ends_with(']') || !raw.contains(':'))
            {
                info.push_str(":80");
            }
            p.rows.push(Entry {
                key: a.key(),
                title: a.name,
                info,
                flags: current.into(),
                ..Entry::default()
            });
        }
        Ok(p)
    }

    pub fn panel(&mut self, action: &str, key: &str, value: &str, arg: i64) -> Result<String> {
        let p = self.panel_data(action, key, value, arg)?;
        serde_json::to_string(&p).map_err(|_| "无法显示内容")
    }
    pub(super) fn panel_data(
        &mut self,
        action: &str,
        key: &str,
        value: &str,
        arg: i64,
    ) -> Result<Panel> {
        if key.len() > 8192 || value.len() > 32768 {
            return Err("输入过长");
        }
        if !matches!(
            action,
            "badge"
                | "badge.poll"
                | "network"
                | "home.preview"
                | "home.links"
                | "transfers.monitor"
        ) {
            if !action.starts_with("batch.") {
                self.batch = None;
            }
            if !action.starts_with("records.") {
                self.records = None;
            }
            if !action.starts_with("sync.") {
                self.sync_view = Default::default();
            }
        }
        let mut p = match action {
            op if op.starts_with("access.") => self.access_panel(op, key, value, arg)?,
            "badge.poll" => self.poll_badge(arg == 1)?,
            op if op == "badge" || op.starts_with("inbox") => self.messages(op, key, arg)?,
            "order.start" => self.start_order(key, arg)?,
            "order.current" | "order.page" | "order.select" => {
                self.queue_panel(action, key, arg)?
            }
            "about.start" => about::start_help(),
            "accounts" => self.accounts(None)?,
            "accounts.remove" => self.accounts(Some(key))?,
            "network" => {
                if arg >= 0 {
                    self.stop_badge();
                }
                let session = self.session.as_ref().ok_or(SIGN_IN)?;
                self.rt.block_on(async {
                    let mut s = session.lock().await;
                    if arg >= 0 {
                        s.permit_network(arg as u64).await?;
                    }
                    Result::Ok(Panel {
                        title: s.identity().0.into(),
                        flags: s.network_state(),
                        ..Panel::default()
                    })
                })?
            }
            _ => self.library_panel(action, key, value, arg)?,
        };
        if p.reading.is_some() {
            self.thumbnails.reading(&mut p, self.offline);
        }
        Ok(p)
    }
}
