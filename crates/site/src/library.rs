//! Personal library features, all relative to the authenticated reader origin.
use super::{
    INVALID_RESPONSE, Result, Session,
    media::{MediaReader, Point, Track},
    read,
};
use reqwest::{Method, StatusCode};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}
#[derive(Deserialize, serde::Serialize, Clone, PartialEq, Eq)]
pub struct Mark {
    pub item_id: Uuid,
    pub bookmark_id: Uuid,
    pub position: Point,
    pub revision: i64,
    pub note: String,
    pub updated_at: String,
}
#[derive(Deserialize)]
pub struct History {
    pub event_id: Option<Uuid>,
    pub position: Point,
    pub interval_start: Point,
    pub listened_ms: i64,
    pub committed_at: String,
}
#[derive(Deserialize)]
pub struct Brief {
    pub item_id: Uuid,
    pub title: String,
    pub media_version_id: Option<Uuid>,
}
#[derive(Deserialize)]
pub struct Favorite {
    pub item: Brief,
    pub track: Track,
    pub playable: bool,
    pub media_version_id: Uuid,
    pub added_at: String,
}
#[derive(Deserialize)]
pub struct Group {
    pub item: Brief,
    pub track_count: u32,
}
#[derive(Deserialize)]
pub struct Favorites {
    pub media_version_id: Option<Uuid>,
    pub track_ids: Vec<Uuid>,
}
#[derive(Deserialize)]
pub struct Completion {
    pub item_id: Uuid,
    pub revision: i64,
    pub completed: bool,
}
#[derive(Deserialize)]
pub struct Listening {
    pub start_date: String,
    pub totals: Activity,
    pub previous: Option<Activity>,
    pub series: Vec<Activity>,
    #[serde(default)]
    pub previous_series: Vec<Activity>,
    pub top: Vec<Activity>,
}
#[derive(Deserialize)]
pub struct Activity {
    pub listened_ms: i64,
    #[serde(default)]
    pub books: u32,
    #[serde(default)]
    pub label: String,
    pub item_id: Option<Uuid>,
    #[serde(default)]
    pub title: String,
}

impl MediaReader<'_> {
    pub async fn favorite_tracks(&self, id: Uuid) -> Result<Favorites> {
        self.get(&format!("me/track-favorites/{id}"), &[]).await
    }
}

