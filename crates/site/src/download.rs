//! Device-scoped offline grants and strictly validated, resumable transfers.
use super::{
    INVALID_RESPONSE, NEED_LOGIN, Result, Session, StatusCode, TEMPORARY, TRANSPORT, bytes,
    media::{Album, Layout, Point},
    sync,
};
use cookie::time::{OffsetDateTime, format_description::well_known::Rfc3339};
use reqwest::{
    Method,
    header::{CONTENT_RANGE, ETAG, IF_RANGE, RANGE},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, time::Duration};
use uuid::Uuid;

pub const DENIED: &str = "该站点或账号未授权下载此专辑";
pub const EXPIRED: &str = "离线许可已过期，请联网更新";
pub const CHANGED: &str = "音频版本或文件已变化，请移除旧副本后重新下载";
pub const INVALID: &str = "下载清单不完整或资源信息无效";
pub const BLOCK: u64 = 512 * 1024;

pub fn denied(reason: &str) -> bool {
    matches!(
        reason,
        DENIED
            | NEED_LOGIN
            | sync::MISSING
            | "站点拒绝访问"
            | "站点未开放此登录方式的播放权限"
            | "账号服务期已满"
            | "下载文件已失效"
    )
}
pub fn unavailable(reason: &str) -> bool {
    matches!(reason, TRANSPORT | TEMPORARY)
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Manifest {
    pub item_id: Uuid,
    pub media_version_id: Uuid,
    pub timeline: Layout,
    pub offline_valid_until: String,
    pub files: Vec<Entry>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Entry {
    pub resource_id: Uuid,
    pub track_ids: Vec<Uuid>,
    pub url: String,
    pub content_type: String,
    pub length_bytes: u64,
    pub etag: String,
    pub sha256: String,
}

#[derive(Deserialize)]
pub struct Bookmark {
    item_id: Uuid,
    pub revision: i64,
    pub position: Option<Point>,
}

fn hex(tag: &str) -> bool {
    tag.len() == 64
        && tag
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

impl Entry {
    fn path(&self, version: Uuid) -> Result<String> {
        let path = format!("media/{version}/downloads/{}", self.resource_id);
        if self.url.strip_prefix("/api/v1/") != Some(path.as_str())
            || self.resource_id.is_nil()
            || !hex(&self.sha256)
            || !(1..=9_007_199_254_740_991).contains(&self.length_bytes)
            || !self
                .etag
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .is_some_and(hex)
        {
            return Err(INVALID);
        }
        Ok(path)
    }
}

impl Manifest {
    pub fn validate(&self, item: Uuid, expected: &Layout) -> Result<u64> {
        if self.item_id != item
            || item.is_nil()
            || self.media_version_id != expected.media_version_id
            || self.media_version_id.is_nil()
            || self.timeline != *expected
            || self.files.is_empty()
            || self.files.len() != expected.tracks.len()
        {
            return Err(INVALID);
        }
        let mut unique = HashSet::new();
        let mut total = 0u64;
        for (entry, track) in self.files.iter().zip(&expected.tracks) {
            entry.path(self.media_version_id)?;
            if !unique.insert(entry.resource_id)
                || entry.track_ids != [track.track_id]
                || track.track_id.is_nil()
            {
                return Err(INVALID);
            }
            total = total
                .checked_add(entry.length_bytes)
                .filter(|n| *n <= i64::MAX as u64)
                .ok_or(INVALID)?;
        }
        Ok(total)
    }
    pub fn expires(&self, checked: i64) -> Result<i64> {
        let until = OffsetDateTime::parse(&self.offline_valid_until, &Rfc3339)
            .map_err(|_| INVALID)?
            .unix_timestamp();
        if until <= checked {
            return Err(EXPIRED);
        }
        Ok(until.min(checked.saturating_add(30 * 86400)))
    }
    pub fn compatible(&self, other: &Self) -> bool {
        self.item_id == other.item_id
            && self.media_version_id == other.media_version_id
            && self.timeline == other.timeline
            && self.files.len() == other.files.len()
            && self.files.iter().zip(&other.files).all(|(a, b)| {
                a.resource_id == b.resource_id
                    && a.track_ids == b.track_ids
                    && a.length_bytes == b.length_bytes
                    && a.sha256 == b.sha256
                    && a.url == b.url
                    && a.content_type == b.content_type
            })
    }
}

impl Session {
    pub fn download_allowed(&self, book: &Album) -> bool {
        self.download_channel()
            && book.permissions.play
            && book.permissions.download
            && book.availability == "available"
            && book.media_version_id.is_some()
            && book.timeline.is_some()
    }
}
impl super::media::MediaReader<'_> {
    pub async fn download_allowed(&self, book: &Album) -> Result<bool> {
        self.wait(async { Ok(self.account.lock().await.download_allowed(book)) })
            .await
    }

    /// An online check for an already authorized local copy. This does not
    /// create or alter a playback branch.
    pub async fn download_bookmark(&self, item: Uuid) -> Result<Bookmark> {
        let path = format!("items/{item}/progress");
        let response = self
            .media_get(&path, StatusCode::OK, false, |r| {
                r.timeout(Duration::from_secs(2))
            })
            .await?;
        let result: Bookmark = self.wait(super::read(response)).await?;
        if result.item_id != item || !(0..=9_007_199_254_740_991).contains(&result.revision) {
            return Err(INVALID_RESPONSE);
        }
        Ok(result)
    }
    pub async fn download_manifest(&self, item: Uuid, version: Uuid) -> Result<Manifest> {
        if !self
            .wait(async { Ok(self.account.lock().await.download_channel()) })
            .await?
        {
            return Err(DENIED);
        }
        let path = format!("items/{item}/media-versions/{version}/download");
        let response = self
            .media_get(&path, StatusCode::OK, false, |r| {
                r.timeout(Duration::from_secs(8))
            })
            .await?;
        self.wait(super::read(response)).await
    }
}
impl Session {
    pub async fn release_download(&mut self, version: Uuid) -> Result<()> {
        self.authorized(
            Method::DELETE,
            &format!("me/downloads/{version}"),
            StatusCode::NO_CONTENT,
            |r| r.timeout(Duration::from_secs(4)),
        )
        .await?;
        Ok(())
    }
}

impl super::media::MediaReader<'_> {
    pub async fn download_chunk(
        &self,
        version: Uuid,
        file: &Entry,
        offset: u64,
        block: u64,
    ) -> Result<Vec<u8>> {
        let path = file.path(version)?;
        if offset >= file.length_bytes || !(1..=BLOCK).contains(&block) {
            return Err(INVALID);
        }
        let end = offset + block.min(file.length_bytes - offset) - 1;
        let range = format!("bytes={offset}-{end}");
        let response = self
            .media_get(&path, StatusCode::PARTIAL_CONTENT, false, |r| {
                r.header(RANGE, &range)
                    .header(IF_RANGE, &file.etag)
                    .header("Accept-Encoding", "identity")
                    // The per-read timer in MediaReader guards stalls. Give a
                    // healthy transfer room to finish if bandwidth drops.
                    .timeout(Duration::from_secs(90))
            })
            .await?;
        let len = end - offset + 1;
        if response.headers().get(ETAG).and_then(|v| v.to_str().ok()) != Some(&file.etag) {
            return Err(CHANGED);
        }
        if response.status() == StatusCode::PARTIAL_CONTENT {
            let expected = format!("bytes {offset}-{end}/{}", file.length_bytes);
            if response
                .headers()
                .get(CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                != Some(expected.as_str())
            {
                return Err(CHANGED);
            }
        } else if offset != 0 || len != file.length_bytes {
            // An If-Range miss is a full representation, never an append.
            return Err(CHANGED);
        }
        let data = self.wait(bytes(response, len as usize)).await?;
        if data.len() as u64 != len {
            return Err(INVALID_RESPONSE);
        }
        // A concurrent request may have revoked the account during this GET.
        let account = self.wait(async { Ok(self.account.lock().await) }).await?;
        if !account.is_active() || !account.download_channel() {
            return Err(DENIED);
        }
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::Track;

    fn sample() -> Manifest {
        let version = Uuid::new_v4();
        let track = Uuid::new_v4();
        let resource = Uuid::new_v4();
        Manifest {
            item_id: Uuid::new_v4(),
            media_version_id: version,
            timeline: Layout {
                media_version_id: version,
                duration_ms: 8000,
                tracks: vec![Track {
                    track_id: track,
                    offset_ms: 0,
                    duration_ms: 8000,
                    label: None,
                }],
                chapters: vec![],
            },
            offline_valid_until: "2090-01-01T00:00:00Z".into(),
            files: vec![Entry {
                resource_id: resource,
                track_ids: vec![track],
                url: format!("/api/v1/media/{version}/downloads/{resource}"),
                content_type: "audio/mp4".into(),
                length_bytes: 123456,
                etag: format!("\"{}\"", "7".repeat(64)),
                sha256: "a".repeat(64),
            }],
        }
    }

    #[test]
    fn grants_are_bounded_and_do_not_renew_offline() {
        let mut m = sample();
        assert_eq!(m.expires(100), Ok(100 + 30 * 86400));
        m.offline_valid_until = "1970-01-01T00:02:00+00:00".into();
        assert_eq!(m.expires(100), Ok(120));
        assert_eq!(m.expires(120), Err(EXPIRED));
        m.offline_valid_until.clear();
        assert_eq!(m.expires(0), Err(INVALID));
    }

    #[test]
    fn reject_foreign_paths_and_weak_validators() {
        let m = sample();
        let file = &m.files[0];
        for path in [
            format!("https://example.org{}", file.url),
            format!("{}?token=0", file.url),
            format!("{}/..", file.url),
            file.url.replace("/downloads/", "/tracks/"),
        ] {
            let mut entry = file.clone();
            entry.url = path;
            assert_eq!(entry.path(m.media_version_id), Err(INVALID));
        }
        for tag in [format!("W/{}", file.etag), "x".repeat(64), String::new()] {
            let mut entry = file.clone();
            entry.etag = tag;
            assert_eq!(entry.path(m.media_version_id), Err(INVALID));
        }
    }

    #[test]
    fn files_are_pinned_to_the_selected_timeline_and_hash() {
        let m = sample();
        let check = |v: &Manifest| v.validate(m.item_id, &m.timeline);
        assert_eq!(check(&m), Ok(123456));
        let mut edited = m.clone();
        edited.timeline.duration_ms += 1;
        assert_eq!(check(&edited), Err(INVALID));
        edited = m.clone();
        edited.files[0].track_ids = vec![Uuid::new_v4()];
        assert_eq!(check(&edited), Err(INVALID));
        edited = m.clone();
        edited.files[0].length_bytes = 0;
        assert_eq!(check(&edited), Err(INVALID));
        edited = m.clone();
        edited.files[0].sha256 = "b".repeat(64);
        assert!(!edited.compatible(&m));
        edited.files[0].sha256 = "x".repeat(64);
        assert_eq!(check(&edited), Err(INVALID));
    }
}
