//! The device callback never performs I/O, waits for a lock or decodes packets.
use super::{Control, Frame};
use audnext_site::Result;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{sync::Arc, thread, time::Duration};

pub(super) struct Output {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    _device: Option<cpal::Stream>,
    monitor: Option<(Arc<std::sync::atomic::AtomicBool>, thread::JoinHandle<()>)>,
    pub rate: u32,
}

impl Output {
    pub fn open(control: &Arc<Control>, probe: bool) -> Result<Self> {
        if probe {
            // The explicit test sink uses the exact render path, with no sound
            // card requirement. It is never used as a fallback for a failed device.
            let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let exit = done.clone();
            let control = control.clone();
            let worker = thread::Builder::new()
                .name("audnext-audio-test".into())
                .spawn(move || {
                    let mut buffer = [0f32; 960];
                    while !exit.load(std::sync::atomic::Ordering::Relaxed) {
                        render(&control, &mut buffer, 2, |v| v);
                        thread::sleep(Duration::from_millis(10));
                    }
                })
                .map_err(|_| "无法启动音频测试")?;
            return Ok(Self {
                #[cfg(any(target_os = "macos", target_os = "windows"))]
                _device: None,
                monitor: Some((done, worker)),
                rate: 48000,
            });
        }
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            let device = cpal::default_host()
                .default_output_device()
                .ok_or("未找到可用的音频输出设备")?;
            let supported = device
                .default_output_config()
                .map_err(|_| "无法打开音频设备")?;
            let config = supported.config();
            let rate = config.sample_rate.0;
            if config.channels == 0 || !(8000..=384000).contains(&rate) {
                return Err("设备音频格式不受支持");
            }
            let stream = match supported.sample_format() {
                cpal::SampleFormat::F32 => stream::<f32>(&device, &config, control),
                cpal::SampleFormat::I16 => stream::<i16>(&device, &config, control),
                cpal::SampleFormat::I32 => stream::<i32>(&device, &config, control),
                cpal::SampleFormat::U16 => stream::<u16>(&device, &config, control),
                _ => return Err("设备音频格式不受支持"),
            }?;
            stream.play().map_err(|_| "音频设备启动失败")?;
            Ok(Self {
                _device: Some(stream),
                monitor: None,
                rate,
            })
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        Err("请在 Windows 或 macOS 使用音频输出")
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        if let Some((done, task)) = self.monitor.take() {
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            let _ = task.join();
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn stream<T: cpal::SizedSample + cpal::FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    control: &Arc<Control>,
) -> Result<cpal::Stream> {
    let channels = usize::from(config.channels);
    let state = control.clone();
    let error = control.clone();
    device
        .build_output_stream(
            config,
            move |buf: &mut [T], _| render(&state, buf, channels, T::from_sample),
            move |_| {
                error
                    .device_failed
                    .store(true, std::sync::atomic::Ordering::Relaxed)
            },
            None,
        )
        .map_err(|_| "无法创建音频输出流")
}

fn render<T: Copy>(state: &Control, buf: &mut [T], channels: usize, convert: impl Fn(f32) -> T) {
    buf.fill(convert(0.0));
    let Ok(mut flow) = state.flow.try_lock() else {
        return;
    };
    let now = std::time::Instant::now();
    flow.tick(now);
    if flow.paused || flow.stop || flow.seek.is_some() {
        return;
    }
    let gain = flow.gain(now);
    for dst in buf.chunks_exact_mut(channels) {
        let Some(Frame {
            after_silence,
            percent,
            samples: [l, r],
            at,
        }) = flow.queue.pop_front()
        else {
            flow.buffering = true;
            break;
        };
        if flow.crossing(at) {
            break;
        }
        // Crossing a removed quiet span counts as a seek, including the
        // first real frame after an underrun or a pause.
        if after_silence {
            flow.mark(super::Action::Seek(at));
        }
        let (l, r) = (l * gain, r * gain);
        if channels == 1 {
            dst[0] = convert((l + r) * 0.5);
        } else {
            dst[0] = convert(l);
            dst[1] = convert(r);
        }
        if flow.last_speed != percent {
            if flow.last_speed != 0 && flow.marks.len() < flow.marks.capacity() {
                flow.mark(super::Action::Checkpoint);
            }
            flow.last_speed = percent;
        }
        flow.rendered += 1;
        flow.position = at;
        flow.buffering = false;
        if l.abs() > 0.00001 || r.abs() > 0.00001 {
            flow.audible += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
