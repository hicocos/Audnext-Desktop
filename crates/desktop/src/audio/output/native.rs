//! Core Audio / WASAPI output. All stream creation and destruction happens
//! on a single worker. An unapproved fallback must not move private audio
//! from disconnected headphones onto an unexpected speaker.
use super::*;
use cpal::{
    Device, SampleFormat, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::sync::atomic::{AtomicBool, Ordering};

const MISSING: &str = "所选音频设备已断开，请打开音频输出设置";
const FORMAT: &str = "音频设备格式不受支持";
fn available() -> Result<Vec<(Endpoint, Device)>> {
    let mut list = vec![];
    let mut occurrences = std::collections::HashMap::new();
    let host = cpal::default_host();
    for device in host
        .output_devices()
        .map_err(|_| "无法读取系统音频输出列表")?
    {
        let Ok(name) = device.name() else { continue };
        let name = name.trim();
        if name.is_empty() || name.contains('\0') {
            continue;
        }
        let ordinal = occurrences.entry(name.to_string()).or_insert(0usize);
        *ordinal += 1;
        let label = if *ordinal == 1 {
            name.to_owned()
        } else {
            format!("{name} ({ordinal})")
        };
        let id = format!("{ordinal}:{name}");
        list.push((Endpoint { id, name: label }, device));
    }
    Ok(list)
}
pub(super) fn endpoints() -> Result<Vec<Endpoint>> {
    Ok(available()?.into_iter().map(|v| v.0).collect())
}
struct Live {
    _stream: Stream,
    failed: Arc<AtomicBool>,
    rate: u32,
}
impl Live {
    fn open(
        control: &Arc<Control>,
        device_id: &str,
        source: Option<u32>,
        generation: u64,
    ) -> Result<Self> {
        let device = if device_id.is_empty() {
            cpal::default_host()
                .default_output_device()
                .ok_or("未找到可用的音频输出设备")?
        } else {
            available()?
                .into_iter()
                .find(|v| v.0.id == device_id)
                .ok_or(MISSING)?
                .1
        };
        let supported = device
            .default_output_config()
            .map_err(|_| "无法打开音频设备")?;
        let config = supported.config();
        let rate = config.sample_rate.0;
        if config.channels == 0 || !(8000..=384000).contains(&rate) {
            return Err(FORMAT);
        }
        let bridge = Bridge::new(source.unwrap_or(rate), rate, generation);
        let failed = Arc::new(AtomicBool::new(false));
        let stream = match supported.sample_format() {
            SampleFormat::F32 => stream::<f32>(&device, &config, control, failed.clone(), bridge),
            SampleFormat::I16 => stream::<i16>(&device, &config, control, failed.clone(), bridge),
            SampleFormat::I32 => stream::<i32>(&device, &config, control, failed.clone(), bridge),
            SampleFormat::U16 => stream::<u16>(&device, &config, control, failed.clone(), bridge),
            _ => return Err(FORMAT),
        }?;
        stream.play().map_err(|_| "音频设备启动失败")?;
        if failed.load(Ordering::Acquire) {
            return Err(MISSING);
        }
        Ok(Self {
            _stream: stream,
            failed,
            rate,
        })
    }
}
fn stream<T: cpal::SizedSample + cpal::FromSample<f32>>(
    device: &Device,
    config: &StreamConfig,
    control: &Arc<Control>,
    failed: Arc<AtomicBool>,
    mut converter: Bridge,
) -> Result<Stream> {
    let channels = config.channels as usize;
    let state = control.clone();
    device
        .build_output_stream(
            config,
            move |buf: &mut [T], _| converter.render(&state, buf, channels, T::from_sample),
            move |_| failed.store(true, Ordering::Release),
            None,
        )
        .map_err(|_| "无法创建音频输出流")
}

pub(super) fn launch(control: &Arc<Control>) -> Result<Output> {
    let (tx, rx) = mpsc::channel();
    let (ready, wait) = mpsc::sync_channel(1);
    let state = control.clone();
    let task = thread::Builder::new()
        .name("audnext-output".into())
        .spawn(move || {
            let mut generation = 1u64;
            let mut active = match Live::open(&state, &state.device, None, generation) {
                Ok(v) => v,
                Err(e) => {
                    let _ = ready.send(Err(e));
                    return;
                }
            };
            let rate = active.rate;
            state.flow.lock().unwrap().device_generation = generation;
            if ready.send(Ok(rate)).is_err() {
                return;
            }
            loop {
                if active.failed.swap(false, Ordering::AcqRel) {
                    let mut f = state.flow.lock().unwrap();
                    if !f.stop && !f.ended {
                        if !f.paused {
                            f.mark(Action::Pause);
                        }
                        f.paused = true;
                        f.disconnected = true;
                        f.levels = Default::default();
                        state.wake();
                    }
                }
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(Route::Switch(key, reply)) => {
                        let next = generation.wrapping_add(1);
                        match Live::open(&state, &key, Some(rate), next) {
                            Ok(candidate) => {
                                let mut f = state.flow.lock().unwrap();
                                if f.stop || f.ended {
                                    let _ = reply.send(Err("播放已结束"));
                                    continue;
                                }
                                // Rendezvous prevents a timed-out request from taking effect later.
                                if reply.send(Ok(())).is_err() {
                                    continue;
                                }
                                f.device_generation = next;
                                f.levels = Default::default();
                                generation = next;
                                f.disconnected = false;
                                drop(f);
                                active = candidate;
                            }
                            Err(e) => {
                                let _ = reply.send(Err(e));
                            }
                        }
                    }
                    Ok(Route::Close) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        })
        .map_err(|_| "无法启动音频设备管理")?;
    let rate = wait.recv().map_err(|_| "音频线程异常退出")??;
    *control.route.lock().unwrap() = Some(tx);
    Ok(Output {
        control: control.clone(),
        device: Some(task),
        monitor: None,
        rate,
    })
}
