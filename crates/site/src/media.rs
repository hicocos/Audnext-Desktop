//! Authenticated, same-origin album, image and playback requests. No URLs or
//! credentials are passed to the operating system's media stack.
use super::*;
use cookie::time::format_description::well_known::Rfc3339;
use reqwest::{
    Method,
    header::{CACHE_CONTROL, CONTENT_RANGE, ETAG, IF_NONE_MATCH, RANGE},
};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Cover {
    pub media_version_id: Uuid,
    pub resource_id: Uuid,
    url: String,
}

/// A cached image is usable only after the site authorizes the exact resource.
pub enum Artwork {
    Fresh { data: Vec<u8>, etag: Option<String> },
    Current,
}
fn validator(value: &str) -> bool {
    value.len() <= 160
        && value
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .is_some_and(|s| !s.is_empty() && s.bytes().all(|v| v.is_ascii_graphic() && v != b'"'))
}

impl Cover {
    pub(crate) fn parse(url: &str) -> Option<Self> {
        let (version, id) = url.strip_prefix("/api/v1/media/")?.split_once("/covers/")?;
        let cover = Self {
            media_version_id: version.parse().ok()?,
            resource_id: id.parse().ok()?,
            url: url.into(),
        };
        cover.path().ok()?;
        Some(cover)
    }

    fn path(&self) -> Result<String> {
        path(self.media_version_id, "covers", self.resource_id, &self.url)
    }
}

