use super::{
    DECODE, Engine, Frame, Media, Result,
    source::{Hls, Ranges},
};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::{CODEC_TYPE_MP3, CODEC_TYPE_NULL},
    errors::Error,
    formats::{SeekMode, SeekTo},
    io::{MediaSource, MediaSourceStream},
    probe::Hint,
    units::Time,
};

pub(super) enum Start {
    Track(i64),
    Fragment(i64),
    Mp3 { offset: i64, samples: u64 },
}

const BLOCK: usize = 2048;
const MAX_FRAMES: usize = 12 * 1024 * 1024 / size_of::<Frame>();

// Aim for five seconds of *listening* ahead at the current online speed.
// The callback can start immediately. Limit memory at 3x or high sample rates,
// and keep the smaller read-ahead for disk playback.
fn high_water(rate: u32, percent: u32, online: bool) -> usize {
    let frames = if online {
        rate as usize * 5 * percent.clamp(50, 300) as usize / 100
    } else {
        rate as usize * 3
    };
    frames.min(MAX_FRAMES - BLOCK)
}

pub(super) fn capacity(rate: u32, online: bool) -> usize {
    high_water(rate, 300, online) + BLOCK
}

impl Engine {
    fn push(&mut self, frames: &mut Vec<Frame>) -> Result<()> {
        loop {
            self.check()?;
            {
                let mut flow = self.c.state.flow.lock().unwrap();
                if flow.stop || flow.seek.is_some() {
                    return Err(super::INTERRUPTED);
                }
                if flow.source.len() < high_water(self.rate, flow.percent, self.local.is_none()) {
                    if let Some(last) = frames.last() {
                        flow.buffer.until = last.at;
                    }
                    let empty = flow.source.is_empty();
                    flow.source.extend(frames.drain(..));
                    if empty {
                        self.c.state.tempo_ready.notify_one();
                    }
                    return Ok(());
                }
                self.wait_for_output(flow);
            }
        }
    }

