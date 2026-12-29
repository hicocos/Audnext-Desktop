//! A conservative entry point for a distant, sample-accurate MP3 seek.
//! Symphonia's accurate MPEG seek walks every preceding frame. A constant
//! bitrate stream with an Info header can instead start a short walk just
//! before the destination. Other files can reuse verified frame offsets.

const PREROLL: u64 = 16;
const TOLERANCE: u64 = 2; // one-byte frame padding plus rounding

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Format {
    hz: u32,
    kbps: u32,
    samples: u32,
    mono: bool,
}

impl Format {
    // MPEG Layer III, excluding reserved rates, free format and CRC layouts.
    fn parse(bytes: &[u8]) -> Option<(Self, usize)> {
        let &[0xff, flags, rate, channels] = bytes.first_chunk::<4>()? else {
            return None;
        };
        if flags & 0xe7 != 0xe3 {
            return None;
        }
        let divisor = match (flags >> 3) & 3 {
            3 => 1,
            2 => 2,
            0 => 4,
            _ => return None,
        };
        let hz = [44_100, 48_000, 32_000].get(((rate >> 2) & 3) as usize)? / divisor;
        let rates = if divisor == 1 {
            [
                0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
            ]
        } else {
            [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160]
        };
        let kbps = *rates.get((rate >> 4) as usize)?;
        if kbps == 0 {
            return None;
        }
        let format = Self {
            hz,
            kbps,
            samples: if divisor == 1 { 1152 } else { 576 },
            mono: channels >> 6 == 3,
        };
        let padding = usize::from((rate >> 1) & 1);
        Some((format, format.bytes(1) as usize + padding))
    }

    // The 32-bit frame count in Info bounds this product even at 320 kb/s.
    fn bytes(self, frames: u64) -> u64 {
        frames * u64::from(self.samples) * u64::from(self.kbps) * 125 / u64::from(self.hz)
    }

    fn side_info(self) -> usize {
        match (self.samples == 1152, self.mono) {
            (true, false) => 32,
            (false, true) => 9,
            _ => 17,
        }
    }
}

pub(super) fn tag_len(head: &[u8]) -> Option<usize> {
    if !head.starts_with(b"ID3") {
        return Some(0);
    }
    let header = head.first_chunk::<10>()?;
    if !(2..=4).contains(&header[3]) || header[5] & 0x10 != 0 {
        return None;
    }
    let mut size = 0;
    for &byte in &header[6..] {
        if byte > 127 {
            return None;
        }
        size = (size << 7) | usize::from(byte);
    }
    Some(size + 10)
}

fn word(bytes: &[u8]) -> Option<u64> {
    Some(u64::from(u32::from_be_bytes(*bytes.first_chunk()?)))
}

pub(super) struct Plan {
    format: Format,
    first: u64,
    frame: u64,
    pub at: u64,
}

impl Plan {
    pub fn from_header(head: &[u8], size: u64, ms: i64) -> Option<Self> {
        let tag = tag_len(head)?;
        Self::after_tag(head.get(tag..)?, tag as u64, size, ms)
    }

    pub fn after_tag(bytes: &[u8], tag: u64, size: u64, ms: i64) -> Option<Self> {
        let (info, len) = Format::parse(bytes)?;
        let side = 4 + info.side_info();
        let header = bytes.get(side..len)?;
        // Xing/VBR, missing totals, inconsistent length or an unexpected
        // trailer all require a normal seek. Never infer CBR from file size.
        if !header.starts_with(b"Info") || bytes[4..side].iter().any(|&b| b != 0) {
            return None;
        }
        let flags = word(&header[4..])?;
        let fields = 16 + if flags & 4 != 0 { 100 } else { 0 } + if flags & 8 != 0 { 4 } else { 0 };
        if flags & 3 != 3 || flags > 15 || header.len() < fields {
            return None;
        }
        let count = word(&header[8..])?;
        if size.checked_sub(tag)? != word(&header[12..])? {
            return None;
        }
        let first = tag.checked_add(len as u64)?;
        let (format, _) = Format::parse(bytes.get(len..)?)?;
        if info.hz != format.hz
            || info.mono != format.mono
            || size.checked_sub(first)?.abs_diff(format.bytes(count)) > TOLERANCE
        {
            return None;
        }
        let target = u64::try_from(ms).ok()?.checked_mul(u64::from(format.hz))?
            / (1000 * u64::from(format.samples));
        if target >= count {
            return None;
        }
        let frame = target.checked_sub(PREROLL)?;
        let at = (first + format.bytes(frame)).checked_sub(TOLERANCE)?;
        let plan = Self {
            format,
            first,
            frame,
            at,
        };
        if at.checked_sub(tag)? < 256 * 1024 || !plan.matches(&bytes[len..], 0, first) {
            return None;
        }
        Some(plan)
    }