impl Session {
    async fn reader_page<T: DeserializeOwned>(
        &mut self,
        path: &str,
        cursor: &str,
        item: Option<Uuid>,
    ) -> Result<Page<T>> {
        if cursor.len() > 2048 || cursor.contains('\0') {
            return Err(INVALID_RESPONSE);
        }
        let mut params = vec![("limit", "50")];
        if !cursor.is_empty() {
            params.push(("cursor", cursor));
        }
        let id = item.map(|id| id.to_string());
        if let Some(id) = &id {
            params.push(("item_id", id));
        }
        let page: Page<T> = self.get(path, &params).await?;
        if page.items.len() > 50
            || page.next_cursor.as_ref().is_some_and(|v| {
                v.is_empty() || v.len() > 2048 || v == cursor || page.items.is_empty()
            })
        {
            return Err(INVALID_RESPONSE);
        }
        Ok(page)
    }
    pub async fn favorites(&mut self, album: Option<Uuid>, cursor: &str) -> Result<Page<Favorite>> {
        let page: Page<Favorite> = self
            .reader_page("me/track-favorites", cursor, album)
            .await?;
        if page.items.iter().any(|f| {
            f.item.item_id.is_nil()
                || f.track.track_id.is_nil()
                || album.is_some_and(|id| id != f.item.item_id)
                || f.track.offset_ms < 0
                || f.track.duration_ms <= 0
        }) {
            return Err(INVALID_RESPONSE);
        }
        Ok(page)
    }
    pub async fn favorite_albums(&mut self, cursor: &str) -> Result<Page<Group>> {
        self.reader_page("me/track-favorites/albums", cursor, None)
            .await
    }
    pub async fn favorite_tracks(&mut self, id: Uuid) -> Result<Favorites> {
        self.get(&format!("me/track-favorites/{id}"), &[]).await
    }
    pub async fn favorite_track(&mut self, id: Uuid, track: Uuid, save: bool) -> Result<()> {
        self.change(
            if save { Method::PUT } else { Method::DELETE },
            &format!("me/track-favorites/{id}/{track}"),
            StatusCode::NO_CONTENT,
        )
        .await?;
        Ok(())
    }
    pub async fn history(&mut self, id: Uuid, cursor: &str) -> Result<Page<History>> {
        self.reader_page(&format!("items/{id}/history"), cursor, None)
            .await
    }
    pub async fn bookmarks(&mut self, id: Uuid, cursor: &str) -> Result<Page<Mark>> {
        let list: Page<Mark> = self
            .reader_page(&format!("items/{id}/bookmarks"), cursor, None)
            .await?;
        if list.items.iter().any(|m| {
            m.item_id != id
                || m.revision < 0
                || m.bookmark_id.is_nil()
                || m.position.book_ms < 0
                || m.note.chars().count() > 2048
                || m.note.contains('\0')
        }) {
            return Err(INVALID_RESPONSE);
        }
        Ok(list)
    }
    pub(super) async fn write_json<T: DeserializeOwned>(
        &mut self,
        method: Method,
        path: &str,
        body: Value,
    ) -> Result<T> {
        let status = if method == Method::POST {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        };
        let key = Uuid::new_v4().to_string();
        read(
            self.authorized(method, path, status, |r| {
                r.header("Idempotency-Key", &key).json(&body)
            })
            .await?,
        )
        .await
    }
    pub async fn add_mark(
        &mut self,
        id: Uuid,
        point: Point,
        note: &str,
        key: Uuid,
    ) -> Result<Mark> {
        validate_note(note)?;
        let path = format!("items/{id}/bookmarks");
        let body = json!({"position":point,"note":note});
        let mark: Mark = read(
            self.authorized(Method::POST, &path, StatusCode::CREATED, |r| {
                r.header("Idempotency-Key", key.to_string()).json(&body)
            })
            .await?,
        )
        .await?;
        if mark.item_id != id
            || mark.position != point
            || mark.note != note
            || mark.bookmark_id.is_nil()
            || mark.revision < 0
        {
            return Err(INVALID_RESPONSE);
        }
        Ok(mark)
    }
    pub async fn edit_mark(
        &mut self,
        id: Uuid,
        mark: Uuid,
        revision: i64,
        note: Option<&str>,
        key: Uuid,
    ) -> Result<Option<Mark>> {
        let path = format!("items/{id}/bookmarks/{mark}");
        if !(0..9_007_199_254_740_991).contains(&revision) {
            return Err(INVALID_RESPONSE);
        }
        if let Some(note) = note {
            validate_note(note)?;
            let body = json!({"expected_revision":revision,"note":note});
            let result: Mark = read(
                self.authorized(Method::PATCH, &path, StatusCode::OK, |r| {
                    r.header("Idempotency-Key", key.to_string()).json(&body)
                })
                .await?,
            )
            .await?;
            if result.item_id != id
                || result.bookmark_id != mark
                || result.note != note
                || result.revision != revision + 1
            {
                return Err(INVALID_RESPONSE);
            }
            Ok(Some(result))
        } else {
            self.authorized(
                Method::DELETE,
                &format!("{path}?expected_revision={revision}"),
                StatusCode::NO_CONTENT,
                |r| r.header("Idempotency-Key", key.to_string()),
            )
            .await?;
            Ok(None)
        }
    }

    pub async fn listening(&mut self, days: u32, zone: &str) -> Result<Listening> {
        if ![1, 7, 30].contains(&days) || zone.len() > 96 {
            return Err(INVALID_RESPONSE);
        }
        self.get(
            "me/listening",
            &[("days", &days.to_string()), ("time_zone", zone)],
        )
        .await
    }
    pub async fn set_completion(
        &mut self,
        id: Uuid,
        revision: i64,
        completed: bool,
        key: Uuid,
    ) -> Result<Completion> {
        if key.is_nil() || id.is_nil() || !(0..9_007_199_254_740_991).contains(&revision) {
            return Err(INVALID_RESPONSE);
        }
        let path = format!("items/{id}/completion");
        let body = json!({"expected_revision":revision,"completed":completed});
        let result: Completion = read(
            self.authorized(Method::PUT, &path, StatusCode::OK, |r| {
                r.header("Idempotency-Key", key.to_string()).json(&body)
            })
            .await?,
        )
        .await?;
        if result.item_id != id || result.revision != revision + 1 || result.completed != completed
        {
            return Err(INVALID_RESPONSE);
        }
        Ok(result)
    }
    pub async fn completion(
        &mut self,
        id: Uuid,
        change: Option<(i64, bool)>,
    ) -> Result<Completion> {
        let path = format!("items/{id}/completion");
        if let Some((revision, completed)) = change {
            return self
                .set_completion(id, revision, completed, Uuid::new_v4())
                .await;
        }
        let result: Completion = self.get(&path, &[]).await?;
        if result.item_id != id || !(0..=9_007_199_254_740_991).contains(&result.revision) {
            return Err(INVALID_RESPONSE);
        }
        Ok(result)
    }
}
pub fn validate_note(note: &str) -> Result<()> {
    if note.trim().is_empty() {
        return Err("请填写书签备注");
    }
    if note.chars().count() > 2048 || note.contains('\0') {
        return Err("书签备注最多 2048 个字符");
    }
    Ok(())
}
