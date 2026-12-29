//! Administrator messages and feedback share the notification stream.
//! Sites predating administrator messages reject the extra query parameter.
use super::{INVALID_RESPONSE, Result, Rules, Session, media::MediaReader, read};
use reqwest::{Method, StatusCode};
use serde::Deserialize;
use uuid::Uuid;

#[derive(Deserialize)]
pub struct Notice {
    pub notification_id: Uuid,
    pub feedback_id: Option<Uuid>,
    pub title: Option<String>,
    pub status: Option<String>,
    pub kind: Option<String>,
    pub created_at: String,
    pub read_at: Option<String>,
}
#[derive(Deserialize)]
struct Message {
    message_id: Uuid,
    title: String,
    body: String,
    created_at: String,
}
#[derive(Deserialize)]
pub struct Feedback {
    pub feedback_id: Uuid,
    pub item_id: Option<Uuid>,
    pub message: String,
    pub reply: Option<String>,
    pub updated_at: String,
    pub status: String,
    pub category: Option<String>,
    pub revision: Option<i64>,
}
#[derive(Deserialize)]
struct Summary {
    unread: u32,
}
pub struct Content {
    pub title: String,
    pub text: String,
    pub when: String,
}

impl super::Site {
    async fn fetch_rules(&self) -> Result<Rules> {
        let response = self
            .send(self.http.get(format!("{}/api/v1/site", self.origin())))
            .await?;
        read(response).await
    }
}

// A passive notification refresh must not hold the account lock across
// either the public settings GET or the authenticated summary GET.
impl MediaReader<'_> {
    pub async fn unread(&self, refresh: bool) -> Result<u32> {
        if refresh {
            let site = self
                .wait(async { Ok(self.account.lock().await.site.clone()) })
                .await?;
            let rules = self.wait(site.fetch_rules()).await?;
            let mut s = self.wait(async { Ok(self.account.lock().await) }).await?;
            if !s.is_active() {
                return Err(super::NEED_LOGIN);
            }
            if s.network_state() < 0 {
                return Err(super::lan::PAUSED);
            }
            s.site.rules = rules;
        }
        let messages = {
            let s = self.wait(async { Ok(self.account.lock().await) }).await?;
            if s.rules().name.is_none() {
                return Ok(0);
            }
            s.rules().site_messages
        };
        match self
            .get::<Summary>("me/notifications/summary", summary_args(messages))
            .await
        {
            // Older sites may publish announcements without an inbox.
            Err(super::sync::MISSING) => Ok(0),
            result => result.map(|s| s.unread),
        }
    }
}

fn summary_args(messages: bool) -> &'static [(&'static str, &'static str)] {
    if messages {
        &[("include_messages", "true")]
    } else {
        &[]
    }
}

