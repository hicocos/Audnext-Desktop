//! A session-bound decoder feeds a bounded queue. Playback time advances only
//! when the audio callback actually consumes a frame, never on HTTP prefetch.
mod decode;
mod output;
mod source;
use crate::{
    album::{self, Edition},
    playback::{Position, Resource, Source, Target, Timeline},
};
use audnext_site::{
    Result, Session,
    media::{Lease, Media, Playback, Point},
};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tokio::runtime::Handle;
use uuid::Uuid;

const INTERRUPTED: &str = "播放任务已切换";
const INVALID: &str = "站点返回的播放信息不匹配";
const DECODE: &str = "无法解码此段音频";
type Account = Arc<tokio::sync::Mutex<Session>>;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Status {
    // 0 stopped, 1 buffering, 2 playing, 3 paused, 4 ended
    pub state: i32,
    pub position: i64,
    pub duration: i64,
    pub audible: u64,
}

struct Frame {
    samples: [f32; 2],
    at: i64,
}
#[derive(Default)]
struct Flow {
    queue: VecDeque<Frame>,
    stop: bool,
    paused: bool,
    buffering: bool,
    ended: bool,
    seek: Option<i64>,
    position: i64,
    audible: u64,
    error: Option<&'static str>,
    source_error: Option<&'static str>,
}
#[derive(Default)]
struct Control {
    flow: Mutex<Flow>,
    device_failed: AtomicBool,
}

impl Control {
    // Demuxers can translate a failed Read into an apparent EOF or bad
    // codec. Preserve the transport failure, and silence already queued PCM.
    fn media_error(&self, error: &'static str) -> std::io::Error {
        let mut f = self.flow.lock().unwrap();
        f.source_error = Some(error);
        f.queue.clear();
        std::io::Error::other(error)
    }

    fn check(&self) -> Result<()> {
        if self.device_failed.load(Ordering::Relaxed) {
            return Err("音频设备已断开，请重新播放");
        }
        let f = self.flow.lock().unwrap();
        if f.stop || f.seek.is_some() {
            Err(INTERRUPTED)
        } else if let Some(e) = f.source_error {
            Err(e)
        } else {
            Ok(())
        }
    }
}

pub(crate) struct Player {
    control: Arc<Control>,
    task: Option<thread::JoinHandle<Result<()>>>,
    duration: i64,
}

