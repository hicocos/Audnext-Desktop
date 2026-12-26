use super::{Connection, Media, Uuid};
use audnext_site::Result;
use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use symphonia::core::io::MediaSource;

const BAD: &str = "音频清单格式无效";
const CHUNK: u64 = 256 * 1024;

// Seekable originals and remuxed artifacts. Never download an entire book
// just to probe its format or seek to the tail of an MP4 file.
pub(super) struct Ranges {
    c: Connection,
    version: Uuid,
    media: Media,
    pos: u64,
    size: u64,
    start: u64,
    data: Vec<u8>,
}
impl Ranges {
    pub fn new(c: Connection, version: Uuid, m: &Media) -> Result<Self> {
        let size = m
            .length_bytes
            .filter(|n| *n > 0 && *n <= 9_007_199_254_740_991)
            .ok_or(BAD)?;
        Ok(Self {
            c,
            version,
            media: m.clone(),
            pos: 0,
            size,
            start: 0,
            data: Vec::new(),
        })
    }
}
impl MediaSource for Ranges {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.size)
    }
}
impl Seek for Ranges {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let next = match from {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(delta) => self.pos.checked_add_signed(delta),
            SeekFrom::End(delta) => self.size.checked_add_signed(delta),
        };
        self.pos = next
            .filter(|v| *v <= self.size)
            .ok_or_else(|| io::Error::other(BAD))?;
        Ok(self.pos)
    }
}
impl Read for Ranges {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.size || buf.is_empty() {
            return Ok(0);
        }
        self.c.state.check().map_err(io::Error::other)?;
        if self.pos < self.start || self.pos >= self.start + self.data.len() as u64 {
            let end = (self.pos + CHUNK).min(self.size) - 1;
            let chunk = self
                .c
                .media_get(async |s| s.range(self.version, &self.media, self.pos, end).await)
                .map_err(|e| self.c.state.media_error(e))?;
            self.start = self.pos;
            self.data = chunk;
        }
        let n = (&self.data[(self.pos - self.start) as usize..]).read(buf)?;
        self.pos += n as u64;
        Ok(n)
    }
}

struct Playlist {
    init: Uuid,
    parts: Vec<(Uuid, u64)>,
    final_list: bool,
}

fn playlist(version: Uuid, raw: &str) -> Result<Playlist> {
    let base = format!("/api/v1/media/{version}/segments/");
    let segment = |url: &str| -> Result<Uuid> {
        let token = url.strip_prefix(&base).ok_or(BAD)?;
        let id = Uuid::parse_str(token).map_err(|_| BAD)?;
        if id.is_nil() || token != id.to_string() {
            return Err(BAD);
        }
        Ok(id)
    };
    let mut lines = raw.trim().lines();
    if lines.next() != Some("#EXTM3U") {
        return Err(BAD);
    }
    let mut init = None;
    let mut parts = Vec::new();
    let mut final_list = false;
    while let Some(line) = lines.next() {
        if parts.len() > 4096 || final_list {
            return Err(BAD);
        }
        if let Some(url) = line
            .strip_prefix("#EXT-X-MAP:URI=\"")
            .and_then(|v| v.strip_suffix('"'))
        {
            if init.is_some() {
                return Err(BAD);
            }
            init = Some(segment(url)?);
        } else if let Some(t) = line.strip_prefix("#EXTINF:") {
            let secs = t
                .split(',')
                .next()
                .and_then(|s| s.parse::<f64>().ok())
                .ok_or(BAD)?;
            if !(secs > 0.0 && secs <= 11.0) {
                return Err(BAD);
            }
            parts.push((
                segment(lines.next().ok_or(BAD)?)?,
                (secs * 1_000_000.0).round() as u64,
            ));
        } else if line == "#EXT-X-ENDLIST" {
            final_list = true;
        } else if !line.starts_with('#') || line.contains("URI=") {
            return Err(BAD);
        }
    }
    if parts.is_empty() {
        return Err(BAD);
    }
    Ok(Playlist {
        init: init.ok_or(BAD)?,
        parts,
        final_list,
    })
}

