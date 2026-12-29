//! A device stream stays on its owning thread. Switching it does not tear
//! down the decoder, listening journal, playback lease or clock.
use super::{Action, Control, Frame, Player};
use audnext_site::Result;
#[cfg(any(target_os = "windows", target_os = "macos"))]
use std::sync::mpsc;
use std::{sync::Arc, thread, time::Duration};

#[cfg(any(target_os = "windows", target_os = "macos"))]
mod native;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Volume {
    pub percent: u32,
    pub muted: i32,
    pub disconnected: i32,
}
impl Default for Volume {
    fn default() -> Self {
        Self {
            percent: 100,
            muted: 0,
            disconnected: 0,
        }
    }
}
impl Volume {
    fn gain(self) -> f32 {
        if self.muted != 0 {
            0.0
        } else {
            (self.percent.min(100) as f32 / 100.).powi(2)
        }
    }
}

pub(super) struct Fader {
    gain: f32,
    target: f32,
    steps: u32,
}
impl Default for Fader {
    fn default() -> Self {
        Self::new(Volume::default())
    }
}
impl Fader {
    pub fn new(volume: Volume) -> Self {
        let g = volume.gain();
        Self {
            gain: g,
            target: g,
            steps: 0,
        }
    }
    fn next(&mut self) -> f32 {
        if self.steps > 0 {
            self.gain += (self.target - self.gain) / self.steps as f32;
            self.steps -= 1;
        }
        self.gain
    }
}
pub(crate) struct Endpoint {
    pub id: String,
    pub name: String,
}
pub fn endpoints() -> Result<Vec<Endpoint>> {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        native::endpoints()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Ok(Vec::new())
    }
}
pub(super) enum Route {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    Switch(String, mpsc::SyncSender<Result<()>>),
    Close,
}
impl Player {
    pub fn volume(&self, value: Volume) {
        let mut f = self.control.flow.lock().unwrap();
        if f.mixer.target == 0. || value.gain() == 0. {
            f.levels = Levels::default();
        }
        f.mixer.target = value.gain();
        f.mixer.steps = 256;
    }
    pub fn disconnected(&self) -> bool {
        self.control.flow.lock().unwrap().disconnected
    }
    pub fn change_device(&self, device: &str) -> Result<()> {
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        {
            let tx = self
                .control
                .route
                .lock()
                .unwrap()
                .clone()
                .ok_or("播放还在准备中，请稍后选择")?;
            let (reply, done) = mpsc::sync_channel(0);
            tx.send(Route::Switch(device.into(), reply))
                .map_err(|_| "播放已结束")?;
            done.recv_timeout(Duration::from_secs(6))
                .map_err(|_| "切换音频设备超时，保持原有输出")?
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let _ = device;
            Err("请在 Windows 或 macOS 选择音频输出")
        }
    }
}
pub(super) struct Output {
    control: Arc<Control>,
    device: Option<thread::JoinHandle<()>>,
    monitor: Option<(Arc<std::sync::atomic::AtomicBool>, thread::JoinHandle<()>)>,
    pub rate: u32,
}
impl Output {
    pub fn open(control: &Arc<Control>, probe: bool) -> Result<Self> {
        if probe {
            let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let exit = done.clone();
            let test = control.clone();
            let worker = thread::Builder::new()
                .name("audnext-audio-test".into())
                .spawn(move || {
                    let mut buffer = [0f32; 960];
                    while !exit.load(std::sync::atomic::Ordering::Relaxed) {
                        render(&test, &mut buffer, 2, |v| v);
                        thread::sleep(Duration::from_millis(10));
                    }
                })
                .map_err(|_| "无法启动音频测试")?;
            return Ok(Self {
                control: control.clone(),
                device: None,
                monitor: Some((done, worker)),
                rate: 48000,
            });
        }
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        {
            native::launch(control)
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let _ = &control.device;
            Err("请在 Windows 或 macOS 使用音频输出")
        }
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        if let Some((done, task)) = self.monitor.take() {
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            let _ = task.join();
        }
        if let Some(tx) = self.control.route.lock().unwrap().take() {
            let _ = tx.send(Route::Close);
        }
        if let Some(worker) = self.device.take() {
            let _ = worker.join();
        }
    }
}

/// Eight 25 ms RMS readings from the final output, newest in the low
/// byte. A running sum and fractional frame clock avoid PCM copies, extra
/// locks, allocation, and drift at 44.1 kHz or after an endpoint change.
#[derive(Default)]
pub(super) struct Levels {
    sum: f32,
    count: u32,
    ticks: u32,
    rate: u32,
    pub(super) history: u64,
}