    fn matches(&self, bytes: &[u8], frame: u64, pos: u64) -> bool {
        let mut index = 0;
        for n in frame..=frame + PREROLL {
            let Some((format, len)) = bytes.get(index..).and_then(Format::parse) else {
                return false;
            };
            if format != self.format
                || (pos + index as u64).abs_diff(self.first + format.bytes(n)) > TOLERANCE
            {
                return false;
            }
            index += len;
        }
        index <= bytes.len()
    }

    // Walk real headers across the target. Require exactly one match,
    // preserving the same reference frames as an accurate seek from zero.
    pub fn locate(&self, bytes: &[u8]) -> Option<(u64, u64)> {
        let mut candidates = (0..=2 * TOLERANCE).filter(|&shift| {
            bytes
                .get(shift as usize..)
                .is_some_and(|v| self.matches(v, self.frame, self.at + shift))
        });
        let start = self.at + candidates.next()?;
        candidates
            .next()
            .is_none()
            .then_some((start, self.frame * u64::from(self.format.samples)))
    }
}

// Sparse, session-local checkpoints for originals without a usable Info map.
// Never use an average bitrate or a Xing percentage table as an exact clock.
// Each checkpoint is derived from an uninterrupted walk from the first frame.
const MAX_POINTS: usize = 16_384;
const INITIAL_STRIDE: u64 = 32;

#[derive(Clone, Copy)]
pub(super) struct Checkpoint {
    pub at: u64,
    pub samples: u64,
    header: [u8; 4],
    format: Format,
}
impl Checkpoint {
    pub fn matches(&self, data: &[u8]) -> bool {
        if data.get(..4) != Some(self.header.as_slice())
            || !matches!(metadata(data, self.format), Some(false))
        {
            return false;
        }
        let mut bytes = data;
        for _ in 0..PREROLL {
            let Some((format, len)) = Format::parse(bytes) else {
                return false;
            };
            if !self.format.compatible(format) || bytes.len() < len {
                return false;
            }
            bytes = &bytes[len..];
        }
        true
    }
}

impl Format {
    // Bitrate and padding may change from one MPEG Layer III frame to another.
    fn compatible(self, next: Self) -> bool {
        self.hz == next.hz && self.samples == next.samples && self.mono == next.mono
    }
}

// Distinguish the silent metadata packet removed by the demuxer from an
// ordinary first frame. Ambiguous headers remain on the normal seek path.
fn metadata(frame: &[u8], format: Format) -> Option<bool> {
    let side = 4 + format.side_info();
    if frame.get(36..40) == Some(b"VBRI") {
        return None;
    }
    if !matches!(frame.get(side..side + 4)?, b"Xing" | b"Info") {
        return Some(false);
    }
    let flags = word(frame.get(side + 4..)?)?;
    let required =
        side + 8 + 4 * (flags & 11).count_ones() as usize + if flags & 4 != 0 { 100 } else { 0 };
    (flags <= 15 && frame.len() >= required && frame[4..side].iter().all(|b| *b == 0))
        .then_some(true)
}

#[derive(Default)]
pub(super) struct Index {
    first: Option<u64>,
    format: Option<Format>,
    next: u64,
    frames: u64,
    stride: u64,
    points: Vec<(u64, [u8; 4])>,
    // A Range can end partway through the next four-byte header.
    partial: [u8; 4],
    used: usize,
    invalid: bool,
    info: bool,
}

