//! The decoder may be several seconds ahead. Keep the pitch-preserving stage
//! close to the output, so a speed change doesn't discard or re-fetch audio.
use super::{Control, Frame};
use audnext_site::Result;
use std::{
    num::{NonZeroU16, NonZeroU32},
    sync::Arc,
    thread,
};
use wsola::{Config, TimeStretch};

const BAD: &str = "无法初始化变速播放";

pub(crate) fn valid(percent: u32) -> bool {
    (50..=300).contains(&percent) && percent.is_multiple_of(5)
}

struct Stretch {
    processor: TimeStretch,
    buffer: Vec<f32>,
    scratch: Vec<f32>,
    rate: u32,
    start: Option<i64>,
    ticks: u64,
    last: i64,
}

impl Stretch {
    fn new(rate: u32) -> Result<Self> {
        let processor = TimeStretch::with_config(
            NonZeroU32::new(rate).ok_or(BAD)?,
            NonZeroU16::new(2).unwrap(),
            Config {
                hop_ms: 15.0,
                search_ms: 6.0,
            },
        )
        .map_err(|_| BAD)?;
        let size = processor.min_output_buff_size();
        Ok(Self {
            processor,
            buffer: vec![0.; size],
            scratch: Vec::new(),
            rate,
            start: None,
            ticks: 0,
            last: 0,
        })
    }
    fn reset(&mut self) {
        self.processor.reset();
        self.start = None;
        self.ticks = 0;
    }
    fn process(
        &mut self,
        input: &mut Vec<Frame>,
        percent: u32,
        drain: bool,
        output: &mut Vec<Frame>,
    ) {
        if self.start.is_none() && percent == 100 {
            output.append(input);
            return;
        }
        let Some(start) = self.start.or_else(|| input.first().map(|f| f.at)) else {
            return;
        };
        self.start = Some(start);
        if let Some(f) = input.last() {
            self.last = f.at;
        }
        self.scratch.clear();
        for frame in input.drain(..) {
            self.scratch.extend_from_slice(&frame.samples);
        }
        self.processor.set_tempo(percent as f32 / 100.0);
        self.processor.push(&self.scratch);
        if drain {
            self.processor.set_draining();
        }
        // WSOLA can produce a hop before all the source time it spans
        // has arrived. Leave that hop in the processor for the next block.
        // Only the actual end of a stream should trim the final samples.
        let hop = self.buffer.len() as u64 / 2 * u64::from(percent);
        let position = |ticks: u64| start + (ticks * 10 / u64::from(self.rate)) as i64;
        while drain || position(self.ticks + hop) <= self.last {
            let Ok(n) = self.processor.pull(&mut self.buffer) else {
                break;
            };
            for sample in self.buffer[..n].chunks_exact(2) {
                self.ticks += u64::from(percent);
                let at = position(self.ticks);
                if at > self.last {
                    continue;
                }
                output.push(Frame {
                    after_silence: false,
                    samples: [sample[0].clamp(-1.0, 1.0), sample[1].clamp(-1.0, 1.0)],
                    at,
                    percent,
                });
            }
            if drain && !self.processor.is_draining() {
                break;
            }
        }
        if drain {
            if let Some(frame) = output.last_mut() {
                frame.at = self.last;
            }
            self.reset();
        }
    }
}

pub(super) struct Stage {
    state: Arc<Control>,
    task: Option<thread::JoinHandle<()>>,
}

