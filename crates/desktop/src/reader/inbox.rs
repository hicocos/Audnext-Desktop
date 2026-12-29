use super::{
    panels::{Command, Entry, Panel},
    *,
};
use audnext_site::sync;
const SEEN: &str = "announcement.read";
fn identity(text: &str) -> String {
    digest(&SHA256, text.as_bytes())
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn uuid(text: &str) -> Result<Uuid> {
    text.parse()
        .ok()
        .filter(|id: &Uuid| !id.is_nil())
        .ok_or(INVALID_PAGE)
}
pub(super) fn when(raw: &str) -> String {
    time::OffsetDateTime::parse(raw, &time::format_description::well_known::Rfc3339)
        .ok()
        .and_then(|t| t.checked_to_offset(time::UtcOffset::from_hms(8, 0, 0).ok()?))
        .map(|t| format!("{} {:02}:{:02} 北京时间", t.date(), t.hour(), t.minute()))
        .unwrap_or_default()
}
fn tabs() -> Vec<Command> {
    vec![
        Command::new("全部消息", "inbox"),
        Command::new("只看未读", "inbox").arg(1),
        Command::new("站点公告", "inbox.announcement"),
        Command::new("意见反馈", "feedback"),
    ]
}

pub(super) struct Badge {
    cancel: Arc<PageRequest>,
    task: tokio::task::JoinHandle<Result<u32>>,
}

impl Reader {
    pub(super) fn stop_badge(&mut self) {
        if let Some(work) = self.badge.take() {
            work.cancel.cancel();
            // End the obsolete GET, but always finish single-use rotation.
            let _ = self.rt.block_on(work.task);
        }
    }

    pub(super) fn poll_badge(&mut self, refresh: bool) -> Result<Panel> {
        self.discard_expired();
        let session = self.session.as_ref().ok_or(SIGN_IN)?;
        if let Some(work) = &self.badge {
            if work.task.is_finished()
                && let Ok(s) = session.try_lock()
            {
                let work = self.badge.take().ok_or(SIGN_IN)?;
                if !s.is_active() {
                    return Err(SIGN_IN);
                }
                if s.network_state() < 0 {
                    return Err(audnext_site::lan::PAUSED);
                }
                self.browse.recent = s.rules().recent_item_sort;
                self.supports_tracks = s.rules().track_favorites;
                self.web_playback = s.web_playback();
                let body = s.rules().announcement.trim().to_owned();
                drop(s);
                let unread = self.rt.block_on(work.task).map_err(|_| INVALID_PAGE)??;
                return self.badge_panel(&body, unread);
            }
        } else {
            let session = session.clone();
            let cancel = Arc::new(PageRequest::default());
            let request = cancel.clone();
            let task = self.rt.spawn(async move {
                let check = || request.check();
                MediaReader::interruptible(&session, &check)
                    .unread(refresh)
                    .await
            });
            self.badge = Some(Badge { cancel, task });
        }
        Ok(Panel {
            value: -1,
            ..Default::default()
        })
    }

    fn badge_panel(&self, body: &str, unread: u32) -> Result<Panel> {
        let new = !body.is_empty() && self.preference(SEEN)? != identity(body);
        Ok(Panel {
            flags: i32::from(new),
            value: unread.into(),
            title: match unread {
                0 if new => "消息 · 新公告".into(),
                0 => "消息".into(),
                100.. => "消息 99+".into(),
                n => format!("消息 {n}"),
            },
            actions: tabs(),
            ..Default::default()
        })
    }

    pub(super) fn messages(&mut self, action: &str, key: &str, arg: i64) -> Result<Panel> {
        // Opening or marking a message supersedes any passive count.
        self.stop_badge();
        let mut p = Panel {
            title: "消息中心".into(),
            actions: tabs(),
            ..Panel::default()
        };
        if action == "inbox.announcement" {
            p.actions[2].tone = "selected";
        } else if !matches!(action, "badge" | "inbox.open") {
            p.actions[usize::from(arg == 1)].tone = "selected";
        }
        if action == "badge" || action == "inbox.announcement" {
            let announcement = action == "inbox.announcement";
            let (name, body, unread) = self.online(async |s| {
                if announcement || arg == 1 {
                    s.refresh_rules().await?;
                }
                let unread = if !announcement && s.rules().name.is_some() {
                    s.unread().await.unwrap_or_default()
                } else {
                    0
                };
                Ok((
                    s.rules().name.clone().unwrap_or_default(),
                    s.rules().announcement.trim().to_string(),
                    unread,
                ))
            })?;
            if !announcement {
                return self.badge_panel(&body, unread);
            }
            let token = identity(&body);
            p.title = "站点公告".into();
            if body.is_empty() {
                p.note = "暂无站点公告".into();
            } else {
                p.rows.push(Entry {
                    title: name,
                    detail: body,
                    ..Entry::default()
                });
                self.prefer(SEEN, &token)?;
            }
            return Ok(p);
        }
        if action == "inbox.open" {
            let (id, related) = key.split_once('/').unwrap_or((key, ""));
            let id = uuid(id)?;
            let feedback = if related.is_empty() {
                None
            } else {
                Some(uuid(related)?)
            };
            let data = self.online(async |s| {
                let data = s.notice(id, feedback).await?;
                let marked = s.mark_notice(id, false).await;
                if marked == Err(sync::MISSING) {
                    return Err(sync::MISSING);
                }
                Ok((data, marked.is_ok()))
            });
            match data {
                Ok((info, marked)) => {
                    if !marked {
                        p.note = "正文已载入，已读状态暂未同步".into();
                    }
                    p.rows.push(Entry {
                        title: info.title,
                        detail: info.text,
                        info: when(&info.when),
                        actions: vec![
                            Command::new("删除消息", "inbox.delete")
                                .key(id)
                                .confirm("从当前账号收件箱删除这条消息？其他设备也将同步移除。"),
                        ],
                        ..Entry::default()
                    });
                    return Ok(p);
                }
                Err(sync::MISSING) => {
                    p.note = "该消息已被撤回或删除，收件箱已刷新".into();
                }
                Err(e) => return Err(e),
            }
        } else if action == "inbox.delete" || action == "inbox.through" {
            let id = uuid(key)?;
            let result = self.online(async |s| {
                if action == "inbox.delete" {
                    s.dismiss_notice(id).await
                } else {
                    s.mark_notice(id, true).await
                }
            });
            match result {
                Ok(()) => {
                    p.note = if action == "inbox.delete" {
                        "消息已删除"
                    } else {
                        "已标记为已读"
                    }
                    .into()
                }
                Err(sync::MISSING) => p.note = "消息已失效，列表已刷新".into(),
                Err(e) => return Err(e),
            }
        } else if action != "inbox" {
            return Err(INVALID_PAGE);
        }
        let after = if action == "inbox" && !key.is_empty() {
            Some(uuid(key)?)
        } else {
            None
        };
        let only = arg == 1;
        let (rows, messages) =
            self.online(async |s| Ok((s.inbox(after, only).await?, s.rules().site_messages)))?;
        if !rows.is_empty() {
            let records = records::Records::new(
                audnext_site::records::Scope::Inbox {
                    unread: only,
                    messages,
                },
                None,
                String::new(),
            );
            p.actions.push(records.review());
            self.records = Some(records);
        }
        if rows.is_empty() && p.note.is_empty() {
            p.note = if after.is_some() {
                "没有更早的消息"
            } else if only {
                "没有未读消息"
            } else {
                "暂无消息"
            }
            .into();
        }
        if let Some(first) = rows.first()
            && rows.iter().any(|r| r.read_at.is_none())
        {
            p.actions.push(
                Command::new("全部已读", "inbox.through")
                    .key(first.notification_id)
                    .confirm("将这页最新消息及之前的消息标记为已读？"),
            );
        }
        if rows.len() == 50
            && let Some(last) = rows.last()
        {
            p.actions.push(
                Command::new("更早消息", "inbox")
                    .key(last.notification_id)
                    .arg(arg),
            );
        }
        for n in rows {
            let id = n.notification_id;
            let label = match n.status.as_deref() {
                Some("resolved") => "反馈已解决",
                Some("working") => "反馈处理中",
                _ => "反馈有新进展",
            };
            let title = n
                .title
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| label.into());
            let key = n
                .feedback_id
                .map_or_else(|| id.to_string(), |f| format!("{id}/{f}"));
            let unread = n.read_at.is_none();
            p.rows.push(Entry {
                title,
                emblem: if unread { "bell" } else { "notebook" },
                info: format!(
                    "{}  ·  {}",
                    if unread { "未读" } else { "已读" },
                    when(&n.created_at)
                ),
                actions: vec![Command::new("查看", "inbox.open").key(key)],
                flags: unread.into(),
                ..Entry::default()
            })
        }
        Ok(p)
    }
}
