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
const MIN_START: u64 = 32 * 1024;
const MAX_START: u64 = 96 * 1024;

// A short verified first range lets playback start without downloading a
// full steady-state chunk. Bitrate is only a sizing hint, never a seek map.
fn first_range(size: u64, offset: i64, duration: i64, speed: u32, bps: u64) -> u64 {
    if duration <= 0 || offset < 0 {
        return CHUNK;
    }
    let bytes_at = |ms: u64| {
        ((u128::from(size) * u128::from(ms)) / duration as u128).min(u128::from(CHUNK)) as u64
    };
    let lead = bytes_at(u64::from(speed.clamp(50, 300)) * 15).clamp(MIN_START, MAX_START);
    let position = bytes_at(offset as u64);
    // Include a nearby destination. On a slow connection let the demuxer
    // seek directly to distant data after reading just the header.
    if position >= CHUNK || (bps > 0 && position > bps / 2 && position > lead) {
        return MIN_START;
    }
    (position + lead).next_multiple_of(4096).min(CHUNK)
}

// Keep about a quarter of the buffered audio in reserve for jitter. Count
// request latency in the throughput measurement. Larger ranges resume as the
// queue fills. A seek scanning for frames has no audio buffered yet.
fn next_range(bps: u64, buffered: i64, speed: u32) -> u64 {
    if bps == 0 {
        return CHUNK;
    }
    let budget_ms = if buffered > 0 {
        (buffered.min(30_000) as u64 * 75 / u64::from(speed.clamp(50, 300))).min(2400)
    } else {
        2400
    };
    (bps.saturating_mul(budget_ms) / 1000)
        .clamp(MIN_START, CHUNK)
        .next_multiple_of(4096)
}

type Frames = Arc<std::sync::Mutex<super::mp3::Index>>;
struct TrackIndex {
    version: Uuid,
    media: Media,
    frames: Frames,
}
// Only after a new authorized session has returned an identical resource,
// including the strong ETag and length. At most four sparse tables (~1 MiB).
#[derive(Clone, Default)]
pub(super) struct Indexes(Arc<std::sync::Mutex<std::collections::VecDeque<TrackIndex>>>);
impl Indexes {
    fn open(&self, version: Uuid, media: &Media) -> Frames {
        let mut entries = self.0.lock().unwrap();
        let entry = entries
            .iter()
            .position(|e| e.version == version && e.media == *media)
            .and_then(|i| entries.remove(i))
            .unwrap_or_else(|| TrackIndex {
                version,
                media: media.clone(),
                frames: Default::default(),
            });
        let frames = entry.frames.clone();
        entries.push_front(entry);
        entries.truncate(4);
        frames
    }
}

// Seekable originals and remuxed artifacts. Never download an entire book
// just to probe its format or seek to the tail of an MP4 file.
pub(super) struct Ranges {
    c: Connection,
    version: Uuid,
    media: Media,
    pos: u64,
    origin: u64,
    size: u64,
    first: u64,
    lead: u64,
    index: Option<Frames>,
    scan_until: u64,
    // MP4 and Ogg can jump to the tail and immediately return to the
    // header. Keep that range only for this authenticated decoder target.
    header: Vec<u8>,
    start: u64,
    data: Vec<u8>,
}
impl Ranges {
    pub fn new(
        c: Connection,
        version: Uuid,
        m: &Media,
        offset: i64,
        duration: i64,
    ) -> Result<Self> {
        let size = m
            .length_bytes
            .filter(|n| *n > 0 && *n <= 9_007_199_254_740_991)
            .ok_or(BAD)?;
        let (speed, bps) = {
            let flow = c.state.flow.lock().unwrap();
            (flow.percent, flow.range_bps)
        };
        let lead = first_range(size, 0, duration, speed, bps);
        let indexed = size > CHUNK
            && m.kind == "tracks"
            && m.has_strong_etag()
            && matches!(m.content_type.as_deref(), Some("audio/mpeg" | "audio/mp3"));
        let index = indexed.then(|| c.state.indexes.open(version, m));
        // A transfer-size hint only. The demuxer or verified frames always
        // determine the actual timestamp and byte position.
        let scan_until = if indexed && offset >= 10_000 && duration > offset {
            (u128::from(size) * offset as u128 / duration as u128) as u64
        } else {
            0
        };
        // Small MP4s often have a trailing sample table. Avoid a second
        // round trip for it when it already fits in a single normal range.
        let first = if size <= CHUNK && m.content_type.as_deref() == Some("audio/mp4") {
            size
        } else {
            first_range(size, offset, duration, speed, bps)
        };
        Ok(Self {
            c,
            version,
            media: m.clone(),
            pos: 0,
            origin: 0,
            size,
            first,
            lead,
            index,
            scan_until,
            header: Vec::new(),
            start: 0,
            data: Vec::new(),
        })
    }