impl Index {
    pub fn observe(&mut self, start: u64, data: &[u8]) {
        if self.invalid {
            return;
        }
        if start == 0 && self.first.is_none() {
            self.first = tag_len(data).map(|n| n as u64);
        }
        if self.format.is_none() {
            let Some(first) = self.first else { return };
            let Some(offset) = first
                .checked_sub(start)
                .and_then(|n| usize::try_from(n).ok())
            else {
                return;
            };
            let Some(head) = data.get(offset..) else {
                return;
            };
            let Some((format, len)) = Format::parse(head) else {
                return;
            };
            let Some(frame) = head.get(..len) else { return };
            let Some(tag) = metadata(frame, format) else {
                return;
            };
            self.info = tag && frame[4 + format.side_info()..].starts_with(b"Info");
            self.next = first + if tag { len as u64 } else { 0 };
            self.format = Some(format);
            self.stride = INITIAL_STRIDE;
        }
        let format = self.format.unwrap();
        while self.next < start + data.len() as u64 {
            // A seek may reread a prefix or jump over an unverified interval.
            // Never bridge a gap, even when the following bytes look valid.
            let position = self.next + self.used as u64;
            let Some(index) = position
                .checked_sub(start)
                .and_then(|n| usize::try_from(n).ok())
            else {
                break;
            };
            let Some(tail) = data.get(index..) else { break };
            let n = (4 - self.used).min(tail.len());
            self.partial[self.used..self.used + n].copy_from_slice(&tail[..n]);
            self.used += n;
            if self.used != 4 {
                break;
            }
            let Some((_, len)) =
                Format::parse(&self.partial).filter(|(next, _)| format.compatible(*next))
            else {
                // Includes trailing tags. Keep earlier, verified checkpoints.
                self.invalid = true;
                break;
            };
            if self.frames.is_multiple_of(self.stride) {
                if self.points.len() == MAX_POINTS {
                    for i in 0..MAX_POINTS / 2 {
                        self.points[i] = self.points[i * 2];
                    }
                    self.points.truncate(MAX_POINTS / 2);
                    self.stride *= 2;
                }
                self.points.push((self.next, self.partial));
            }
            self.next += len as u64;
            self.frames += 1;
            self.used = 0;
        }
    }

