//! Administrator messages and feedback share the notification stream.
//! Sites predating administrator messages reject the extra query parameter.
use super::{INVALID_RESPONSE, Result, Rules, Session, read};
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
struct Feedback {
    feedback_id: Uuid,
    message: String,
    reply: Option<String>,
    updated_at: String,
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

impl Session {
    pub fn rules(&self) -> &Rules {
        &self.site.rules
    }
    pub async fn refresh_rules(&mut self) -> Result<()> {
        let r = self
            .site
            .send(
                self.site
                    .http
                    .get(format!("{}/api/v1/site", self.site.origin())),
            )
            .await?;
        self.site.rules = read(r).await?;
        Ok(())
    }
    pub async fn unread(&mut self) -> Result<u32> {
        let mut q = Vec::new();
        if self.site.rules.site_messages {
            q.push(("include_messages", "true"));
        }
        self.get::<Summary>("me/notifications/summary", &q)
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