    pub fn seek_start(&mut self, offset: i64) -> Result<super::decode::Start> {
        use super::decode::Start;
        let Some(index) = self.index.as_ref().filter(|_| offset >= 10_000) else {
            return Ok(Start::Track(offset));
        };
        let checkpoint = index.lock().unwrap().checkpoint(offset, self.size);
        if let Some(point) = checkpoint {
            self.pos = point.at;
            self.fetch()?;
            if point.matches(&self.data) {
                self.origin = point.at;
                return Ok(Start::Mp3 {
                    offset,
                    samples: point.samples,
                });
            }
            // Never resynchronize at an unverified header. Start over with
            // the normal resource path, including its original file header.
            *self.index.as_ref().unwrap().lock().unwrap() = Default::default();
            self.pos = 0;
            return Ok(Start::Track(offset));
        }
        self.fetch()?;
        // Embedded cover art can make the leading ID3 tag much larger than
        // the probe. Fetch the audio header directly at its declared end.
        let plan = if let Some(tag) = super::mp3::tag_len(&self.data)
            && tag > self.data.len().saturating_sub(26 * 1024)
            && tag as u64 + CHUNK < self.size
        {
            self.pos = tag as u64;
            self.fetch()?;
            super::mp3::Plan::after_tag(&self.data, self.pos, self.size, offset)
        } else {
            super::mp3::Plan::from_header(&self.data, self.size, offset)
        };
        let Some(plan) = plan else {
            self.pos = 0;
            return Ok(Start::Track(offset));
        };
        self.pos = plan.at;
        self.fetch()?;
        if let Some((origin, samples)) = plan.locate(&self.data) {
            self.pos = origin;
            self.origin = origin;
            self.header = Vec::new();
            Ok(Start::Mp3 { offset, samples })
        } else {
            // Keep the verified header and resume the original precise scan.
            self.pos = 0;
            Ok(Start::Track(offset))
        }
    }