    pub fn checkpoint(&self, ms: i64, size: u64) -> Option<Checkpoint> {
        let format = self.format?;
        let target = u64::try_from(ms).ok()?.checked_mul(format.hz.into())?
            / (1000 * u64::from(format.samples));
        // Past the verified prefix, continue walking from its last safe
        // checkpoint. A usable Info map can jump much further in one read.
        if target >= self.frames && (self.info || self.invalid || self.next >= size) {
            return None;
        }
        let point = (target.min(self.frames).checked_sub(PREROLL)? / self.stride)
            .min(self.points.len().checked_sub(1)? as u64);
        let (at, header) = self.points[point as usize];
        (at >= 64 * 1024 && point != 0).then_some(Checkpoint {
            at,
            header,
            format,
            samples: point * self.stride * u64::from(format.samples),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use symphonia::core::{
        audio::SampleBuffer,
        formats::{SeekMode, SeekTo},
        io::MediaSourceStream,
        probe::Hint,
        units::Time,
    };

    // Silent 44.1 kHz Layer III frames with alternating padding and unique
    // ancillary bytes. No file, codec encoder or network is needed for CI.
    fn sample() -> Vec<u8> {
        const COUNT: u32 = 4800;
        let marker = [0xff, 0xfb, 0x90, 0x00];
        let (format, info_len) = Format::parse(&marker).unwrap();
        let size = info_len + format.bytes(COUNT.into()) as usize;
        let mut bytes = vec![0; size];
        bytes[..4].copy_from_slice(&marker);
        bytes[36..44].copy_from_slice(b"Info\x00\x00\x00\x03");
        bytes[44..48].copy_from_slice(&COUNT.to_be_bytes());
        bytes[48..52].copy_from_slice(&(size as u32).to_be_bytes());
        for frame in 0..COUNT {
            let start = info_len + format.bytes(frame.into()) as usize;
            let end = info_len + format.bytes((frame + 1).into()) as usize;
            bytes[start..start + 4].copy_from_slice(&marker);
            if end - start > info_len {
                bytes[start + 2] |= 2;
            }
            bytes[end - 4..end].copy_from_slice(&frame.to_be_bytes());
        }
        bytes
    }

    fn decoded(data: &[u8], ms: i64, origin: u64) -> (u64, u64, Vec<u8>, Vec<f32>) {
        let stream =
            MediaSourceStream::new(Box::new(Cursor::new(data.to_vec())), Default::default());
        let mut format = symphonia::default::get_probe()
            .format(
                &Hint::new(),
                stream,
                &Default::default(),
                &Default::default(),
            )
            .unwrap()
            .format;
        let track = &format.tracks()[0];
        let mut decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &Default::default())
            .unwrap();
        let time = Time::from(ms as f64 / 1000.);
        let target = if origin == 0 {
            SeekTo::Time {
                time,
                track_id: Some(track.id),
            }
        } else {
            let ts = track.codec_params.time_base.unwrap().calc_timestamp(time) - origin;
            SeekTo::TimeStamp {
                ts,
                track_id: track.id,
            }
        };
        let seek = format.seek(SeekMode::Accurate, target).unwrap();
        decoder.reset();
        let mut packets = Vec::new();
        let mut pcm = Vec::new();
        for _ in 0..12 {
            let packet = format.next_packet().unwrap();
            packets.extend_from_slice(&packet.data);
            if let Ok(audio) = decoder.decode(&packet) {
                let mut samples = SampleBuffer::<f32>::new(audio.capacity() as u64, *audio.spec());
                samples.copy_interleaved_ref(audio);
                pcm.extend_from_slice(samples.samples());
            }
        }
        assert!(!pcm.is_empty());
        (
            seek.required_ts + origin,
            seek.actual_ts + origin,
            packets,
            pcm,
        )
    }

    fn compare(data: &[u8], ms: i64) {
        let plan = Plan::from_header(&data[..32768], data.len() as u64, ms).unwrap();
        let (at, origin) = plan.locate(&data[plan.at as usize..]).unwrap();
        compare_at(data, ms, at, origin);
    }

    fn compare_at(data: &[u8], ms: i64, at: u64, origin: u64) {
        let reference = decoded(data, ms, 0);
        let local = decoded(&data[at as usize..], ms, origin);
        assert_eq!((reference.0, reference.1), (local.0, local.1));
        assert!(reference.2 == local.2, "different input packets at {ms}");
        assert!(reference.3 == local.3, "different decoded samples at {ms}");
    }

    fn compare_sparse(data: &[u8]) {
        let mut index = Index::default();
        // Non-aligned reads split MPEG headers as well as audio bodies.
        for (n, bytes) in data.chunks(32771).enumerate() {
            index.observe((n * 32771) as u64, bytes);
        }
        for ms in [25000, 32137, 65999, 93221, 123123] {
            let point = index.checkpoint(ms, data.len() as u64).unwrap();
            let tail = &data[point.at as usize..];
            assert!(point.matches(tail));
            assert!(!point.matches(&tail[1..4]));
            compare_at(data, ms, point.at, point.samples);
        }
    }

    #[test]
    fn sparse_index_only_trusts_contiguous_headers_and_preserves_timestamps() {
        let mut bytes = sample();
        compare_sparse(&bytes);
        bytes[36..40].copy_from_slice(b"Xing");
        compare_sparse(&bytes);
        let (_, n) = Format::parse(&bytes).unwrap();
        let raw = &bytes[n..];
        compare_sparse(raw);

        let mut index = Index::default();
        index.observe(0, &raw[..40_000]);
        index.observe(80_000, &raw[80_000..]);
        assert!(index.checkpoint(25_000, raw.len() as u64).is_none());
        index.observe(39_999, &raw[39_999..140_000]);
        let p = index.checkpoint(25_000, raw.len() as u64).unwrap();
        assert!(p.at < 140_000 && p.matches(&raw[p.at as usize..]));
        compare_at(raw, 25_000, p.at, p.samples);
        index.observe(140_000, &raw[140_000..]);
        let point = index.checkpoint(25_000, raw.len() as u64).unwrap();
        let mut changed = raw[point.at as usize..].to_vec();
        changed[2] ^= 0x10;
        assert!(!point.matches(&changed));
        assert!(index.checkpoint(250_000, raw.len() as u64).is_none());
        assert!(index.checkpoint(i64::MAX, raw.len() as u64).is_none());
    }

    #[test]
    fn sparse_index_compacts_without_changing_earlier_clock_positions() {
        let mut index = Index::default();
        let mut frame = vec![0; 417];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0]);
        let block = frame.repeat(256);
        for n in 0..=MAX_POINTS * INITIAL_STRIDE as usize / 256 {
            index.observe((n * block.len()) as u64, &block);
        }
        assert!(index.points.len() < MAX_POINTS);
        assert_eq!(index.stride, INITIAL_STRIDE * 2);
        for ms in [100_000, 600_000, 12_000_000] {
            let p = index.checkpoint(ms, index.next).unwrap();
            assert_eq!(p.samples / 1152 * 417, p.at);
        }
    }