impl Levels {
    #[inline]
    fn observe(&mut self, energy: f32, rate: u32) {
        if self.rate != rate {
            *self = Self {
                rate,
                ..Self::default()
            };
        }
        self.ticks += 40;
        self.count += 1;
        self.sum += energy;
        if self.ticks >= rate {
            self.ticks -= rate;
            // A gently compressed display range keeps speech legible at
            // low volume. No sample or meter value is written to storage.
            let rms = (self.sum / self.count as f32).sqrt();
            let level = if rms > 0.0005 {
                (rms.sqrt() * 323.).min(255.) as u64
            } else {
                0
            };
            self.history = (self.history << 8) | level;
            self.sum = 0.;
            self.count = 0;
        }
    }
}

// Preserve the original PCM clock across endpoints with different rates.
// Phase is measured in integer ticks so long sessions cannot drift.
struct Bridge {
    input: u32,
    output: u32,
    phase: u32,
    generation: u64,
    epoch: u64,
}
impl Bridge {
    fn new(input: u32, output: u32, generation: u64) -> Self {
        Self {
            input,
            output,
            phase: 0,
            generation,
            epoch: 0,
        }
    }
    fn render<T: Copy>(
        &mut self,
        state: &Control,
        buf: &mut [T],
        channels: usize,
        convert: impl Fn(f32) -> T,
    ) {
        buf.fill(convert(0.0));
        let Ok(mut f) = state.flow.try_lock() else {
            return;
        };
        if f.device_generation != self.generation {
            return;
        }
        if f.epoch != self.epoch {
            self.epoch = f.epoch;
            self.phase = 0;
        }
        let now = std::time::Instant::now();
        let paused = f.paused;
        f.tick(now);
        if f.paused && !paused {
            state.decoder_ready.notify_one();
        }
        if f.paused || f.stop || f.seek.is_some() || f.disconnected {
            f.levels = Levels::default();
            return;
        }
        let fade = f.gain(now);
        let queued = f.queue.len();
        'buffer: for dst in buf.chunks_exact_mut(channels) {
            let Some(first) = f.queue.front() else {
                f.buffering = true;
                f.levels = Levels::default();
                break;
            };
            let at = first.at;
            let mut samples = first.samples;
            if self.phase > 0
                && let Some(next) = f.queue.get(1)
                && !next.after_silence
            {
                let ratio = self.phase as f32 / self.output as f32;
                for (v, n) in samples.iter_mut().zip(next.samples) {
                    *v += ratio * (n - *v);
                }
            }
            if f.crossing(at) {
                break;
            }
            let gain = fade * f.mixer.next();
            let [l, r] = samples.map(|v| v * gain);
            if channels == 1 {
                let mono = (l + r) * 0.5;
                dst[0] = convert(mono);
                f.levels.observe(mono * mono, self.output);
            } else {
                dst[0] = convert(l);
                dst[1] = convert(r);
                f.levels.observe((l * l + r * r) * 0.5, self.output);
            }
            self.phase += self.input;
            while self.phase >= self.output {
                self.phase -= self.output;
                let Some(Frame {
                    after_silence,
                    percent,
                    at,
                    ..
                }) = f.queue.pop_front()
                else {
                    f.buffering = true;
                    f.levels = Levels::default();
                    self.phase = 0;
                    break 'buffer;
                };
                if self.input > self.output && f.crossing(at) {
                    break 'buffer;
                }
                if after_silence {
                    f.mark(Action::Seek(at));
                }
                if f.last_speed != percent {
                    if f.last_speed != 0 && f.marks.len() < f.marks.capacity() {
                        f.mark(Action::Checkpoint);
                    }
                    f.last_speed = percent;
                }
                f.rendered += 1;
                f.position = at;
                f.buffering = false;
                if l.abs() > 0.00001 || r.abs() > 0.00001 {
                    f.audible += 1;
                }
            }
        }
        let limit = self.input as usize / 12;
        if queued > limit && f.queue.len() <= limit {
            state.tempo_ready.notify_one();
        }
        if f.seek.is_some() || (f.draining && queued > 0 && f.queue.is_empty()) {
            state.decoder_ready.notify_one();
        }
    }
}

