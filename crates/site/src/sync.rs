//! Same-origin synchronization. A retry always refers to the original JSON and device.
use super::*;
use reqwest::Method;
use serde_json::Value;

pub const MISSING: &str = "记录不存在或暂无访问权限";
pub const ARCHIVED: &str = "同步期限已过，本机保留未确认记录";
pub const CHANGED: &str = "进度已变化，请重新确认";

impl Session {
    pub async fn sync_limit(&mut self) -> Result<usize> {
        let me = self.sync_request("me", None, None).await?;
        let limit = me["limits"]["sync_batch"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or(INVALID_RESPONSE)?;
        Ok(limit.min(24) as usize)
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
                let mut r = r.timeout(Duration::from_secs(4));
                if let Some(body) = payload {
                    r = r
                        .header("Content-Type", "application/json")
                        .body(body.to_owned());
                }
                if let Some(id) = key {
                    r = r.header("Idempotency-Key", id.to_string());
                }
                r
            })
            .await?;
        read(response).await
    }

    pub async fn submit(&mut self, body: &str) -> Result<Value> {
        self.sync_request("sync/batches", Some(body), None).await
    }
    pub async fn receipt(&mut self, id: Uuid) -> Result<Option<Value>> {
        match self
            .sync_request(&format!("sync/batches/{id}"), None, None)
            .await
        {
            Ok(v) => Ok(Some(v)),
            Err(MISSING) => Ok(None),
            Err(e) => Err(e),
        }
    }
    pub async fn verify_playable(&mut self, id: Uuid) -> Result<()> {
        let detail: Detail = self.get(&format!("items/{id}"), &[]).await?;
        if detail.item_id != id || !detail.permissions.play {
            return Err(MISSING);
        }
        Ok(())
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