fn path(version: Uuid, kind: &str, id: Uuid, url: &str) -> Result<String> {
    let expected = format!("media/{version}/{kind}/{id}");
    if version.is_nil() || id.is_nil() || url.strip_prefix("/api/v1/") != Some(&expected) {
        return Err("站点媒体路径无效");
    }
    Ok(expected)
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Person {
    pub id: Option<Uuid>,
    pub volume: Option<u32>,
    pub name: String,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Album {
    pub favorite: Option<bool>,
    pub library_id: Option<Uuid>,
    pub item_id: Uuid,
    pub title: String,
    pub authors: Vec<Person>,
    pub narrators: Vec<Person>,
    pub series: Vec<Person>,
    pub description: Option<String>,
    pub cover: Option<Cover>,
    pub availability: String,
    pub permissions: Permissions,
    pub duration_ms: Option<i64>,
    pub media_version_id: Option<Uuid>,
    pub timeline: Option<Layout>,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Layout {
    pub media_version_id: Uuid,
    pub duration_ms: i64,
    pub tracks: Vec<Track>,
    pub chapters: Vec<Chapter>,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Track {
    pub track_id: Uuid,
    pub offset_ms: i64,
    pub duration_ms: i64,
    pub label: Option<String>,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Chapter {
    pub title: String,
    pub start_ms: i64,
    pub end_ms: i64,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq, Copy)]
pub struct Point {
    pub media_version_id: Uuid,
    pub track_id: Uuid,
    pub book_ms: i64,
    pub track_ms: i64,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Lease {
    pub branch_id: Uuid,
    pub initial_base_revision: i64,
    pub start_position: Point,
    pub sync_deadline_at: String,
    pub branch_mode: String,
    pub session_id: Uuid,
    pub item_id: Uuid,
    pub device_id: Uuid,
    pub media_version_id: Uuid,
    pub state: String,
    pub active_until: String,
    #[serde(default)]
    pub track_selection: bool,
}

impl Lease {
    pub fn renewal_delay(&self) -> Result<Duration> {
        let until =
            OffsetDateTime::parse(&self.active_until, &Rfc3339).map_err(|_| INVALID_RESPONSE)?;
        let left = (until - OffsetDateTime::now_utc()).whole_seconds();
        if left <= 0 || self.state != "active" {
            return Err("播放会话已失效");
        }
        Ok(Duration::from_secs(
            (left - (left / 3).clamp(1, 45)).clamp(1, 3600) as u64,
        ))
    }
}

pub const TARGET_CHANGED: &str = "播放位置已变化，请重新选择章节";

/// Offline sync reservations always use Auto. The user's online preference is
/// scoped to one playback session, including all subsequent target selections.
#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackMode {
    #[default]
    Auto,
    DirectOnly,
    Hls,
}

#[derive(Deserialize)]
pub struct Playback {
    pub session: Lease,
    pub target_id: Uuid,
    pub timeline: Layout,
    pub position: Point,
    pub state: String,
    pub retry_after_seconds: Option<u64>,
    #[serde(default)]
    pub resources: Vec<Media>,
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
pub struct Media {
    pub kind: String,
    pub track_id: Option<Uuid>,
    pub resource_id: Uuid,
    pub content_type: Option<String>,
    pub length_bytes: Option<u64>,
    pub time_origin_ms: i64,
    pub window_end_ms: Option<i64>,
    etag: Option<String>,
    url: String,
}

impl Media {
    pub fn has_strong_etag(&self) -> bool {
        self.etag.as_deref().is_some_and(validator)
    }

    pub fn checked_path(&self, version: Uuid) -> Result<String> {
        match self.kind.as_str() {
            "tracks" if self.track_id == Some(self.resource_id) => (),
            "artifacts" if self.track_id.is_some() => (),
            "manifests" if self.window_end_ms.is_some() => (),
            _ => return Err(INVALID_RESPONSE),
        }
        path(version, &self.kind, self.resource_id, &self.url)
    }
}

impl Session {
    pub async fn album(&mut self, id: Uuid) -> Result<Album> {
        self.get::<Album>(&format!("items/{id}"), &[])
            .await?
            .checked(id)
    }
}

impl MediaReader<'_> {
    pub async fn album(&self, id: Uuid) -> Result<Album> {
        self.get::<Album>(&format!("items/{id}"), &[])
            .await?
            .checked(id)
    }
}

impl Album {
    fn checked(self, id: Uuid) -> Result<Self> {
        if self.item_id != id
            || self.title.trim().is_empty()
            || self.timeline.as_ref().is_some_and(|t| {
                Some(t.media_version_id) != self.media_version_id
                    || Some(t.duration_ms) != self.duration_ms
            })
        {
            return Err(INVALID_RESPONSE);
        }
        Ok(self)
    }
}

/// Short-lived access to read-only resources. Abandon obsolete requests
/// without ever dropping a single-use credential exchange in progress.
pub struct MediaReader<'a> {
    pub(super) account: &'a tokio::sync::Mutex<Session>,
    check: Option<&'a (dyn Fn() -> Result<()> + Sync)>,
    idle: Option<Duration>,
}

#[derive(Clone, Copy)]
pub(super) struct ReadIdle(pub Duration);

impl<'a> MediaReader<'a> {
    pub fn new(account: &'a tokio::sync::Mutex<Session>) -> Self {
        Self {
            account,
            check: None,
            idle: None,
        }
    }

    pub fn interruptible(
        account: &'a tokio::sync::Mutex<Session>,
        check: &'a (dyn Fn() -> Result<()> + Sync),
    ) -> Self {
        Self {
            check: Some(check),
            ..Self::new(account)
        }
    }

    /// Give the first audio GET a chance to recover before its buffered
    /// samples run out. This limit never wraps an account lock or refresh.
    pub fn with_idle_timeout(mut self, idle: Duration) -> Self {
        self.idle = Some(idle);
        self
    }

    pub(super) async fn response(
        &self,
        request: impl Future<Output = Result<Response>>,
    ) -> Result<Response> {
        let Some(idle) = self.idle else {
            return self.wait(request).await;
        };
        let mut response = self
            .wait(async {
                tokio::time::timeout(idle, request)
                    .await
                    .map_err(|_| INCOMPLETE_RESPONSE)?
            })
            .await?;
        if response.status().is_success() {
            response.extensions_mut().insert(ReadIdle(idle));
        }
        Ok(response)
    }

    pub(super) async fn wait<T>(&self, operation: impl Future<Output = Result<T>>) -> Result<T> {
        let Some(check) = self.check else {
            return operation.await;
        };
        // Re-poll the same future. A tick never starts a second request.
        let mut operation = std::pin::pin!(operation);
        loop {
            check()?;
            if let Ok(result) =
                tokio::time::timeout(Duration::from_millis(40), operation.as_mut()).await
            {
                return result;
            }
        }
    }
}

impl MediaReader<'_> {
    pub async fn portrait(&self, id: Uuid) -> Result<Vec<u8>> {
        if id.is_nil() {
            return Err(INVALID_RESPONSE);
        }
        let resource = format!("discovery/avatars/{id}");
        let response = self
            .media_get(&resource, StatusCode::OK, false, |request| {
                request.timeout(Duration::from_secs(5))
            })
            .await?;
        self.wait(bytes(response, 2 * 1024 * 1024)).await
    }

    pub async fn artwork(&self, cover: &Cover, size: u32, cached: Option<&str>) -> Result<Artwork> {
        if !matches!(size, 120 | 240 | 360 | 480) {
            return Err(INVALID_RESPONSE);
        }
        let resource = format!("{}/{size}", cover.path()?);
        let tag = cached.filter(|v| validator(v));
        let response = self
            .media_get(&resource, StatusCode::OK, tag.is_some(), |r| {
                let r = r.timeout(Duration::from_secs(5));
                if let Some(tag) = tag {
                    r.header(IF_NONE_MATCH, tag)
                } else {
                    r
                }
            })
            .await?;
        let headers = response.headers();
        let persist = !headers.get_all(CACHE_CONTROL).iter().any(|v| {
            v.to_str().map_or(true, |s| {
                s.split(',')
                    .any(|p| p.trim().eq_ignore_ascii_case("no-store"))
            })
        });
        let etag = headers
            .get(ETAG)
            .and_then(|s| s.to_str().ok())
            .filter(|v| validator(v));
        if response.status() == StatusCode::NOT_MODIFIED {
            if !persist || tag.is_none() || tag != etag {
                return Err(INVALID_RESPONSE);
            }
            return Ok(Artwork::Current);
        }
        let etag = etag.filter(|_| persist).map(str::to_owned);
        Ok(Artwork::Fresh {
            data: self.wait(bytes(response, 2 * 1024 * 1024)).await?,
            etag,
        })
    }

    pub async fn cover(&self, cover: &Cover, large: bool) -> Result<Vec<u8>> {
        match self
            .artwork(cover, if large { 480 } else { 120 }, None)
            .await?
        {
            Artwork::Fresh { data, .. } => Ok(data),
            Artwork::Current => Err(INVALID_RESPONSE),
        }
    }
}

// A short read is safe to repeat from the original byte offset. Never
// append its partial data, relax an ETag check, or infer an offline license.
const SHORT_RANGE: &str = "音频数据不完整";
pub fn retryable(error: &str) -> bool {
    matches!(
        error,
        TRANSPORT | TEMPORARY | INCOMPLETE_RESPONSE | SHORT_RANGE
    )
}

// Run each player's commands in order on its decoder, sharing the account
// only for authorization. An outstanding close must not block browsing.
impl MediaReader<'_> {
    async fn command(
        &self,
        path: &str,
        key: Option<Uuid>,
        body: Option<&Value>,
        expected: StatusCode,
    ) -> Result<Response> {
        self.shared_request(
            Method::POST,
            &format!("playback/sessions{path}"),
            expected,
            false,
            |mut r| {
                if let Some(key) = key {
                    r = r.header("Idempotency-Key", key.to_string());
                }
                if let Some(body) = body {
                    r = r.json(body);
                }
                r
            },
        )
        .await
    }

    // Only operations made idempotent by the playback API enter this loop.
    // Use the original UUID and JSON even if the connection failed *after*
    // the server allocated a session, switched tracks or renewed a lease.
    async fn playback_command<T: DeserializeOwned>(
        &self,
        path: &str,
        key: Uuid,
        body: Option<&Value>,
        status: StatusCode,
    ) -> Result<T> {
        let started = std::time::Instant::now();
        let mut delays = [200, 650].into_iter();
        loop {
            let result = match self.command(path, Some(key), body, status).await {
                Ok(response) => read(response).await,
                Err(error) => Err(error),
            };
            let Err(error) = result else { return result };
            if !self.account.lock().await.is_active()
                || !retryable(error)
                || started.elapsed() >= Duration::from_secs(18)
            {
                return Err(error);
            }
            let Some(delay) = delays.next() else {
                return Err(error);
            };
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
    }

    pub async fn create_playback(
        &self,
        item: Uuid,
        version: Uuid,
        start: Option<Point>,
    ) -> Result<Playback> {
        self.create_playback_as(item, version, start, PlaybackMode::Auto)
            .await
    }

    pub async fn create_playback_as(
        &self,
        item: Uuid,
        version: Uuid,
        start: Option<Point>,
        mode: PlaybackMode,
    ) -> Result<Playback> {
        let device = {
            let session = self.account.lock().await;
            if !session.web_playback() {
                return Err("站点未开放同源播放");
            }
            session.device_id()
        };
        let mut body = json!({
            "device_id":device, "item_id":item, "media_version_id":version,
            "preference":"auto",
            "capabilities":{"formats":[
                {"container":"mp3","codec":"mp3"}, {"container":"mp4","codec":"aac"},
                {"container":"flac","codec":"flac"}, {"container":"ogg","codec":"vorbis"},
                {"container":"wav","codec":"pcm_s16le"}, {"container":"wav","codec":"pcm_u8"}
            ], "hls":true}
        });
        match mode {
            PlaybackMode::Auto => (),
            PlaybackMode::DirectOnly => body["preference"] = json!("direct_only"),
            // The API negotiates HLS by advertising no native formats. "hls"
            // itself is not a valid preference on older or current servers.
            PlaybackMode::Hls => body["capabilities"]["formats"] = json!([]),
        }
        if let Some(start) = start {
            body["start_position"] = json!(start);
        }
        let key = Uuid::new_v4();
        let result: Result<Playback> = self
            .playback_command("", key, Some(&body), StatusCode::CREATED)
            .await;
        // A definitive refusal never allocated anything. Only an ambiguous
        // transport failure or unusable receipt requires cancel-creation.
        if let Err(e) = result
            && !matches!(
                e,
                NETWORK | TRANSPORT | INCOMPLETE_RESPONSE | INVALID_RESPONSE
            )
        {
            return Err(e);
        }
        let result = result.and_then(|p| {
            if p.session.session_id.is_nil()
                || p.session.device_id != device
                || p.session.item_id != item
                || p.session.media_version_id != version
            {
                Err(INVALID_RESPONSE)
            } else {
                Ok(p)
            }
        });
        if result.is_err() {
            let _ = self
                .command(
                    "/cancel-creation",
                    Some(key),
                    Some(&body),
                    StatusCode::NO_CONTENT,
                )
                .await;
        }
        result
    }

    pub async fn select(
        &self,
        id: Uuid,
        position: Point,
        transcode: bool,
        previous: Option<Uuid>,
    ) -> Result<Playback> {
        let mut body = json!({"position":position});
        if let Some(target) = previous {
            body["if_target_id"] = json!(target);
        }
        if transcode {
            body["force_transcode"] = true.into();
        }
        self.playback_command(
            &format!("/{id}/playback"),
            Uuid::new_v4(),
            Some(&body),
            StatusCode::OK,
        )
        .await
    }

    pub async fn renew(&self, id: Uuid) -> Result<Lease> {
        self.playback_command(
            &format!("/{id}/renew"),
            Uuid::new_v4(),
            None,
            StatusCode::OK,
        )
        .await
    }

    pub async fn close_playback(&self, id: Uuid) -> Result<()> {
        let lease: Lease = read(
            self.command(&format!("/{id}/close"), None, None, StatusCode::OK)
                .await?,
        )
        .await?;
        if lease.session_id != id
            || lease.device_id != self.account.lock().await.device_id()
            || lease.state != "closed"
        {
            return Err(INVALID_RESPONSE);
        }
        Ok(())
    }
}

impl MediaReader<'_> {
    pub async fn ready(&self, id: Uuid, target: Uuid) -> Result<Playback> {
        self.wait(read(
            self.media_get(
                &format!("playback/sessions/{id}/playback"),
                StatusCode::OK,
                false,
                |r| r.query(&[("target_id", target.to_string())]),
            )
            .await?,
        ))
        .await
    }
    pub async fn range(
        &self,
        version: Uuid,
        source: &Media,
        start: u64,
        end: u64,
    ) -> Result<Vec<u8>> {
        let len = source.length_bytes.ok_or(INVALID_RESPONSE)?;
        if source.kind == "manifests" || end >= len || start > end || end - start >= 512 * 1024 {
            return Err(INVALID_RESPONSE);
        }
        let path = source.checked_path(version)?;
        let range = format!("bytes={start}-{end}");
        let response = self
            .media_get(&path, StatusCode::PARTIAL_CONTENT, false, |r| {
                r.header(RANGE, &range)
            })
            .await?;
        let expected = format!("bytes {start}-{end}/{len}");
        let headers = response.headers();
        if headers.get(CONTENT_RANGE).and_then(|h| h.to_str().ok()) != Some(expected.as_str())
            || source.etag.as_ref().is_some_and(|tag| {
                headers.get(ETAG).and_then(|h| h.to_str().ok()) != Some(tag.as_str())
            })
        {
            return Err("站点返回的音频范围或版本不匹配");
        }
        let size = (end - start + 1) as usize;
        let chunk = self.wait(bytes(response, size)).await?;
        if chunk.len() != size {
            return Err(SHORT_RANGE);
        }
        Ok(chunk)
    }

    pub async fn manifest(&self, version: Uuid, source: &Media) -> Result<String> {
        if source.kind != "manifests" {
            return Err(INVALID_RESPONSE);
        }
        let url = source.checked_path(version)?;
        let response = self.media_get(&url, StatusCode::OK, false, |r| r).await?;
        String::from_utf8(self.wait(bytes(response, 1024 * 1024)).await?)
            .map_err(|_| INVALID_RESPONSE)
    }

    pub async fn segment(&self, version: Uuid, id: Uuid) -> Result<Vec<u8>> {
        let response = self
            .media_get(
                &format!("media/{version}/segments/{id}"),
                StatusCode::OK,
                false,
                |r| r,
            )
            .await?;
        self.wait(bytes(response, 8 * 1024 * 1024)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_responses_only_retry_replayable_operations() {
        for error in [INCOMPLETE_RESPONSE, SHORT_RANGE] {
            assert!(retryable(error));
            assert!(!download::unavailable(error));
        }
        for error in [
            NETWORK,
            NEED_LOGIN,
            INVALID_RESPONSE,
            TARGET_CHANGED,
            download::DENIED,
        ] {
            assert!(!retryable(error));
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn playback_honors_backoff_and_definitive_refusals() {
        for (status, code, backoff, retry) in [
            (408, "TIMEOUT", false, true),
            (502, "TEMPORARY_UNAVAILABLE", false, true),
            (503, "TEMPORARY_UNAVAILABLE", true, false),
            (503, "SITE_MAINTENANCE", false, false),
            (504, "TEMPORARY_UNAVAILABLE", false, true),
            (429, "QUOTA_EXCEEDED", false, false),
            (403, "FORBIDDEN", false, false),
            (409, "MEDIA_VERSION_CHANGED", false, false),
        ] {
            let mut builder = hyper::Response::builder().status(status);
            if backoff {
                builder = builder.header("Retry-After", "60");
            }
            let response = builder.body(json!({"code": code}).to_string()).unwrap();
            let error = checked(response.into(), StatusCode::OK).await.unwrap_err();
            assert_eq!(retryable(error), retry, "{status} {code}");
        }
    }

    #[test]
    fn only_exact_same_origin_cover_paths_are_accepted() {
        let version = Uuid::from_u128(1);
        let id = Uuid::from_u128(2);
        let url = format!("/api/v1/media/{version}/covers/{id}");
        assert_eq!(Cover::parse(&url).unwrap().resource_id, id);
        for invalid in [
            format!("https://other.example{url}"),
            format!("{url}/../extra"),
            format!("{url}#fragment"),
            url.replace("covers", "tracks"),
            format!("{url}?token=wrong"),
        ] {
            assert!(Cover::parse(&invalid).is_none());
        }
        assert!(path(id, "covers", version, &url).is_err());
    }
}
