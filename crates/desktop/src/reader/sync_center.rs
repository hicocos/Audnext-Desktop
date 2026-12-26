//! Local outbox plus all pending progress conflicts for the signed-in account.
//! The sites' revision, edition, candidate and exact coordinates must still
//! match the ones inspected before a decision can be submitted.
use super::{
    library::{clock, id, point},
    panels::{Command as Cmd, Entry, Panel},
    *,
};
use audnext_site::{
    media::{Layout, Point},
    sync::{CHANGED, Choice, Conflict},
};

#[derive(Default)]
pub(super) struct View {
    local: Vec<Uuid>,
    visible: Vec<(Uuid, Uuid)>,
    review: Option<Review>,
}
struct Review {
    token: Uuid,
    title: String,
    mine: bool,
    conflict: Conflict,
    layout: Layout,
    chosen: Option<Choice>,
}
fn time(at: i64) -> String {
    if at % 1000 == 0 {
        clock(at)
    } else {
        format!("{}.{:03}", clock(at), at % 1000)
    }
}
fn location(row: Option<Point>) -> String {
    row.map_or_else(|| "未开始".into(), |p| time(p.book_ms))
}
fn side(mine: bool) -> &'static str {
    if mine { "本机" } else { "另一台设备" }
}
impl Review {
    fn describe(&self, p: Option<Point>) -> String {
        let Some(p) = p else {
            return "未开始".into();
        };
        let at = p.book_ms;
        if point(&self.layout, at).ok() != Some(p) {
            return format!("{}  ·  旧版音频", time(at));
        }
        let chapter = album::chapters(&self.layout)
            .into_iter()
            .find(|(_, start, end)| (*start..*end).contains(&at));
        match chapter {
            Some((name, _, _)) => format!("{}  ·  {name}", time(at)),
            None => time(at),
        }
    }
    fn present(&self, playing: bool) -> Panel {
        let c = &self.conflict;
        let device = side(self.mine);
        let mut p = Panel {
            title: "选择续听位置".into(),
            note: format!(
                "《{}》  ·  全书 {}。两边的收听历史都会保留。",
                self.title,
                time(self.layout.duration_ms)
            ),
            actions: vec![Cmd::new("重新读取", "sync.inspect").key(c.conflict_id)],
            ..Default::default()
        };
        let mut device_row = Entry {
            title: device.into(),
            info: self.describe(Some(c.branch_position)),
            ..Default::default()
        };
        let mut current = Entry {
            title: "站点最新位置".into(),
            info: self.describe(c.current.position),
            ..Default::default()
        };
        if let Some(choice) = self.chosen {
            let (label, selected) = match choice {
                Choice::Current => ("保留站点位置".to_owned(), c.current.position),
                Choice::Branch => (format!("保留{device}位置"), Some(c.branch_position)),
                Choice::Position(at) => ("使用指定位置".into(), Some(at)),
            };
            let target = self.describe(selected);
            let stop = if playing && (!self.mine || !matches!(choice, Choice::Branch)) {
                "将停止本书当前播放。"
            } else {
                ""
            };
            let warning = if matches!(choice, Choice::Branch) {
                "此设备可继续更新续播位置。"
            } else {
                "这次产生冲突的收听会话将只补充历史。"
            };
            p.rows.push(Entry {
                title: label.clone(),
                info: target.clone(),
                detail: format!("{stop}{warning}"),
                actions: vec![
                    Cmd::new("确认选择", "sync.apply")
                        .key(self.token)
                        .confirm(&format!(
                            "《{}》\n{label}  ·  {target}\n{stop}{warning}",
                            self.title
                        )),
                    Cmd::new("修改选择", "sync.inspect").key(c.conflict_id),
                ],
                ..Default::default()
            });
        } else {
            if point(&self.layout, c.branch_position.book_ms).ok() == Some(c.branch_position) {
                device_row.actions.push(
                    Cmd::new(&format!("保留{device}位置"), "sync.choose")
                        .key(self.token)
                        .arg(1),
                );
            } else {
                device_row.detail = "当前版本无法直接使用这一坐标，请指定全书时间。".into()
            }
            current.actions.push(
                Cmd::new("保留站点位置", "sync.choose")
                    .key(self.token)
                    .arg(2),
            );
            p.actions.push(
                Cmd::new("指定整书时间", "sync.position")
                    .key(self.token)
                    .prompt(
                        "输入时:分:秒、分:秒或总秒数，可精确到毫秒。下一步核对章节和时间。",
                        &time(c.current.position.map_or(0, |p| p.book_ms)),
                    ),
            );
        }
        p.rows.push(device_row);
        p.rows.push(current);
        p
    }
}