impl Player {
    pub fn start(
        rt: Handle,
        session: Account,
        edition: Edition,
        at: i64,
        probe: bool,
    ) -> Result<Self> {
        let duration = edition.layout.duration_ms;
        if at < -1 || at >= duration {
            return Err("请选择有效的播放位置");
        }
        let control = Arc::new(Control::default());
        let state = control.clone();
        {
            let mut flow = state.flow.lock().unwrap();
            flow.buffering = true;
            flow.position = at.max(0);
        }
        let task = thread::Builder::new()
            .name("audnext-decoder".into())
            .spawn(move || {
                let connection = Connection {
                    rt,
                    session,
                    state: state.clone(),
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    play(connection, edition, at, probe)
                }))
                .unwrap_or(Err(DECODE));
                let mut flow = state.flow.lock().unwrap_or_else(|e| e.into_inner());
                flow.queue.clear();
                if let Err(e) = result {
                    if !flow.stop || e != INTERRUPTED {
                        flow.error = Some(e);
                    }
                } else if !flow.stop {
                    flow.ended = true;
                    flow.position = duration;
                }
                result
            })
            .map_err(|_| "无法创建音频线程")?;
        Ok(Self {
            control,
            task: Some(task),
            duration,
        })
    }
    pub fn control(&self, action: i32, at: i64) -> Result<()> {
        let mut flow = self.control.flow.lock().unwrap();
        if flow.ended || flow.error.is_some() {
            return Err("播放已结束");
        }
        match action {
            1 => flow.paused = true,
            2 => flow.paused = false,
            3 if (0..self.duration).contains(&at) => {
                flow.queue.clear();
                flow.position = at;
                flow.seek = Some(at);
                flow.buffering = true;
            }
            _ => return Err("播放操作无效"),
        }
        Ok(())
    }
    pub fn status(&self) -> Result<Status> {
        let f = self.control.flow.lock().unwrap();
        if let Some(error) = f.error {
            return Err(error);
        }
        let state = if f.ended {
            4
        } else if f.paused {
            3
        } else if f.buffering {
            1
        } else {
            2
        };
        Ok(Status {
            state,
            position: f.position,
            duration: self.duration,
            audible: f.audible,
        })
    }
    fn shutdown(&mut self) -> Result<()> {
        if let Some(task) = self.task.take() {
            {
                let mut f = self.control.flow.lock().unwrap();
                f.stop = true;
                f.queue.clear();
            }
            if let Ok(Err(CLOSE_FAILED)) = task.join() {
                return Err(CLOSE_FAILED);
            }
        }
        Ok(())
    }
    pub fn stop(mut self) -> Result<()> {
        self.shutdown()
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

#[derive(Clone)]
struct Connection {
    rt: Handle,
    session: Account,
    state: Arc<Control>,
}
impl Connection {
    fn call<T>(&self, f: impl AsyncFnOnce(&mut Session) -> Result<T>) -> Result<T> {
        self.rt.block_on(async {
            let mut s = self.session.lock().await;
            f(&mut s).await
        })
    }
}

fn point(position: Position) -> Point {
    Point {
        media_version_id: Uuid::from_u128(position.media_version_id),
        track_id: Uuid::from_u128(position.track_id),
        track_ms: position.track_ms,
        book_ms: position.book_ms,
    }
}

const CLOSE_FAILED: &str = "未能确认播放会话关闭，请检查站点的播放设备";
fn play(c: Connection, edition: Edition, at: i64, probe: bool) -> Result<()> {
    let output = output::Output::open(&c.state, probe)?;
    let timeline = album::timeline(&edition.layout)?;
    let start = (at >= 0).then(|| point(timeline.position(at)));
    let device = c.call(async |s| Ok(s.device_id()))?;
    let first = c.call(async |s| {
        s.create_playback(edition.item, edition.layout.media_version_id, start)
            .await
    })?;
    let id = first.session.session_id;
    if id.is_nil() || first.session.device_id != device || first.session.item_id != edition.item {
        return Err(INVALID);
    }
    let mut engine = Engine {
        c: c.clone(),
        id,
        device,
        edition,
        timeline,
        rate: output.rate,
        renew: Instant::now(),
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| engine.run(first)))
        .unwrap_or(Err(DECODE));
    drop(output);
    c.call(async |s| s.close_playback(id).await)
        .map_err(|_| CLOSE_FAILED)?;
    result
}

struct Engine {
    c: Connection,
    id: Uuid,
    device: Uuid,
    edition: Edition,
    timeline: Timeline,
    rate: u32,
    renew: Instant,
}

impl Engine {
    fn bind(&mut self, lease: &Lease) -> Result<()> {
        if lease.session_id != self.id
            || lease.device_id != self.device
            || lease.item_id != self.edition.item
            || lease.media_version_id != self.edition.layout.media_version_id
        {
            return Err(INVALID);
        }
        self.renew = Instant::now() + lease.renewal_delay()?;
        Ok(())
    }