// The station serves fMP4 HLS. Feed the init segment once and then a bounded
// sequence of authenticated fragments. Follow only append-only live playlists.
pub(super) struct Hls {
    c: Connection,
    version: Uuid,
    media: Media,
    list: Playlist,
    pub(super) complete: Arc<AtomicBool>,
    index: usize,
    data: io::Cursor<Vec<u8>>,
}
impl Hls {
    pub fn new(c: Connection, version: Uuid, m: &Media, at: i64) -> Result<(Self, i64)> {
        let list = playlist(
            version,
            &c.media_get(async |s| s.manifest(version, m).await)?,
        )?;
        let init = c.media_get(async |s| s.segment(version, list.init).await)?;
        let mut index = 0;
        let mut skip = 0;
        for &(_, duration) in &list.parts {
            if skip + duration > (at as u64) * 1000 {
                break;
            }
            skip += duration;
            index += 1;
        }
        Ok((
            Self {
                c,
                version,
                media: m.clone(),
                list,
                complete: Arc::default(),
                index,
                data: io::Cursor::new(init),
            },
            at - (skip / 1000) as i64,
        ))
    }

    fn advance(&mut self) -> Result<bool> {
        let wait = Instant::now();
        while self.index == self.list.parts.len() {
            if self.list.final_list {
                return Ok(false);
            }
            if wait.elapsed() > Duration::from_secs(30) {
                return Err("等待音频分段超时");
            }
            for _ in 0..20 {
                self.c.state.check()?;
                std::thread::sleep(Duration::from_millis(25));
            }
            let next = playlist(
                self.version,
                &self
                    .c
                    .media_get(async |s| s.manifest(self.version, &self.media).await)?,
            )?;
            if next.init != self.list.init || !next.parts.starts_with(&self.list.parts) {
                return Err(BAD);
            }
            self.list = next;
        }
        let id = self.list.parts[self.index].0;
        let bytes = self
            .c
            .media_get(async |s| s.segment(self.version, id).await)?;
        if bytes.is_empty() {
            return Err(BAD);
        }
        self.data = io::Cursor::new(bytes);
        self.index += 1;
        Ok(true)
    }
}
impl MediaSource for Hls {
    fn is_seekable(&self) -> bool {
        false
    }
    fn byte_len(&self) -> Option<u64> {
        None
    }
}
impl Seek for Hls {
    fn seek(&mut self, _: SeekFrom) -> io::Result<u64> {
        Err(io::ErrorKind::Unsupported.into())
    }
}
impl Read for Hls {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.c.state.check().map_err(io::Error::other)?;
        if self.data.position() == self.data.get_ref().len() as u64
            && !buf.is_empty()
            && !self.advance().map_err(|e| self.c.state.media_error(e))?
        {
            return Ok(0);
        }
        let n = self.data.read(buf)?;
        if self.list.final_list
            && self.index == self.list.parts.len()
            && self.data.position() == self.data.get_ref().len() as u64
        {
            self.complete.store(true, Ordering::Release);
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const V: &str = "10000000-0000-4000-8000-000000000001";
    const SEG: &str = "10000000-0000-4000-8000-000000000002";
    #[test]
    fn manifests_must_stay_on_the_current_media_version() {
        let version = V.parse().unwrap();
        let fragment = format!("/api/v1/media/{V}/segments/{SEG}");
        let raw = format!(
            "#EXTM3U\n#EXT-X-MAP:URI=\"{fragment}\"\n#EXTINF:3.25,\n{fragment}\n#EXT-X-ENDLIST"
        );
        let parsed = playlist(version, &raw).unwrap();
        assert!(parsed.final_list);
        assert_eq!(parsed.parts[0].1, 3_250_000);
        assert!(
            !playlist(version, raw.trim_end_matches("#EXT-X-ENDLIST"))
                .unwrap()
                .final_list
        );
        for invalid in [
            raw.replace(V, SEG),
            raw.replace("3.25", "NaN"),
            raw.replace("3.25", "12.0"),
            raw.replace(&fragment, "https://untrusted.invalid/segment"),
            raw.replace(&fragment, &format!("{fragment}?credential=other")),
            raw.replace("segments", "tracks"),
            raw.replace("#EXTINF:", "#EXT-X-KEY:URI=\"invalid\"\n#EXTINF:"),
        ] {
            assert!(playlist(version, &invalid).is_err());
        }
    }
}
