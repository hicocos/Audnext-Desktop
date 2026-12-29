//! Same-origin synchronization. A retry always refers to the original JSON and device.
use super::*;
use crate::{library::Page, media::Point};
use reqwest::Method;
use serde_json::Value;

pub const MISSING: &str = "记录不存在或暂无访问权限";
pub const ARCHIVED: &str = "同步期限已过，本机保留未确认记录";
pub const CHANGED: &str = "进度已变化，请重新确认";

#[derive(Clone, Deserialize, PartialEq, Eq)]
pub struct Conflict {
    pub conflict_id: Uuid,
    pub branch_id: Uuid,
    pub item_id: Uuid,
    pub branch_position: Point,
    pub current_media_version_id: Option<Uuid>,
    pub current: Current,
    state: String,
}
#[derive(Clone, Deserialize, PartialEq, Eq)]
pub struct Current {
    item_id: Uuid,
    revision: i64,
    pub position: Option<Point>,
}
#[derive(Clone, Copy)]
pub enum Choice {
    Branch,
    Current,
    Position(Point),
}

impl Conflict {
    fn valid(&self) -> bool {
        let point = |p: Point| {
            !p.media_version_id.is_nil()
                && !p.track_id.is_nil()
                && (0..=9_007_199_254_740_991).contains(&p.book_ms)
                && (0..=p.book_ms).contains(&p.track_ms)
        };
        self.state == "pending"
            && !self.conflict_id.is_nil()
            && !self.branch_id.is_nil()
            && !self.item_id.is_nil()
            && self.current.item_id == self.item_id
            && (0..=9_007_199_254_740_991).contains(&self.current.revision)
            && self.current_media_version_id.is_none_or(|v| !v.is_nil())
            && point(self.branch_position)
            && self.current.position.is_none_or(point)
    }
}
pub(super) fn batch_limit(me: &Value) -> Result<usize> {
    let limit = me["limits"]["sync_batch"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or(INVALID_RESPONSE)?;
    Ok(limit.min(24) as usize)
}

impl media::MediaReader<'_> {
    pub async fn sync_limit(&self) -> Result<usize> {
        // A validated limit from the sidebar belongs to this login only.
        // Older sites and early sync work still use the normal request.
        if let Some(limit) = self
            .wait(async { Ok(self.account.lock().await.sync_hint.take()) })
            .await?
        {
            return Ok(limit);
        }
        let response = self
            .media_get("me", StatusCode::OK, false, |r| {
                r.timeout(Duration::from_secs(4))
            })
            .await?;
        batch_limit(&self.wait(read(response)).await?)
    }
}

impl Session {
    pub async fn pending_conflicts(&mut self, cursor: &str) -> Result<Page<Conflict>> {
        if cursor.len() > 2048 || cursor.contains('\0') {
            return Err(BAD_QUERY);
        }
        let mut params = vec![("state", "pending"), ("limit", "24")];
        if !cursor.is_empty() {
            params.push(("cursor", cursor))
        }
        let page: Page<Conflict> = self.get("sync/conflicts", &params).await?;
        let mut seen = std::collections::HashSet::new();
        if page.items.len() > 24
            || page
                .items
                .iter()
                .any(|c| !c.valid() || !seen.insert(c.conflict_id))
            || page.next_cursor.as_ref().is_some_and(|s| {
                s.len() > 2048
                    || s.is_empty()
                    || s.contains('\0')
                    || s == cursor
                    || page.items.is_empty()
            })
        {
            return Err(INVALID_RESPONSE);
        }
        Ok(page)
    }
    pub async fn pending_conflict(&mut self, id: Uuid) -> Result<Conflict> {
        let row: Conflict =
            serde_json::from_value(self.conflict(id).await?).map_err(|_| INVALID_RESPONSE)?;
        if row.state == "resolved" {
            return Err(CHANGED);
        }
        if row.conflict_id != id || !row.valid() {
            return Err(INVALID_RESPONSE);
        }
        Ok(row)
    }
    pub async fn choose_position(
        &mut self,
        shown: &Conflict,
        choice: Choice,
        request_id: Uuid,
    ) -> Result<Value> {
        if request_id.is_nil() || !shown.valid() {
            return Err(CHANGED);
        }
        let version = shown.current_media_version_id.ok_or(CHANGED)?;
        let (name, mode, selected) = match choice {
            Choice::Branch if shown.branch_position.media_version_id == version => {
                ("branch", "progress", Some(shown.branch_position))
            }
            Choice::Current => ("current", "history_only", None),
            Choice::Position(point) if point.media_version_id == version => {
                ("position", "history_only", Some(point))
            }
            _ => return Err(CHANGED),
        };
        let id = shown.conflict_id;
        if self.pending_conflict(id).await? != *shown {
            return Err(CHANGED);
        }
        let mut body = serde_json::json!({"choice":name,"expected_revision":shown.current.revision,"expected_media_version_id":version});
        if let Choice::Position(point) = choice {
            body["position"] = serde_json::json!(point)
        }
        let value = self.resolve(id, &body.to_string(), request_id).await?;
        let progress = &value["progress"];
        if value["conflict_id"] != id.to_string()
            || value["state"] != "resolved"
            || value["choice"] != name
            || value["branch_mode"] != mode
            || progress["item_id"] != shown.item_id.to_string()
            || progress["revision"] != shown.current.revision + 1
            || value["next_base_revision"] != progress["revision"]
            || selected.is_some_and(|p| progress["position"] != serde_json::json!(p))
        {
            return Err("站点回执与选择不符，请重新检查进度");
        }
        Ok(value)
    }