    fn check(&mut self) -> Result<()> {
        self.c.state.check()?;
        if Instant::now() >= self.renew {
            let lease = self.c.call(async |s| s.renew(self.id).await)?;
            self.bind(&lease)?;
        }
        Ok(())
    }
    fn wait(&mut self, d: Duration) -> Result<()> {
        let end = Instant::now() + d;
        while Instant::now() < end {
            self.check()?;
            thread::sleep(
                end.saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(25)),
            );
        }
        Ok(())
    }

    fn resource(&self, receipt: &Playback) -> Result<(Media, i64)> {
        let p = receipt.position;
        let version = self.edition.layout.media_version_id;
        let layout = &receipt.timeline;
        if layout.media_version_id != version
            || layout.duration_ms != self.edition.layout.duration_ms
            || layout.tracks.len() != self.edition.layout.tracks.len()
            || !layout
                .tracks
                .iter()
                .zip(&self.edition.layout.tracks)
                .all(|(a, b)| {
                    a.track_id == b.track_id
                        && a.offset_ms == b.offset_ms
                        && a.duration_ms == b.duration_ms
                })
        {
            return Err(INVALID);
        }
        let at = Position {
            media_version_id: p.media_version_id.as_u128(),
            track_id: p.track_id.as_u128(),
            book_ms: p.book_ms,
            track_ms: p.track_ms,
        };
        let target = Target {
            session_id: self.id.as_u128(),
            target_id: receipt.target_id.as_u128(),
            track_selection: receipt.session.track_selection,
            generation: 0,
        };
        let m = receipt
            .resources
            .iter()
            .find(|m| {
                m.track_id == Some(p.track_id) || (m.kind == "manifests" && m.track_id.is_none())
            })
            .ok_or(INVALID)?;
        m.checked_path(version)?;
        let source = match m.kind.as_str() {
            "tracks" => Source::Track(at.track_id),
            "artifacts" => Source::Artifact(at.track_id),
            "manifests" => Source::Manifest(m.track_id.map(|id| id.as_u128())),
            _ => return Err(INVALID),
        };
        let resource = Resource {
            source,
            time_origin_ms: m.time_origin_ms,
            window_end_ms: m.window_end_ms,
        };
        self.timeline.window(target, at, resource).ok_or(INVALID)?;
        let t = layout
            .tracks
            .iter()
            .find(|t| t.track_id == p.track_id)
            .ok_or(INVALID)?;
        Ok((
            m.clone(),
            m.window_end_ms.unwrap_or(t.offset_ms + t.duration_ms),
        ))
    }

    fn run(&mut self, mut receipt: Playback) -> Result<()> {
        loop {
            let result = self.window(&mut receipt);
            let seek = {
                let mut f = self.c.state.flow.lock().unwrap();
                if f.stop {
                    return Err(INTERRUPTED);
                }
                if f.seek.is_some() {
                    f.source_error = None;
                }
                f.seek.take()
            };
            let next = if let Some(at) = seek {
                at
            } else {
                match result {
                    Ok(end) if end >= self.edition.layout.duration_ms => return Ok(()),
                    Ok(end) => end,
                    Err(e) => return Err(e),
                }
            };
            let position = point(self.timeline.position(next));
            let previous =
                (seek.is_none() && receipt.session.track_selection).then_some(receipt.target_id);
            receipt = self
                .c
                .call(async |s| s.select(self.id, position, false, previous).await)?;
            if receipt.position.book_ms != next {
                return Err(INVALID);
            }
        }
    }

    fn window(&mut self, receipt: &mut Playback) -> Result<i64> {
        let mut retry = false;
        loop {
            let target = receipt.target_id;
            let started = Instant::now();
            loop {
                self.bind(&receipt.session)?;
                self.check()?;
                if receipt.target_id != target || target.is_nil() {
                    return Err(INVALID);
                }
                match receipt.state.as_str() {
                    "ready" => break,
                    "preparing" if started.elapsed() < Duration::from_secs(120) => {
                        let after = receipt.retry_after_seconds.unwrap_or(1).clamp(1, 120);
                        self.wait(Duration::from_secs(after))?;
                        *receipt = self.c.call(async |s| s.ready(self.id, target).await)?;
                    }
                    _ => return Err("音频准备失败或等待超时"),
                }
            }
            let (media, end) = self.resource(receipt)?;
            let at = receipt.position.book_ms;
            {
                let mut f = self.c.state.flow.lock().unwrap();
                if f.queue.is_empty() && f.seek.is_none() {
                    f.position = at;
                }
            }
            let result = self.decode(&media, at, end);
            self.check()?;
            if result == Err(DECODE)
                && !retry
                && media.kind != "manifests"
                && receipt.session.track_selection
            {
                let start = {
                    let mut f = self.c.state.flow.lock().unwrap();
                    f.queue.clear();
                    f.position.max(at).min(end - 1)
                };
                let p = point(self.timeline.position(start));
                *receipt = self
                    .c
                    .call(async |s| s.select(self.id, p, true, None).await)?;
                retry = true;
                continue;
            }
            result?;
            // Only a completely read window can be replaced. The last seconds
            // of queued PCM can then play while the next target is prepared.
            if !receipt.session.track_selection
                || media.kind == "manifests"
                || end == self.edition.layout.duration_ms
            {
                while !self.c.state.flow.lock().unwrap().queue.is_empty() {
                    self.wait(Duration::from_millis(10))?;
                }
                if end == self.edition.layout.duration_ms {
                    self.wait(Duration::from_millis(100))?;
                }
            }
            return Ok(end);
        }
    }
}