    fn fetch(&mut self) -> Result<()> {
        let amount = if self.pos == 0 {
            self.first
        } else if self.pos != self.start + self.data.len() as u64 {
            self.lead
        } else {
            let f = self.c.state.flow.lock().unwrap();
            if self.scan_until.saturating_sub(self.pos) >= CHUNK * 2
                && f.buffer.until <= f.position
                && f.range_bps >= CHUNK
            {
                // A distant precise walk has no queued samples to starve.
                // Use the site's maximum single Range only on fast links.
                CHUNK * 2
            } else {
                next_range(f.range_bps, f.buffer.until - f.position, f.percent)
            }
        };
        let end = (self.pos + amount).min(self.size) - 1;
        let started = Instant::now();
        let chunk = self
            .c
            .media_get(async |s| s.range(self.version, &self.media, self.pos, end).await)?;
        if let Some(index) = &self.index {
            index.lock().unwrap().observe(self.pos, &chunk);
        }
        if chunk.len() >= MIN_START as usize {
            let millis = started.elapsed().as_millis().clamp(1, 60_000) as u64;
            self.c.state.flow.lock().unwrap().range_bps = chunk.len() as u64 * 1000 / millis;
        }
        if self.start == 0 {
            self.header = std::mem::take(&mut self.data);
        }
        self.start = self.pos;
        self.data = chunk;
        Ok(())
    }
}
impl MediaSource for Ranges {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.size - self.origin)
    }
}
impl Seek for Ranges {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let next = match from {
            SeekFrom::Start(at) => self.origin.checked_add(at),
            SeekFrom::Current(delta) => self.pos.checked_add_signed(delta),
            SeekFrom::End(delta) => self.size.checked_add_signed(delta),
        };
        self.pos = next
            .filter(|v| (self.origin..=self.size).contains(v))
            .ok_or_else(|| io::Error::other(BAD))?;
        Ok(self.pos - self.origin)
    }
}
impl Read for Ranges {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.size || buf.is_empty() {
            return Ok(0);
        }
        self.c.state.check().map_err(io::Error::other)?;
        let n = if self.pos < self.header.len() as u64 {
            (&self.header[self.pos as usize..]).read(buf)?
        } else {
            if self.pos < self.start || self.pos >= self.start + self.data.len() as u64 {
                self.fetch().map_err(|e| self.c.state.media_error(e))?;
            }
            (&self.data[(self.pos - self.start) as usize..]).read(buf)?
        };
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
    first: Option<Vec<u8>>,
    data: io::Cursor<Vec<u8>>,
}
impl Hls {
    pub fn new(c: Connection, version: Uuid, m: &Media, at: i64) -> Result<(Self, i64)> {
        let list = playlist(
            version,
            &c.media_get(async |s| s.manifest(version, m).await)?,
        )?;
        let mut index = 0;
        let mut skip = 0;
        for &(_, duration) in &list.parts {
            if skip + duration > (at as u64) * 1000 {
                break;
            }
            skip += duration;
            index += 1;
        }
        // Both URLs came from the same validated manifest. Fetch only the
        // init and the fragment containing the requested position. Each GET
        // has its own retry budget. Deliver init to the demuxer first.
        let (init, first) = c.rt.block_on(async {
            tokio::join!(
                c.read_media(async |s| s.segment(version, list.init).await),
                async {
                    let (id, _) = *list.parts.get(index)?;
                    Some(c.read_media(async |s| s.segment(version, id).await).await)
                }
            )
        });
        let init = init?;
        if init.is_empty() {
            return Err(BAD);
        }
        Ok((
            Self {
                c,
                version,
                media: m.clone(),
                list,
                first: first.transpose()?,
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
        let bytes = match self.first.take() {
            Some(bytes) => bytes,
            None => self
                .c
                .media_get(async |s| s.segment(self.version, id).await)?,
        };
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
    fn checkpoint_cache_is_bounded_and_requires_the_exact_authorized_resource() {
        let version = V.parse().unwrap();
        let media = |tag: &str, len: u64| {
            serde_json::from_value::<Media>(serde_json::json!({
                "kind":"tracks","track_id":SEG,"resource_id":SEG,"time_origin_ms":0,
                "content_type":"audio/mpeg","length_bytes":len,"etag":format!("\"{tag}\""),
                "url":format!("/api/v1/media/{V}/tracks/{SEG}")
            }))
            .unwrap()
        };
        let cache = Indexes::default();
        let entry = media("one", 4_000_000);
        let first = cache.open(version, &entry);
        assert!(Arc::ptr_eq(&first, &cache.open(version, &entry)));
        assert!(!Arc::ptr_eq(
            &first,
            &Indexes::default().open(version, &entry)
        ));
        assert!(!Arc::ptr_eq(&first, &cache.open(Uuid::new_v4(), &entry)));
        assert!(!Arc::ptr_eq(
            &first,
            &cache.open(version, &media("two", 4_000_000))
        ));
        assert!(!Arc::ptr_eq(
            &first,
            &cache.open(version, &media("one", 4_000_001))
        ));
        cache.open(version, &media("three", 4_000_000));
        assert!(!Arc::ptr_eq(&first, &cache.open(version, &entry)));
    }

    #[test]
    fn range_budget_accounts_for_speed_network_and_nearby_seeks() {
        let size = 48_000 * 60;
        assert_eq!(first_range(size, 0, 60_000, 100, 0), 72 * 1024);
        assert_eq!(first_range(size, 0, 60_000, 200, 0), MAX_START);
        assert!(first_range(size, 4200, 60_000, 100, 0) > 201_600);
        assert_eq!(first_range(size, 4200, 60_000, 100, 65_536), MIN_START);
        assert_eq!(first_range(size, 45_000, 60_000, 100, 0), MIN_START);
        assert_eq!(next_range(65_536, 1500, 100), 72 * 1024);
        assert_eq!(next_range(65_536, 1500, 200), 36 * 1024);
        assert_eq!(next_range(4_000_000, 5000, 100), CHUNK);
        for speed in [50, 100, 300] {
            for buffered in [-1, 0, 100, 5000, i64::MAX] {
                for rate in [0, 1, 16_384, 262_144, u64::MAX] {
                    assert!((MIN_START..=CHUNK).contains(&next_range(rate, buffered, speed)));
                }
            }
        }
    }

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