impl Reader {
    fn sync_summary(&mut self, op: &str, arg: i64) -> Result<Panel> {
        let index = usize::try_from(arg).map_err(|_| INVALID_PAGE)?;
        let service = self.sync.as_ref().ok_or(SIGN_IN)?;
        if op == "sync.run" {
            service.action(0, 0)?;
            service.flush();
        }
        let s = service.summary(index)?;
        let mut p = Panel {
            title: "进度同步".into(),
            note: if self.offline {
                "离线模式  ·  登录原账号后自动补传"
            } else if op == "sync.run" {
                "已请求同步，尚未收到回执的记录将继续在后台处理"
            } else {
                "本机待同步记录  ·  联网后自动重试"
            }
            .into(),
            actions: vec![Cmd::new("刷新本机状态", "sync.center").arg(arg)],
            ..Default::default()
        };
        if !self.offline {
            p.actions.insert(0, Cmd::new("立即同步", "sync.run"));
            p.actions
                .push(Cmd::new("查看所有设备的冲突", "sync.conflicts"));
        }
        if index > 0 {
            p.actions
                .push(Cmd::new("上一页", "sync.center").arg(arg - 1))
        }
        if s.more {
            p.actions
                .push(Cmd::new("下一页", "sync.center").arg(arg + 1))
        }
        p.rows.push(Entry {
            title: if s.waiting == 0 {
                "当前没有待上传的收听事件".into()
            } else {
                format!("{} 条收听事件等待同步", s.waiting)
            },
            info: format!(
                "本机进度冲突 {} 项  ·  超过补传期限 {} 条",
                s.conflicts, s.archived
            ),
            detail: if s.archived > 0 {
                "已过期或已归档的记录仍在本机，站点不再接受补传。".into()
            } else {
                String::new()
            },
            ..Default::default()
        });
        p.rows.push(Entry {
            title: "书签与笔记".into(),
            info: format!("待同步 {} 条  ·  需核对 {} 条", s.notes, s.review),
            actions: vec![
                Cmd::new("查看待处理书签", "notebook.problems"),
                Cmd::new("全部书签", "notebook"),
            ],
            ..Default::default()
        });
        p.rows.push(Entry {
            title: "跳过片头片尾".into(),
            info: format!("待同步 {} 本  ·  已载入站点更新 {} 本", s.skips, s.changed),
            ..Default::default()
        });
        self.sync_view = View::default();
        for issue in s.rows {
            self.sync_view.local.push(issue.item);
            let mut actions = vec![Cmd::new("打开专辑", "sync.album").key(issue.item)];
            if let Some(token) = issue.finish {
                actions.push(
                    Cmd::new("保留站点状态", "sync.dismiss")
                        .key(token)
                        .confirm("放弃本次待确认的自动完听标记？收听进度与历史会保留。"),
                );
            }
            p.rows.push(Entry {
                title: issue.title,
                info: issue.detail,
                actions,
                ..Default::default()
            })
        }
        Ok(p)
    }
    fn sync_conflicts(&mut self, cursor: &str) -> Result<Panel> {
        let conflicts = self.online(async |s| s.pending_conflicts(cursor).await)?;
        let service = self.sync.as_ref().ok_or(SIGN_IN)?;
        self.sync_view = View::default();
        let mut p = Panel {
            title: "各设备进度冲突".into(),
            note: "当前账号所有书库的待处理记录。打开后可核对书名、章节及精确时间。".into(),
            actions: vec![
                Cmd::new("刷新", "sync.conflicts"),
                Cmd::new("本机状态", "sync.center"),
            ],
            ..Default::default()
        };
        for (i, c) in conflicts.items.into_iter().enumerate() {
            let mine = service.owns_branch(c.branch_id, c.item_id)?;
            let name = service
                .name(c.item_id)
                .unwrap_or_else(|| format!("待确认专辑 {}", i + 1));
            let mut row = Entry {
                title: name,
                info: format!(
                    "{} {}  ·  站点 {}",
                    side(mine),
                    time(c.branch_position.book_ms),
                    location(c.current.position)
                ),
                ..Default::default()
            };
            if c.current_media_version_id.is_none() {
                row.detail = "当前没有可用音频版本，请稍后再处理。".into()
            } else {
                row.actions
                    .push(Cmd::new("核对续听位置", "sync.inspect").key(c.conflict_id));
                self.sync_view.visible.push((c.conflict_id, c.item_id));
            }
            p.rows.push(row);
        }
        if p.rows.is_empty() {
            p.rows.push(Entry {
                title: "当前没有进度冲突".into(),
                ..Default::default()
            })
        }
        if let Some(next) = conflicts.next_cursor {
            p.actions
                .push(Cmd::new("下一页", "sync.conflicts").key(next))
        }
        Ok(p)
    }
    fn inspect_progress(&mut self, key: &str) -> Result<Panel> {
        let id = id(key)?;
        let item = self
            .sync_view
            .visible
            .iter()
            .find(|(c, _)| *c == id)
            .map(|(_, i)| *i)
            .ok_or(CHANGED)?;
        self.sync_view.review = None;
        let c = self.online(async |s| s.pending_conflict(id).await)?;
        if c.item_id != item {
            return Err(CHANGED);
        }
        let book = self.online(async |s| s.album(item).await)?;
        let layout = book
            .timeline
            .filter(|l| {
                Some(l.media_version_id) == c.current_media_version_id
                    && album::timeline(l).is_ok()
                    && book.permissions.play
            })
            .ok_or("当前音频版本或权限不可用，请重新读取")?;
        let service = self.sync.as_ref().ok_or(SIGN_IN)?;
        service.remember_name(item, &book.title);
        let review = Review {
            token: Uuid::new_v4(),
            title: book.title,
            mine: service.owns_branch(c.branch_id, item)?,
            conflict: c,
            layout,
            chosen: None,
        };
        let panel = review.present(false);
        self.sync_view.review = Some(review);
        Ok(panel)
    }