    pub(super) fn decode(&mut self, media: &Media, at: i64, end: i64) -> Result<bool> {
        let version = self.edition.layout.media_version_id;
        let offset = at - media.time_origin_ms;
        let hls = media.kind == "manifests";
        let mut complete = None;
        let (src, start): (Box<dyn MediaSource>, Start) = if hls {
            self.c.state.mp3.lock().unwrap().take();
            let (source, skip) = Hls::new(self.c.clone(), version, media, offset)?;
            complete = Some(source.complete.clone());
            (Box::new(source), Start::Fragment(skip))
        } else {
            let mut source = Ranges::new(
                self.c.clone(),
                version,
                media,
                offset,
                end - media.time_origin_ms,
            )?;
            let start = source.seek_start(offset)?;
            (Box::new(source), start)
        };
        self.decode_source(src, media.content_type.as_deref(), start, at, end)?;
        Ok(complete.is_none_or(|v| v.load(std::sync::atomic::Ordering::Acquire)))
    }
    pub(super) fn decode_source(
        &mut self,
        src: Box<dyn MediaSource>,
        mime: Option<&str>,
        start: Start,
        at: i64,
        end: i64,
    ) -> Result<()> {
        let stream = MediaSourceStream::new(src, Default::default());
        let mut hint = Hint::new();
        if matches!(start, Start::Fragment(_)) {
            hint.with_extension("mp4");
        } else if let Some(kind) = mime {
            hint.mime_type(kind);
        }
        let mut format = symphonia::default::get_probe()
            .format(&hint, stream, &Default::default(), &Default::default())
            .map_err(|_| DECODE)?
            .format;
        let track = format
            .tracks()
            .iter()
            .find(|track| track.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or(DECODE)?;
        let id = track.id;
        let tb = track.codec_params.time_base;
        let mut decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &Default::default())
            .map_err(|_| DECODE)?;
        let mut discard = 0;
        let seek_to = match start {
            Start::Fragment(ms) => {
                discard = ms;
                None
            }
            Start::Track(0) => None,
            Start::Track(ms) => Some(SeekTo::Time {
                time: Time::from(ms as f64 / 1000.0),
                track_id: Some(id),
            }),
            Start::Mp3 { offset, samples } => {
                if track.codec_params.codec != CODEC_TYPE_MP3 {
                    return Err(DECODE);
                }
                let desired = tb
                    .ok_or(DECODE)?
                    .calc_timestamp(Time::from(offset as f64 / 1000.0));
                Some(SeekTo::TimeStamp {
                    ts: desired.checked_sub(samples).ok_or(DECODE)?,
                    track_id: id,
                })
            }
        };
        if let Some(target) = seek_to {
            let seek = format
                .seek(SeekMode::Accurate, target)
                .map_err(|_| DECODE)?;
            let delta = tb
                .ok_or(DECODE)?
                .calc_time(seek.required_ts.saturating_sub(seek.actual_ts));
            discard = (delta.seconds as i64) * 1000 + (delta.frac * 1000.0) as i64;
            decoder.reset();
        }
        let mut skip = None;
        let mut frames = Vec::with_capacity(8192);
        let mut produced = 0i64;
        let mut phase = 0.0;
        let mut bad = 0;
        let mut prior = None;
        let mut scratch: Option<SampleBuffer<f32>> = None;
        let mut rate = 0;
        let mut time = at;
        loop {
            self.check()?;
            let packet = match format.next_packet() {
                Ok(packet) => packet,
                Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(_) => return Err(DECODE),
            };
            if packet.track_id() != id {
                continue;
            }
            let audio = match decoder.decode(&packet) {
                Ok(data) => data,
                Err(Error::DecodeError(_)) if bad < 4 => {
                    bad += 1;
                    continue;
                }
                Err(_) => return Err(DECODE),
            };
            bad = 0;
            let spec = *audio.spec();
            let channels = spec.channels.count();
            if !(8000..=384000).contains(&spec.rate)
                || !(1..=8).contains(&channels)
                || audio.capacity() > 1_048_576
                || (rate != 0 && rate != spec.rate)
            {
                return Err(DECODE);
            }
            rate = spec.rate;
            let drop = skip.get_or_insert((discard * rate as i64 / 1000) as usize);
            let capacity = audio.capacity() * channels;
            let samples =
                scratch.get_or_insert_with(|| SampleBuffer::new(audio.capacity() as u64, spec));
            if samples.capacity() < capacity {
                *samples = SampleBuffer::new(audio.capacity() as u64, spec);
            }
            samples.copy_interleaved_ref(audio);
            let step = rate as f64 / self.rate as f64;
            for sample in samples.samples().chunks_exact(channels) {
                if *drop > 0 {
                    *drop -= 1;
                    continue;
                }
                let mut pair = [sample[0], sample[1.min(channels - 1)]];
                if channels >= 3 {
                    for v in &mut pair {
                        *v = (*v + sample[2] * 0.707) * 0.6;
                    }
                }
                for v in &mut pair {
                    *v = if v.is_finite() {
                        v.clamp(-1.0, 1.0)
                    } else {
                        0.0
                    };
                }
                let last = prior.replace(pair).unwrap_or(pair);
                while phase < 1.0 {
                    let w = phase as f32;
                    let samples = [
                        last[0] + w * (pair[0] - last[0]),
                        last[1] + w * (pair[1] - last[1]),
                    ];
                    produced += 1;
                    time = at + produced * 1000 / i64::from(self.rate);
                    frames.push(Frame {
                        after_silence: false,
                        percent: 100,
                        samples,
                        at: time.min(end),
                    });
                    phase += step;
                    if frames.len() >= BLOCK {
                        self.push(&mut frames)?;
                    }
                    if time >= end {
                        self.push(&mut frames)?;
                        return Ok(());
                    }
                }
                phase -= 1.0;
            }
            if !frames.is_empty() {
                self.push(&mut frames)?;
            }
        }
        if produced == 0 || end - time > 1500 {
            return Err(DECODE);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefetch_covers_speed_changes_but_stays_bounded() {
        for rate in [44100, 48000] {
            for speed in [50, 100, 150, 200] {
                assert_eq!(
                    high_water(rate, speed, true),
                    rate as usize * 5 * speed as usize / 100
                );
            }
            assert_eq!(high_water(rate, 300, false), 3 * rate as usize);
        }
        for rate in [8000, 48000, 96000, 192000, 384000] {
            for online in [false, true] {
                assert!(capacity(rate, online) <= MAX_FRAMES);
                assert!(high_water(rate, 300, online) + BLOCK <= capacity(rate, online));
            }
        }
    }
}