    pub async fn sync_limit(&mut self) -> Result<usize> {
        batch_limit(&self.sync_request("me", None, None).await?)
    }

    async fn sync_request(
        &mut self,
        path: &str,
        payload: Option<&str>,
        key: Option<Uuid>,
    ) -> Result<Value> {
        let method = if payload.is_some() {
            Method::POST
        } else {
            Method::GET
        };
        let response = self
            .authorized(method, path, StatusCode::OK, |r| {
                sync_payload(r, payload, key)
            })
            .await?;
        read(response).await
    }

    pub async fn conflict(&mut self, id: Uuid) -> Result<Value> {
        self.sync_request(&format!("sync/conflicts/{id}"), None, None)
            .await
    }
    pub async fn resolve(&mut self, id: Uuid, body: &str, key: Uuid) -> Result<Value> {
        self.sync_request(
            &format!("sync/conflicts/{id}/resolve"),
            Some(body),
            Some(key),
        )
        .await
    }
}

fn sync_payload(
    mut r: reqwest::RequestBuilder,
    payload: Option<&str>,
    key: Option<Uuid>,
) -> reqwest::RequestBuilder {
    if let Some(body) = payload {
        r = r
            .header("Content-Type", "application/json")
            .body(body.to_owned());
    }
    if let Some(id) = key {
        r = r.header("Idempotency-Key", id.to_string());
    }
    r.timeout(Duration::from_secs(4))
}

/// Only the journal worker submits stored batches. Unlike a disposable
/// thumbnail or query, its writes have no cancellation flag. Lost receipts
/// are recovered by id before replaying the original bytes.
pub struct BatchClient<'a>(media::MediaReader<'a>);

impl<'a> BatchClient<'a> {
    pub fn new(account: &'a tokio::sync::Mutex<Session>) -> Self {
        Self(media::MediaReader::new(account))
    }

    async fn sync_request(
        &self,
        path: &str,
        payload: Option<&str>,
        key: Option<Uuid>,
    ) -> Result<Value> {
        let method = if payload.is_some() {
            Method::POST
        } else {
            Method::GET
        };
        let response = self
            .0
            .shared_request(method, path, StatusCode::OK, false, |r| {
                sync_payload(r, payload, key)
            })
            .await?;
        read(response).await
    }

    pub async fn submit(&self, body: &str) -> Result<Value> {
        self.sync_request("sync/batches", Some(body), None).await
    }
    pub async fn receipt(&self, id: Uuid) -> Result<Option<Value>> {
        match self
            .sync_request(&format!("sync/batches/{id}"), None, None)
            .await
        {
            Ok(v) => Ok(Some(v)),
            Err(MISSING) => Ok(None),
            Err(e) => Err(e),
        }
    }
    pub async fn verify_playable(&self, id: Uuid) -> Result<()> {
        let detail: Detail = self.0.get(&format!("items/{id}"), &[]).await?;
        if detail.item_id != id || !detail.permissions.play {
            return Err(MISSING);
        }
        Ok(())
    }
    pub async fn conflict(&self, id: Uuid) -> Result<Value> {
        self.sync_request(&format!("sync/conflicts/{id}"), None, None)
            .await
    }
    pub async fn resolve(&self, id: Uuid, body: &str, key: Uuid) -> Result<Value> {
        self.sync_request(
            &format!("sync/conflicts/{id}/resolve"),
            Some(body),
            Some(key),
        )
        .await
    }
}
