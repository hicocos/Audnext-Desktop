use super::{
    inbox::when,
    library::{id, revision},
    panels::{Command as Cmd, Entry, Panel},
    *,
};
use audnext_site::inbox::Feedback;

fn receipt(row: Feedback) -> Entry {
    let kind = match row.category.as_deref() {
        Some("playback") => "播放问题",
        Some("metadata") => "书目信息",
        Some("request") => "求书",
        Some("dispute") => "申诉",
        _ => "意见反馈",
    };
    let status = match row.status.as_str() {
        "working" => "处理中",
        "resolved" => "已解决",
        _ => "待处理",
    };
    let mut note = row.message;
    if let Some(text) = row.reply.filter(|v| !v.trim().is_empty()) {
        note.push_str("\n\n站点回复\n");
        note.push_str(&text);
    }
    let mut e = Entry {
        title: format!("{kind}  ·  {status}"),
        info: when(&row.updated_at),
        detail: note,
        ..Default::default()
    };
    if let Some(value) = row.revision {
        e.actions.push(
            Cmd::new("从我的列表移除", "feedback.hide")
                .key(row.feedback_id)
                .arg(value)
                .confirm("仅从我的反馈列表移除。站点仍可处理，收到新回复时会再次显示。"),
        );
    }
    e
}

impl Reader {
    pub(super) fn feedback_panel(
        &mut self,
        action: &str,
        key: &str,
        value: &str,
        arg: i64,
    ) -> Result<Panel> {
        let mut p = Panel {
            title: "意见反馈".into(),
            note: "请勿填写密码、验证码或其他敏感信息。".into(),
            actions: vec![
                Cmd::new("我的反馈", "feedback"),
                Cmd::new("消息中心", "inbox"),
            ],
            ..Default::default()
        };
        let requests = self
            .online(async |s| Ok(s.rules().book_requests))
            .unwrap_or(false);
        if action == "feedback.send" {
            let (kind, target) = key.split_once(':').ok_or(INVALID_PAGE)?;
            let attached = if target.is_empty() {
                None
            } else {
                self.verify_album(target)?;
                Some(self.album_context()?)
            };
            let data = self.online(async |s| s.send_feedback(kind, value, attached).await)?;
            p.rows.push(receipt(data));
            p.note = "已提交，可在「我的反馈」查看进展。".into();
            return Ok(p);
        }
        if action == "feedback.hide" {
            let target = id(key)?;
            self.online(async |s| s.hide_feedback(target, arg).await)
                .map_err(revision)?;
            p.note = "已从个人列表移除，不影响站点处理。".into();
        }
        let attached = action == "feedback.album";
        let book = if attached {
            self.verify_album(key)?;
            self.selected
                .as_ref()
                .map(|b| b.album.title.clone())
                .ok_or(INVALID_PAGE)?
        } else {
            String::new()
        };
        let help = if attached {
            format!("将附上《{book}》的书目编号和音频版本。最多 2000 字，请勿填写凭据。")
        } else {
            "只向本站提交输入的文字和分类，最多 2000 字。请勿填写凭据。".into()
        };
        for (label, kind) in [
            ("意见建议", "general"),
            ("播放问题", "playback"),
            ("书目信息", "metadata"),
            ("申诉", "dispute"),
        ] {
            if attached && kind == "dispute" {
                continue;
            }
            p.actions.push(
                Cmd::new(label, "feedback.send")
                    .key(format!("{kind}:{}", if attached { key } else { "" }))
                    .prompt(&help, ""),
            );
        }
        if attached {
            p.title = "本书反馈".into();
            p.rows.push(Entry {
                title: book,
                info: "将附上书目编号和音频版本。不想附上书目时，可先点「我的反馈」。".into(),
                ..Default::default()
            });
            return Ok(p);
        }
        if requests {
            p.actions
                .push(Cmd::new("求书", "feedback.send").key("request:").prompt(
                    "第一行填写书名，最多 200 字。可另起一行补充作者等信息，全文最多 1200 字。",
                    "",
                ));
        }
        let cursor = if action == "feedback" && !key.is_empty() {
            Some(id(key)?)
        } else {
            None
        };
        let rows = self.online(async |s| s.feedbacks(cursor).await)?;
        if rows.len() == 50
            && let Some(last) = rows.last()
        {
            p.actions
                .push(Cmd::new("更早记录", "feedback").key(last.feedback_id));
        }
        p.rows.extend(rows.into_iter().map(receipt));
        if p.rows.is_empty() && action == "feedback" {
            p.note = "暂无反馈记录。请选择分类提交，请勿填写密码或验证码。".into();
        }
        Ok(p)
    }
}