impl Stage {
    pub fn start(control: &Arc<Control>, rate: u32) -> Result<Self> {
        let mut stretch = Stretch::new(rate)?;
        let state = control.clone();
        let task = thread::Builder::new()
            .name("audnext-tempo".into())
            .spawn(move || {
                let mut input = Vec::with_capacity(1024);
                let mut output = Vec::with_capacity(4096);
                let mut epoch = 0;
                let mut processor = super::sound::Processor::new(rate);
                let mut processed = Vec::with_capacity(4096);
                loop {
                    let (percent, drain, sound) = {
                        let mut f = state.flow.lock().unwrap();
                        while !f.stop
                            && !f.tempo_done
                            && (f.paused
                                || f.queue.len() > rate as usize / 12
                                || f.seek.is_some()
                                || (f.source.is_empty() && !(f.draining && f.stretching)))
                        {
                            f = state.tempo_ready.wait(f).unwrap();
                        }
                        if f.stop || f.tempo_done {
                            break;
                        }
                        if f.epoch != epoch {
                            epoch = f.epoch;
                            stretch.reset();
                            processor.reset();
                        }
                        let n = 1024.min(f.source.len());
                        input.extend(f.source.drain(..n));
                        state.decoder_ready.notify_one();
                        f.stretching = true;
                        (f.percent, f.draining && f.source.is_empty(), f.sound)
                    };
                    stretch.process(&mut input, percent, drain, &mut output);
                    processor.process(&mut output, &mut processed, sound, drain);
                    let mut f = state.flow.lock().unwrap();
                    if f.epoch == epoch && !f.stop && f.source_error.is_none() {
                        f.queue.extend(processed.drain(..));
                        f.stretching = !drain && (stretch.start.is_some() || processor.pending());
                        if drain {
                            state.decoder_ready.notify_one();
                        }
                    } else {
                        processed.clear();
                    }
                }
            })
            .map_err(|_| BAD)?;
        Ok(Self {
            state: control.clone(),
            task: Some(task),
        })
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        self.state
            .flow
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tempo_done = true;
        self.state.tempo_ready.notify_one();
        if let Some(task) = self.task.take() {
            let _ = task.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn high_speed_keeps_the_same_frames_across_decoder_blocks() {
        // At 3x, a 15 ms synthesis hop spans 45 ms of source. WSOLA may
        // supply it after seeing only 36 ms beyond its current position.
        let rate = 48_000;
        let render = |block: usize, percent: u32| {
            let mut stretch = Stretch::new(rate).unwrap();
            let mut input = Vec::new();
            let mut output = Vec::new();
            for i in 1..=3 * rate {
                let sample = (i as f32 * std::f32::consts::TAU * 290. / rate as f32).sin();
                input.push(Frame {
                    after_silence: false,
                    samples: [sample, sample],
                    at: i64::from(i * 1000 / rate),
                    percent: 100,
                });
                if input.len() == block {
                    stretch.process(&mut input, percent, false, &mut output);
                    assert!(output.last().is_none_or(|frame| frame.at <= stretch.last));
                }
            }
            stretch.process(&mut input, percent, false, &mut output);
            stretch.process(&mut input, percent, true, &mut output);
            output
        };
        for percent in [300, 275] {
            let expected = render(usize::MAX, percent);
            let actual = render(1024, percent);
            assert_eq!(actual.len(), expected.len(), "speed {percent}%");
            assert!(
                actual
                    .iter()
                    .zip(&expected)
                    .all(|(a, b)| a.at == b.at && a.samples == b.samples)
            );
            let ms = actual.len() as i64 * 1000 / i64::from(rate);
            assert!((ms - 300_000 / i64::from(percent)).abs() < 16);
            assert_eq!(actual.last().unwrap().at, 3000);
        }
    }
    #[test]
    fn speed_changes_duration_without_transposing_speech() {
        let rate = 24000;
        for speed in (50..=300).step_by(25).chain([55, 95, 110, 135, 205, 295]) {
            let mut s = Stretch::new(rate).unwrap();
            let mut out = Vec::new();
            let mut input = Vec::new();
            for i in 0..rate {
                let v = (i as f32 * std::f32::consts::TAU * 220.0 / rate as f32).sin();
                input.push(Frame {
                    after_silence: false,
                    samples: [v, v],
                    at: ((i + 1) * 1000 / rate) as i64,
                    percent: 100,
                });
                if input.len() == 480 {
                    s.process(&mut input, speed, false, &mut out);
                }
            }
            s.process(&mut input, speed, true, &mut out);
            let seconds = out.len() as f64 / rate as f64;
            let crossings = out
                .windows(2)
                .filter(|w| w[0].samples[0] < 0. && w[1].samples[0] >= 0.)
                .count();
            let hz = crossings as f64 / seconds;
            assert!(
                (seconds - 100.0 / speed as f64).abs() < 0.045,
                "{speed} duration={seconds}"
            );
            assert!((hz - 220.0).abs() < 6.0, "{speed} pitch={hz}");
            assert!(out.windows(2).all(|w| w[1].at >= w[0].at));
            assert!(out.last().unwrap().at >= 970);
        }
        for invalid in [0, 49, 111, 301, u32::MAX] {
            assert!(!valid(invalid));
        }
    }
}
