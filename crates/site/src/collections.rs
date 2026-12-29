//! Named reading lists. The server's all-zero queue is intentionally excluded.
use super::{INVALID_RESPONSE, Result, Session, media::Track};
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

#[derive(Serialize, Deserialize, Clone)]
pub struct Collection {
    pub collection_id: Uuid,
    pub name: Option<String>,
    pub revision: i64,
    pub item_count: Option<usize>,
    pub track_count: Option<usize>,
    pub items: Vec<Entry>,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Preview {
    pub playable: bool,
    pub duration_ms: Option<i64>,
    pub cover_url: Option<String>,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Entry {
    pub item_id: Uuid,
    pub title: String,
    pub source_track_id: Option<Uuid>,
    pub track: Option<Track>,
    pub media_version_id: Option<Uuid>,
    pub track_current: Option<bool>,
    pub preview: Option<Preview>,
}
#[derive(Clone, Copy, Eq, PartialEq, Hash, Serialize)]
pub struct Member {
    pub item_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_id: Option<Uuid>,
}
#[derive(Serialize, Clone, Copy)]
pub struct GroupMove {
    pub entry: Member,
    pub anchor: Member,
    pub after: bool,
}

impl Entry {
    /// The server keeps source_track_id stable across media revisions.
    /// Playback and duplicate detection must use the resolved current track.
    pub fn playing(&self) -> Option<Member> {
        if self.track_current == Some(false) || self.preview.as_ref().is_some_and(|v| !v.playable) {
            return None;
        }
        let track_id = match self.source_track_id {
            Some(_) => {
                self.media_version_id.filter(|id| !id.is_nil())?;
                Some(
                    self.track
                        .as_ref()
                        .filter(|t| !t.track_id.is_nil())?
                        .track_id,
                )
            }
            None if self.track.is_none() => None,
            None => return None,
        };
        Some(Member {
            item_id: self.item_id,
            track_id,
        })
    }
    pub fn cover(&self) -> Option<crate::media::Cover> {
        let url = self.preview.as_ref()?.cover_url.as_deref()?;
        crate::media::Cover::parse(url).filter(|c| {
            self.media_version_id
                .is_none_or(|v| c.media_version_id == v)
        })
    }
    pub fn member(&self) -> Member {
        Member {
            item_id: self.item_id,
            track_id: self.source_track_id,
        }
    }
}

impl Session {
    pub async fn collections(
        &mut self,
        id: Option<Uuid>,
        summary: bool,
    ) -> Result<Vec<Collection>> {
        #[derive(Deserialize)]
        struct Lists {
            items: Vec<Collection>,
        }
        let mut q = vec![("named_only", "true")];
        if self.rules().collection_tracks {
            q.push(("include_tracks", "true"));
        }
        if summary {
            q.push(("summary", "true"));
        } else {
            q.push(("preview", "true"));
        }
        let key = id.map(|v| v.to_string());
        if let Some(key) = key.as_deref() {
            q.push(("collection_id", key));
        }
        let mut data: Lists = self.get("me/collections", &q).await?;
        data.items.retain(|v| {
            !v.collection_id.is_nil()
                && v.name
                    .as_deref()
                    .is_some_and(|name| !name.trim().is_empty())
        });
        for c in &data.items {
            if c.revision < 1
                || id.is_some_and(|id| c.collection_id != id)
                || c.items.iter().any(|x| {
                    x.item_id.is_nil()
                        || x.source_track_id
                            .is_some_and(|v| v.is_nil() || !self.rules().collection_tracks)
                })
            {
                return Err(INVALID_RESPONSE);
            }
        }
        Ok(data.items)
    }
    pub async fn edit_collection(
        &mut self,
        id: Uuid,
        expected: i64,
        name: &str,
        base: &[Member],
        new: &[Member],
    ) -> Result<()> {
        self.save_collection(id, expected, name, base, new, None)
            .await
    }

    pub async fn move_collection_group(
        &mut self,
        id: Uuid,
        expected: i64,
        name: &str,
        movement: GroupMove,
    ) -> Result<()> {
        if !self.rules().collection_group_moves || expected < 1 || movement.entry == movement.anchor
        {
            return Err(INVALID_RESPONSE);
        }
        self.save_collection(id, expected, name, &[], &[], Some(movement))
            .await
    }

    async fn save_collection(
        &mut self,
        id: Uuid,
        expected: i64,
        name: &str,
        base: &[Member],
        new: &[Member],
        movement: Option<GroupMove>,
    ) -> Result<()> {
        #[derive(Deserialize)]
        struct Saved {
            collection_id: Uuid,
            revision: i64,
        }
        let name = name.trim();
        if !(1..=100).contains(&name.chars().count()) || name.chars().any(char::is_control) {
            return Err("书单名称需为 1 至 100 个字符");
        }
        if id.is_nil() || expected < 0 {
            return Err(INVALID_RESPONSE);
        }
        let mut body = json!({"name":name,"expected_revision":expected});
        if let Some(move_group) = movement {
            body["group_moves"] = json!([move_group]);
        } else if self.rules().collection_tracks {
            body["entries"] = json!(new);
            body["base_entries"] = json!(base);
        } else {
            if base.iter().chain(new).any(|m| m.track_id.is_some()) {
                return Err("站点暂不支持选集书单");
            }
            body["item_ids"] = json!(new.iter().map(|m| m.item_id).collect::<Vec<_>>());
            body["base_item_ids"] = json!(base.iter().map(|m| m.item_id).collect::<Vec<_>>());
        }
        let response: Saved = self
            .write_json(Method::PUT, &format!("me/collections/{id}"), body)
            .await?;
        if response.collection_id != id || response.revision <= expected {
            return Err(INVALID_RESPONSE);
        }
        Ok(())
    }
    pub async fn delete_collection(&mut self, id: Uuid, revision: i64) -> Result<()> {
        if id.is_nil() || revision < 1 {
            return Err(INVALID_RESPONSE);
        }
        let more = if self.rules().collection_tracks {
            "&include_tracks=true"
        } else {
            ""
        };
        self.change(
            Method::DELETE,
            &format!("me/collections/{id}?expected_revision={revision}{more}"),
            StatusCode::NO_CONTENT,
        )
        .await?;
        Ok(())
    }
}
