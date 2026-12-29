//! Per-account, per-item rules. These revisions are independent of progress.
use super::{INVALID_RESPONSE, Result, media::MediaReader, read};
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use uuid::Uuid;

pub const MAX_REVISION: i64 = 9_007_199_254_740_991;
pub const INVALID: &str = "片头和片尾须分别为 0 至 180 的整数秒";

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Rule {
    pub revision: i64,
    pub intro_seconds: u32,
    pub outro_seconds: u32,
}
impl Rule {
    pub fn validate(self) -> Result<Self> {
        if self.intro_seconds > 180
            || self.outro_seconds > 180
            || !(0..=MAX_REVISION).contains(&self.revision)
        {
            return Err(INVALID);
        }
        Ok(self)
    }
}
#[derive(Deserialize)]
struct Reply {
    item_id: Uuid,
    #[serde(flatten)]
    rule: Rule,
}
impl MediaReader<'_> {
    pub async fn save_skip(&self, id: Uuid, rule: Rule, key: Uuid) -> Result<Rule> {
        let edit = Some((rule, key));
        let path = format!("items/{id}/skip-settings");
        rule.validate()?;
        if key.is_nil() || rule.revision == MAX_REVISION {
            return Err(INVALID_RESPONSE);
        }
        let reply = self
            .shared_request(Method::PUT, &path, StatusCode::OK, false, |r| {
                r.timeout(Duration::from_secs(4))
                    .header("Idempotency-Key", key.to_string())
                    .json(&serde_json::json!({
                        "expected_revision":rule.revision,
                        "intro_seconds":rule.intro_seconds,
                        "outro_seconds":rule.outro_seconds,
                    }))
            })
            .await?;
        let reply: Reply = read(reply).await?;
        reply.checked(id, edit)
    }
}

impl MediaReader<'_> {
    pub async fn skip_rule(&self, id: Uuid) -> Result<Rule> {
        let path = format!("items/{id}/skip-settings");
        let response = self
            .media_get(&path, StatusCode::OK, false, |r| {
                r.timeout(Duration::from_secs(4))
            })
            .await?;
        let reply: Reply = self.wait(read(response)).await?;
        reply.checked(id, None)
    }
}

impl Reply {
    fn checked(self, id: Uuid, edit: Option<(Rule, Uuid)>) -> Result<Rule> {
        if self.item_id != id
            || id.is_nil()
            || edit.is_some_and(|(r, _)| {
                self.rule
                    != (Rule {
                        revision: r.revision + 1,
                        ..r
                    })
            })
        {
            return Err(INVALID_RESPONSE);
        }
        self.rule.validate().map_err(|_| INVALID_RESPONSE)
    }
}