impl Session {
    pub fn rules(&self) -> &Rules {
        &self.site.rules
    }
    pub async fn refresh_rules(&mut self) -> Result<()> {
        self.site.rules = self.site.fetch_rules().await?;
        Ok(())
    }
    pub async fn unread(&mut self) -> Result<u32> {
        self.get::<Summary>(
            "me/notifications/summary",
            summary_args(self.site.rules.site_messages),
        )
        .await
        .map(|s| s.unread)
    }
    pub async fn inbox(&mut self, after: Option<Uuid>, unread: bool) -> Result<Vec<Notice>> {
        let mut q = vec![("recent", "true")];
        if self.site.rules.site_messages {
            q.push(("include_messages", "true"));
        }
        if unread {
            q.push(("unread", "true"));
        }
        let cursor = after.map(|v| v.to_string());
        if let Some(v) = &cursor {
            q.push(("after", v.as_str()));
        }
        let rows: Vec<Notice> = self.get("me/notifications", &q).await?;
        if rows.len() > 50
            || rows.iter().any(|n| {
                n.notification_id.is_nil()
                    || Some(n.notification_id) == after
                    || match n.kind.as_deref() {
                        Some("message") => {
                            !self.site.rules.site_messages || n.feedback_id.is_some()
                        }
                        _ => n.feedback_id.is_none(),
                    }
            })
        {
            return Err(INVALID_RESPONSE);
        }
        Ok(rows)
    }
    pub async fn feedbacks(&mut self, after: Option<Uuid>) -> Result<Vec<Feedback>> {
        let mut args = vec![("recent", "true")];
        let cursor = after.map(|v| v.to_string());
        if let Some(k) = &cursor {
            args.push(("after", k.as_str()));
        }
        let rows: Vec<Feedback> = self.get("me/feedback", &args).await?;
        if rows.len() > 50
            || rows.iter().any(|v| {
                v.feedback_id.is_nil()
                    || Some(v.feedback_id) == after
                    || v.revision.is_some_and(|r| r < 0)
                    || v.item_id.is_some_and(|i| i.is_nil())
            })
        {
            return Err(INVALID_RESPONSE);
        }
        Ok(rows)
    }
    pub async fn send_feedback(
        &mut self,
        category: &str,
        message: &str,
        album: Option<(Uuid, Uuid)>,
    ) -> Result<Feedback> {
        let text = message.trim();
        if text.is_empty() || text.chars().count() > 2000 {
            return Err("反馈内容须为 1 至 2000 个字符");
        }
        match category {
            "general" | "metadata" | "playback" | "dispute" => (),
            "request" if self.rules().book_requests && album.is_none() => {
                if text.chars().count() > 1200
                    || text.lines().next().unwrap_or_default().chars().count() > 200
                {
                    return Err("求书首行书名最多 200 个字，全文最多 1200 个字");
                }
            }
            _ => return Err("站点不支持此反馈类型"),
        }
        let mut body = serde_json::json!({"category":category,"message":text,"source":"personal"});
        if let Some((item, version)) = album {
            body["item_id"] = item.to_string().into();
            body["media_version_id"] = version.to_string().into();
            body["source"] = "detail".into();
        }
        let data: Feedback = read(
            self.authorized(Method::POST, "me/feedback", StatusCode::CREATED, |r| {
                r.json(&body)
            })
            .await?,
        )
        .await?;
        if data.feedback_id.is_nil()
            || data.message != text
            || album.is_some_and(|(id, _)| data.item_id != Some(id))
        {
            return Err("站点回执不完整，请先刷新反馈记录");
        }
        Ok(data)
    }
    pub async fn hide_feedback(&mut self, id: Uuid, revision: i64) -> Result<()> {
        if revision < 0 {
            return Err(INVALID_RESPONSE);
        }
        self.authorized(
            Method::DELETE,
            &format!("me/feedback/{id}"),
            StatusCode::NO_CONTENT,
            |r| r.query(&[("revision", revision)]),
        )
        .await?;
        Ok(())
    }
    pub async fn notice(&mut self, id: Uuid, feedback: Option<Uuid>) -> Result<Content> {
        if let Some(f) = feedback {
            let data: Feedback = self.get(&format!("me/feedback/{f}"), &[]).await?;
            if data.feedback_id != f {
                return Err(INVALID_RESPONSE);
            }
            Ok(Content {
                title: "反馈详情".into(),
                text: format!(
                    "我的反馈\n{}\n\n站点回复\n{}",
                    data.message,
                    data.reply
                        .filter(|r| !r.is_empty())
                        .unwrap_or_else(|| "暂无回复".into())
                ),
                when: data.updated_at,
            })
        } else {
            if !self.site.rules.site_messages {
                return Err(INVALID_RESPONSE);
            }
            let data: Message = self.get(&format!("me/messages/{id}"), &[]).await?;
            if data.message_id != id {
                return Err(INVALID_RESPONSE);
            }
            Ok(Content {
                title: data.title,
                text: data.body,
                when: data.created_at,
            })
        }
    }
    pub async fn mark_notice(&mut self, id: Uuid, through: bool) -> Result<()> {
        let path = format!("me/notifications/{id}");
        if through {
            let extra = if self.site.rules.site_messages {
                "?include_messages=true"
            } else {
                ""
            };
            self.change(
                Method::PUT,
                &format!("{path}/read-through{extra}"),
                StatusCode::OK,
            )
            .await?;
        } else {
            self.change(Method::PUT, &format!("{path}/read"), StatusCode::NO_CONTENT)
                .await?;
        }
        Ok(())
    }
    pub async fn dismiss_notice(&mut self, id: Uuid) -> Result<()> {
        self.change(
            Method::DELETE,
            &format!("me/notifications/{id}"),
            StatusCode::NO_CONTENT,
        )
        .await?;
        Ok(())
    }
}
