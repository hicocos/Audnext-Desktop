//! Personal record visibility, independent of progress writes and bookmarks.
//! The server owns the opaque snapshot. Never infer that equal counts refer
//! to the same records, or widen a selection when a server rejects it.
use super::*;
use reqwest::Method;
use serde_json::json;
use std::collections::HashMap;

pub struct RecentPage {
    pub books: Books,
    pub revisions: HashMap<Uuid, i64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Recent(bool), // false: in progress, true: completion history
    History(Uuid),
    Inbox { unread: bool, messages: bool },
}
impl Scope {
    fn shelf(completed: bool) -> &'static str {
        if completed {
            "completed"
        } else {
            "in_progress"
        }
    }
}
#[derive(Deserialize)]
pub struct Selection {
    pub count: u32,
    pub more: bool,
    snapshot: String,
}
impl Selection {
    fn valid(&self) -> bool {
        self.count <= 10_000
            && (!self.more || self.count == 10_000)
            && self.snapshot.len() == 64
            && self
                .snapshot
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }
}
pub const CHANGED: &str = "记录已变化，请刷新后重新核对";
fn error(reason: &'static str) -> &'static str {
    match reason {
        DEVICE_CONFLICT | sync::CHANGED => CHANGED,
        sync::MISSING | BAD_QUERY => "目标记录已失效，或本站暂不支持此操作",
        _ => reason,
    }
}

impl Session {
    pub async fn remove_recent(
        &mut self,
        completed: bool,
        item: Uuid,
        revision: i64,
    ) -> Result<()> {
        if item.is_nil() || revision < 0 {
            return Err(CHANGED);
        }
        let shelf = Scope::shelf(completed);
        self.change(
            Method::DELETE,
            &format!("me/recent/{item}?shelf={shelf}&revision={revision}"),
            StatusCode::NO_CONTENT,
        )
        .await
        .map(|_| ())
        .map_err(error)
    }
    pub async fn remove_interval(&mut self, item: Uuid, event: Uuid) -> Result<()> {
        if item.is_nil() || event.is_nil() {
            return Err(CHANGED);
        }
        self.change(
            Method::DELETE,
            &format!("items/{item}/history/{event}"),
            StatusCode::NO_CONTENT,
        )
        .await
        .map(|_| ())
        .map_err(error)
    }
    pub async fn clean_records(
        &mut self,
        scope: Scope,
        previous: Option<&Selection>,
    ) -> Result<Selection> {
        let (path, mut body) = match scope {
            Scope::Recent(completed) => (
                "me/recent/cleanup".into(),
                json!({"shelf":Scope::shelf(completed)}),
            ),
            Scope::History(item) if !item.is_nil() => {
                (format!("items/{item}/history/cleanup"), json!({}))
            }
            Scope::Inbox { unread, messages } if messages == self.rules().site_messages => {
                let mut body = json!({"unread":unread});
                if messages {
                    body["include_messages"] = true.into();
                }
                ("me/notifications/cleanup".into(), body)
            }
            _ => return Err(CHANGED),
        };
        if let Some(preview) = previous {
            if preview.count == 0 || !preview.valid() {
                return Err(CHANGED);
            }
            body["snapshot"] = json!(preview.snapshot);
        }
        let result: Selection = read(
            self.authorized(Method::POST, &path, StatusCode::OK, |r| r.json(&body))
                .await
                .map_err(error)?,
        )
        .await?;
        if !result.valid()
            || previous
                .is_some_and(|old| old.snapshot != result.snapshot || old.count != result.count)
        {
            return Err("未能核对清理结果，请重新打开列表");
        }
        Ok(result)
    }
}