    pub(super) fn sync_center(
        &mut self,
        op: &str,
        key: &str,
        value: &str,
        arg: i64,
    ) -> Result<Panel> {
        match op {
            "sync.center" | "sync.run" => self.sync_summary(op, arg),
            "sync.conflicts" => self.sync_conflicts(key),
            "sync.dismiss" => {
                self.sync
                    .as_ref()
                    .ok_or(SIGN_IN)?
                    .dismiss_finish(id(key)?)?;
                self.sync_summary("sync.center", 0)
            }
            "sync.inspect" => self.inspect_progress(key),
            "sync.album" => {
                let item = id(key)?;
                if !self.sync_view.local.contains(&item) {
                    return Err(CHANGED);
                }
                self.discovery.next = Some(item);
                Ok(Panel {
                    navigate: "detail".into(),
                    next: key.to_owned(),
                    ..Default::default()
                })
            }
            "sync.choose" | "sync.position" => {
                let review = self
                    .sync_view
                    .review
                    .as_mut()
                    .filter(|r| r.token.to_string() == key && r.chosen.is_none())
                    .ok_or(CHANGED)?;
                let branch = review.conflict.branch_position;
                let choice = match (op, arg) {
                    ("sync.choose", 1) if point(&review.layout, branch.book_ms)? == branch => {
                        Choice::Branch
                    }
                    ("sync.choose", 2) => Choice::Current,
                    ("sync.position", _) => {
                        let at = album::milliseconds(&value.replace('：', ":"))
                            .filter(|&v| v <= review.layout.duration_ms)
                            .ok_or("请输入整书时长以内的有效时间")?;
                        Choice::Position(point(&review.layout, at)?)
                    }
                    _ => return Err(CHANGED),
                };
                review.chosen = Some(choice);
                review.token = Uuid::new_v4();
                let playing = self
                    .playing
                    .as_ref()
                    .is_some_and(|b| b.album.item_id == review.conflict.item_id);
                Ok(review.present(playing))
            }
            "sync.apply" => {
                let review = self
                    .sync_view
                    .review
                    .as_ref()
                    .filter(|r| r.token.to_string() == key)
                    .ok_or(CHANGED)?;
                let choice = review.chosen.ok_or(CHANGED)?;
                let c = review.conflict.clone();
                let request = review.token;
                let mine = review.mine;
                let stop = self
                    .playing
                    .as_ref()
                    .is_some_and(|b| b.album.item_id == c.item_id)
                    && (!mine || !matches!(choice, Choice::Branch));
                let result = self.online(async |s| s.choose_position(&c, choice, request).await)?;
                self.sync_view = View::default();
                self.browse.clear_pages();
                let mut notice = "续听位置已更新，两边的收听历史都会保留。".to_string();
                if let Some(service) = &self.sync
                    && service.resolved(c.branch_id, &result).is_err()
                {
                    notice.push_str("本机状态将在下次同步时更新。");
                }
                if stop && self.stop().is_err() {
                    notice.push_str("当前播放已停止，待同步记录请在本机状态中核对。")
                }
                Ok(Panel {
                    title: "已确认续听位置".into(),
                    note: notice,
                    flags: if stop { 51 } else { 50 },
                    rows: vec![Entry {
                        title: "重新打开专辑可查看最新进度".into(),
                        actions: vec![
                            Cmd::new("查看其余冲突", "sync.conflicts"),
                            Cmd::new("本机状态", "sync.center"),
                        ],
                        ..Default::default()
                    }],
                    ..Default::default()
                })
            }
            _ => Err(INVALID_PAGE),
        }
    }
}