fn render<T: Copy>(state: &Control, buf: &mut [T], channels: usize, convert: impl Fn(f32) -> T) {
    Bridge::new(48000, 48000, 0).render(state, buf, channels, convert)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    use cpal::traits::HostTrait;

    #[test]
    fn output_history_tracks_real_frames_and_forgets_old_positions() {
        let state = Control::default();
        let feed = |level, channels| {
            let mut f = state.flow.lock().unwrap();
            f.queue.extend((0..1200).map(|at| Frame {
                after_silence: false,
                percent: 100,
                samples: [level, -level],
                at,
            }));
            drop(f);
            render(&state, &mut vec![0.; 1200 * channels], channels, |v| v);
            state.flow.lock().unwrap().levels.history
        };
        let soft = feed(0.04, 2);
        let loud = feed(0.5, 2);
        assert!(soft > 0 && soft < (loud & 255));
        assert_eq!(loud >> 8, soft);
        // Antiphase stereo cancels on a mono endpoint.
        assert_eq!(feed(0.5, 1), loud << 8);
        state.flow.lock().unwrap().mixer = Fader::new(Volume {
            muted: 1,
            ..Volume::default()
        });
        assert_eq!(feed(0.5, 2) & 255, 0);
        let mut flow = state.flow.lock().unwrap();
        flow.manual(4200);
        assert_eq!(flow.levels.history, 0);
    }

    #[test]
    fn each_level_spans_twenty_five_milliseconds_at_the_device_rate() {
        let mut meter = Levels::default();
        for rate in [44100, 48000, 96000] {
            for _ in 0..rate / 5 {
                meter.observe(0.25, rate);
            }
            let levels = meter.history.to_le_bytes();
            assert!(levels[0] > 0 && levels.iter().all(|level| *level == levels[0]));
            assert_eq!((meter.count, meter.ticks), (0, 0));
        }
    }

    #[test]
    fn audio_callback_never_advances_time_on_pause_or_underrun() {
        let state = Control::default();
        let mut samples = [1f32; 4];
        {
            let mut f = state.flow.lock().unwrap();
            f.queue.push_back(Frame {
                after_silence: false,
                percent: 100,
                samples: [0.25, -0.5],
                at: 1234,
            });
            f.paused = true;
        }
        render(&state, &mut samples, 2, |v| v);
        assert_eq!(samples, [0.0; 4]);
        {
            let mut f = state.flow.lock().unwrap();
            assert_eq!(f.position, 0);
            f.paused = false;
        }
        render(&state, &mut samples, 2, |v| v);
        assert_eq!(samples, [0.25, -0.5, 0.0, 0.0]);
        assert_eq!(state.flow.lock().unwrap().position, 1234);
        render(&state, &mut samples, 2, |v| v);
        assert_eq!(samples, [0.0; 4]);
        assert_eq!(state.flow.lock().unwrap().position, 1234);
    }

    #[test]
    fn endpoint_changes_keep_source_time_and_silence_stale_streams() {
        let state = Control::default();
        {
            let mut f = state.flow.lock().unwrap();
            f.device_generation = 3;
            for i in 0..=9600 {
                f.queue.push_back(Frame {
                    after_silence: false,
                    percent: 100,
                    samples: [0.2, -0.2],
                    at: i / 48,
                });
            }
        }
        let mut data = [0.5; 882];
        let mut old = Bridge::new(48000, 44100, 2);
        old.render(&state, &mut data, 2, |v| v);
        assert_eq!(data, [0.0; 882]);
        assert_eq!(state.flow.lock().unwrap().rendered, 0);
        let mut active = Bridge::new(48000, 44100, 3);
        for _ in 0..10 {
            active.render(&state, &mut data, 2, |v| v);
        }
        assert_eq!(state.flow.lock().unwrap().rendered, 4800);
        state.flow.lock().unwrap().device_generation = 4;
        active.render(&state, &mut data, 2, |v| v);
        assert_eq!(data, [0.0; 882]);
        let mut next = Bridge::new(48000, 96000, 4);
        next.render(&state, &mut [0.; 19200], 2, |v| v);
        let f = state.flow.lock().unwrap();
        assert_eq!((f.rendered, f.position, f.queue.len()), (9600, 199, 1));
    }

    #[test]
    fn mute_ramps_without_changing_the_book_clock() {
        let state = Control::default();
        {
            let mut f = state.flow.lock().unwrap();
            f.mixer.target = 0.;
            f.mixer.steps = 256;
            for i in 0..512 {
                f.queue.push_back(Frame {
                    after_silence: false,
                    percent: 100,
                    samples: [0.5; 2],
                    at: i,
                });
            }
        }
        let mut data = [0.; 512];
        render(&state, &mut data, 1, |v| v);
        assert!(data[..256].windows(2).all(|v| v[0] > v[1]));
        assert_eq!(data[255..], [0.; 257]);
        let f = state.flow.lock().unwrap();
        assert_eq!((f.rendered, f.position), (512, 511));
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[test]
    fn native_device_callback() {
        if cpal::default_host().default_output_device().is_none() {
            println!("No default audio endpoint on this runner. Hardware callback not tested.");
            return;
        }
        let control = Arc::new(Control::default());
        control.flow.lock().unwrap().queue.push_back(Frame {
            after_silence: false,
            percent: 100,
            samples: [0.0, 0.0],
            at: 123,
        });
        let output = Output::open(&control, false).expect("open default audio endpoint");
        for _ in 0..100 {
            if control.flow.lock().unwrap().position == 123 {
                println!(
                    "Native output callback consumed a silent test frame at {} Hz",
                    output.rate
                );
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("audio callback did not consume the test frame");
    }
}