    #[test]
    fn indexed_walk_matches_full_walk_and_rejects_corrupt_destinations() {
        let data = sample();
        for ms in [25000, 32137, 65999, 93221, 123456] {
            compare(&data, ms);
        }
        let plan = Plan::from_header(&data, data.len() as u64, 93221).unwrap();
        let shifted =
            Plan::after_tag(&data[..32768], 512_000, data.len() as u64 + 512_000, 93221).unwrap();
        assert_eq!(plan.at + 512_000, shifted.at);
        assert_eq!(tag_len(b"ID3\x04\0\0\0\x1f\x20\0"), Some(512_010));
        let mut part = data[plan.at as usize..].to_vec();
        assert!(plan.locate(&part[..8]).is_none());
        let shift = plan.locate(&part).unwrap().0 - plan.at;
        part[shift as usize + 2] = 0x50;
        assert!(plan.locate(&part).is_none());
    }

    #[test]
    fn untrusted_or_missing_info_falls_back_to_the_original_stream() {
        let mut data = sample();
        let size = data.len() as u64;
        for ms in [-1, 0, 500, 500_000, i64::MAX] {
            assert!(Plan::from_header(&data, size, ms).is_none());
        }
        assert!(Plan::from_header(&data, size - 4, 75000).is_none());
        for length in [0, 3, 4, 15, 51, 512, 1024] {
            assert!(Plan::from_header(&data[..length], size, 75000).is_none());
        }
        for index in [0, 1, 2, 18, 36, 43, 44, 50, 419] {
            data[index] ^= 0xff;
            assert!(Plan::from_header(&data, size, 75000).is_none());
            data[index] ^= 0xff;
        }
        data[36..40].copy_from_slice(b"Xing");
        assert!(Plan::from_header(&data, size, 75000).is_none());
        assert!(Plan::from_header(b"ID3\x04\0\0\xff\0\0\0", 15, 75000).is_none());
    }

    #[test]
    #[ignore = "requires ffmpeg with libmp3lame to generate test signals"]
    fn compare_encoded_signal_across_sample_rates() {
        for (rate, channels, kbps) in [
            (44100, 2, 128),
            (48000, 2, 192),
            (44100, 1, 64),
            (32000, 1, 96),
            (22050, 1, 48),
            (24000, 2, 64),
            (11025, 1, 32),
            (8000, 1, 32),
        ] {
            let path = std::env::temp_dir().join(format!("{}.mp3", uuid::Uuid::new_v4()));
            let done = std::process::Command::new("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-nostdin",
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("anoisesrc=sample_rate={rate}:seed=17:duration=125"),
                    "-ac",
                    &channels.to_string(),
                    "-codec:a",
                    "libmp3lame",
                    "-b:a",
                    &format!("{kbps}k"),
                ])
                .arg(&path)
                .status()
                .unwrap();
            assert!(done.success());
            let data = std::fs::read(&path).unwrap();
            std::fs::remove_file(&path).unwrap();
            println!("{rate} Hz · {channels} channels · {kbps} kb/s");
            compare_sparse(&data);
            for ms in [75000, 80123, 93768, 108001, 123123] {
                compare(&data, ms);
            }
        }
    }

    #[test]
    #[ignore = "requires ffmpeg with libmp3lame to generate test signals"]
    fn verify_vbr_and_untagged_signals() {
        for options in [vec!["-q:a", "4"], vec!["-b:a", "128k", "-write_xing", "0"]] {
            for rate in [22050, 44100, 48000] {
                let path = std::env::temp_dir().join(format!("{}.mp3", uuid::Uuid::new_v4()));
                let done = std::process::Command::new("ffmpeg")
                    .args([
                        "-v",
                        "error",
                        "-nostdin",
                        "-f",
                        "lavfi",
                        "-i",
                        &format!("anoisesrc=sample_rate={rate}:seed=19:duration=125"),
                        "-ac",
                        "2",
                        "-codec:a",
                        "libmp3lame",
                    ])
                    .args(&options)
                    .arg(&path)
                    .status()
                    .unwrap();
                assert!(done.success());
                let data = std::fs::read(&path).unwrap();
                std::fs::remove_file(&path).unwrap();
                compare_sparse(&data);
            }
        }
    }
}
