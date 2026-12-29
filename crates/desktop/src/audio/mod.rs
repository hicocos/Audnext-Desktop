//! A session-bound decoder feeds a bounded queue. Playback time advances only
//! when the audio callback actually consumes a frame, never on HTTP prefetch.
pub(crate) mod assist;
mod decode;
mod delivery;
pub(crate) use delivery::{Delivery, Route};
mod mp3;
pub(crate) mod output;
pub(crate) mod repeat;
pub(crate) mod sound;
mod source;
pub(crate) mod tempo;
use crate::{
    album::{self, Edition},
    playback::{Position, Resource, Source, Target, Timeline},
    progress::{Action, Journal, Log, Mark},
};
use audnext_site::{
    Result, Session,
    media::{Lease, Media, MediaReader, Playback, PlaybackMode, Point},
};
use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, MutexGuard},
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
    after_silence: bool,
    percent: u32,
    samples: [f32; 2],
    at: i64,
}
#[derive(Default)]
struct Flow {
    buffer: delivery::Buffer,
    // Per-player throughput estimate, never media data or a playback grant.
    range_bps: u64,
    substituted: bool,
    schedule: assist::Schedule,
    sound: sound::Sound,
    mixer: output::Fader,
    levels: output::Levels,
    device_generation: u64,
    disconnected: bool,
    repeat: Option<repeat::Segment>,
    selection: Option<(i64, i64)>,
    queue: VecDeque<Frame>,
    source: VecDeque<Frame>,
    marks: VecDeque<Mark>,
    rendered: u64,
    last_mark: u64,
    last_speed: u32,
    percent: u32,
    epoch: u64,
    stretching: bool,
    tempo_done: bool,
    draining: bool,
    stop: bool,
    paused: bool,
    paused_at: Option<Instant>,
    rewind: u32,
    buffering: bool,
    ended: bool,
    auto_finish: bool,
    seek: Option<i64>,
    position: i64,
    audible: u64,
    error: Option<&'static str>,
    source_error: Option<&'static str>,
}
impl Flow {
    fn mark(&mut self, action: Action) {
        self.marks.push_back(Mark {
            action,
            at: self.position,
            rendered: self.rendered,
        });
        self.last_mark = self.rendered;
    }
    fn clear_pcm(&mut self) {
        self.buffer = delivery::Buffer::default();
        self.levels = output::Levels::default();
        self.queue.clear();
        self.source.clear();
        self.epoch = self.epoch.wrapping_add(1);
        self.stretching = false;
        self.draining = false;
    }
}

#[derive(Default)]
struct Control {
    flow: Mutex<Flow>,
    // No audio or access grants are kept in this account-local cache.
    indexes: source::Indexes,
    decoder_ready: Condvar,
    tempo_ready: Condvar,
    device: String,
    route: Mutex<Option<std::sync::mpsc::Sender<output::Route>>>,
}

impl Control {
    // Waiters always check the flow under its own mutex. A callback only
    // signals transitions, it never waits for either producer.
    fn wake(&self) {
        self.decoder_ready.notify_one();
        self.tempo_ready.notify_one();
    }

    // Demuxers can translate a failed Read into an apparent EOF or bad
    // codec. Preserve the transport failure, and silence already queued PCM.
    fn media_error(&self, error: &'static str) -> std::io::Error {
        let mut f = self.flow.lock().unwrap();
        f.source_error = Some(error);
        f.clear_pcm();
        std::io::Error::other(error)
    }

    fn check(&self) -> Result<()> {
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

pub(crate) enum Input {
    Online(Account, Option<Box<crate::downloads::Copy>>),
    Local(Box<crate::downloads::Copy>),
}

// Release a playback slot in the background. The following decoder waits
// here (not on the serial reader queue), including for single-slot sites.
// A queued decoder can itself be stopped without creating another session.
#[derive(Default)]
struct Lane {
    occupied: Mutex<bool>,
    changed: Condvar,
}
struct Slot<'a>(&'a Lane);
impl Lane {
    fn enter(&self, state: &Control) -> Result<Slot<'_>> {
        let mut occupied = self.occupied.lock().unwrap();
        while *occupied && !state.flow.lock().unwrap().stop {
            occupied = self.changed.wait(occupied).unwrap();
        }
        if state.flow.lock().unwrap().stop {
            return Err(INTERRUPTED);
        }
        *occupied = true;
        Ok(Slot(self))
    }
}
impl Drop for Slot<'_> {
    fn drop(&mut self) {
        *self.0.occupied.lock().unwrap() = false;
        self.0.changed.notify_all();
    }
}
type Decoder = thread::JoinHandle<Result<()>>;
fn join(task: Decoder) -> Result<()> {
    match task.join() {
        Ok(Err(e @ (CLOSE_FAILED | crate::progress::DISK))) => Err(e),
        Err(_) => Err("播放线程异常退出，未能确认进度"),
        _ => Ok(()),
    }
}

#[derive(Default)]
pub(crate) struct Sessions {
    lane: Arc<Lane>,
    indexes: source::Indexes,
    finishing: Vec<Decoder>,
}
impl Sessions {
    pub fn collect(&mut self, wait: bool) -> Result<()> {
        let mut result = Ok(());
        for task in self
            .finishing
            .extract_if(.., |task| wait || task.is_finished())
        {
            result = result.and(join(task));
        }
        result
    }
}
impl Drop for Sessions {
    fn drop(&mut self) {
        let _ = self.collect(true);
    }
}

struct Running {
    task: Decoder,
    lane: Arc<Lane>,
    done: std::sync::mpsc::Receiver<()>,
    online: bool,
}

pub(crate) struct Player {
    control: Arc<Control>,
    task: Option<Running>,
    duration: i64,
    probe: bool,
}
pub(crate) struct Settings<'a> {
    pub mode: PlaybackMode,
    pub auto_finish: bool,
    pub speed: u32,
    pub rewind: u32,
    pub sound: sound::Sound,
    pub volume: output::Volume,
    pub device: String,
    pub rule: audnext_site::skip::Rule,
    pub timer: assist::Timer,
    pub selection: Option<(i64, i64)>,
    pub sessions: &'a Sessions,
}

impl Player {
    pub fn start(
        rt: Handle,
        input: Input,
        edition: Edition,
        at: i64,
        probe: bool,
        log: Log,
        settings: Settings<'_>,
    ) -> Result<Self> {
        let duration = edition.layout.duration_ms;
        if at < -1 || at >= duration {
            return Err("请选择有效的播放位置");
        }
        let control = Arc::new(Control {
            device: settings.device,
            indexes: settings.sessions.indexes.clone(),
            ..Control::default()
        });
        let state = control.clone();
        {
            let mut flow = state.flow.lock().unwrap();
            flow.buffering = true;
            flow.position = at.max(0);
            flow.percent = settings.speed;
            flow.rewind = settings.rewind;
            flow.sound = settings.sound;
            flow.mixer = output::Fader::new(settings.volume);
            flow.selection = settings.selection;
            flow.auto_finish = settings.auto_finish;
            flow.schedule = assist::Schedule::new(&edition.layout, settings.rule, settings.timer);
            flow.schedule.focus(settings.selection);
            flow.marks.reserve(64);
        }
        let online = matches!(&input, Input::Online(..));
        let lane = settings.sessions.lane.clone();
        let next = lane.clone();
        let (finished, done) = std::sync::mpsc::channel();
        let task = thread::Builder::new()
            .name("audnext-decoder".into())
            .spawn(move || {
                let _finished = finished;
                let _slot = next.enter(&state)?;
                let (session, local) = match input {
                    Input::Online(session, standby) => (Some(session), standby),
                    Input::Local(copy) => (None, Some(copy)),
                };
                let connection = Connection {
                    rt,
                    mode: settings.mode,
                    session,
                    state: state.clone(),
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    play(connection, edition, at, probe, log, local)
                }))
                .unwrap_or(Err(DECODE));
                let mut flow = state.flow.lock().unwrap_or_else(|e| e.into_inner());
                flow.clear_pcm();
                if let Err(e) = result {
                    if !flow.stop || e != INTERRUPTED {
                        flow.error = Some(e);
                    }
                } else if !flow.stop {
                    flow.ended = true;
                    flow.position = flow.selection.map_or(duration, |(_, end)| end);
                }
                result
            })
            .map_err(|_| "无法创建音频线程")?;
        Ok(Self {
            control,
            task: Some(Running {
                task,
                done,
                lane,
                online,
            }),
            duration,
            probe,
        })
    }
    pub fn substituted(&self) -> bool {
        self.control.flow.lock().unwrap().substituted
    }
    pub fn probing(&self) -> bool {
        self.probe
    }
    pub fn may_advance(&self) -> bool {
        let f = self.control.flow.lock().unwrap();
        f.ended && !f.schedule.timer.fired
    }
    pub fn selected(&self) -> Option<(i64, i64)> {
        self.control.flow.lock().unwrap().selection
    }
    pub fn rewind(&self, seconds: u32) {
        self.control.flow.lock().unwrap().rewind = seconds;
    }
    pub fn set_auto_finish(&self, enabled: bool) {
        self.control.flow.lock().unwrap().auto_finish = enabled;
    }
    pub fn set_speed(&self, percent: u32) {
        self.control.flow.lock().unwrap().percent = percent;
        self.control.wake();
    }
    pub fn control(&self, action: i32, at: i64) -> Result<()> {
        let mut flow = self.control.flow.lock().unwrap();
        if flow.ended || flow.error.is_some() {
            return Err("播放已结束");
        }
        flow.tick(Instant::now());
        match action {
            1 => {
                if !flow.paused {
                    flow.mark(Action::Pause);
                    flow.paused_at = (!flow.buffering).then(Instant::now);
                }
                flow.paused = true;
                flow.levels = output::Levels::default();
            }
            2 if flow.disconnected => {}
            2 => flow.resume(),
            3 if (0..self.duration).contains(&at) => flow.manual(at),
            _ => return Err("播放操作无效"),
        }
        self.control.wake();
        Ok(())
    }
    pub fn status(&self) -> Result<Status> {
        self.snapshot().map(|(status, _)| status)
    }
    pub fn snapshot(&self) -> Result<(Status, u64)> {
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
        let levels = if state == 2 && !f.disconnected && !f.stop && f.seek.is_none() {
            f.levels.history
        } else {
            0
        };
        Ok((
            Status {
                state,
                position: f.position,
                duration: self.duration,
                audible: f.audible,
            },
            levels,
        ))
    }
    fn shutdown(&mut self, sessions: Option<&mut Sessions>) -> Result<()> {
        if let Some(Running {
            task,
            lane,
            online,
            done,
        }) = self.task.take()
        {
            {
                // Use the same order as Lane::enter to avoid a missed wake.
                let _occupied = lane.occupied.lock().unwrap();
                let mut f = self.control.flow.lock().unwrap();
                f.stop = true;
                f.clear_pcm();
                self.control.wake();
                lane.changed.notify_all();
            }
            // Local files must be closed before a removal on Windows. A
            // normal online shutdown usually finishes within this budget.
            if online
                && !self.substituted()
                && let Some(sessions) = sessions
                && done
                    .recv_timeout(Duration::from_millis(75))
                    .is_err_and(|e| e == std::sync::mpsc::RecvTimeoutError::Timeout)
            {
                sessions.finishing.push(task);
                return Ok(());
            }
            join(task)?;
        }
        Ok(())
    }
    pub fn stop(mut self, sessions: &mut Sessions) -> Result<()> {
        self.shutdown(Some(sessions))
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.shutdown(None);
    }
}

#[derive(Clone)]
struct Connection {
    mode: PlaybackMode,
    rt: Handle,
    session: Option<Account>,
    state: Arc<Control>,
}
impl Connection {
    /// Retry only immutable media GETs. Keep decoded audio flowing, release
    /// the session between attempts, and abandon the old range on seek/stop.
    fn media_get<T>(&self, fetch: impl AsyncFn(MediaReader<'_>) -> Result<T>) -> Result<T> {
        self.rt.block_on(self.read_media(fetch))
    }
    async fn read_media<T>(&self, fetch: impl AsyncFn(MediaReader<'_>) -> Result<T>) -> Result<T> {
        let media = self.session.as_ref().ok_or("当前为离线模式")?;
        let started = Instant::now();
        let mut delays = [8, 26, 64].into_iter();
        let mut first = true;
        loop {
            self.state.check()?;
            let check = || self.state.check();
            let mut reader = MediaReader::interruptible(media, &check);
            if first {
                // Leave time for a replacement request within the five-second
                // buffer. Subsequent attempts allow the normal site timeout.
                reader = reader.with_idle_timeout(Duration::from_secs(3));
                first = false;
            }
            let result = fetch(reader).await;
            let Err(error) = result else {
                return result;
            };
            if !audnext_site::media::retryable(error)
                || started.elapsed() >= Duration::from_secs(18)
            {
                return Err(error);
            }
            let Some(steps) = delays.next() else {
                return Err(error);
            };
            for _ in 0..steps {
                self.state.check()?;
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        }
    }
    fn command<T>(&self, f: impl AsyncFnOnce(MediaReader<'_>) -> Result<T>) -> Result<T> {
        let session = self.session.as_ref().ok_or(INVALID)?;
        self.rt.block_on(f(MediaReader::new(session)))
    }
    fn call<T>(&self, f: impl AsyncFnOnce(&mut Session) -> Result<T>) -> Result<T> {
        self.rt.block_on(async {
            let mut s = self.session.as_ref().ok_or("当前为离线模式")?.lock().await;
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
fn play(
    c: Connection,
    edition: Edition,
    at: i64,
    probe: bool,
    log: Log,
    local: Option<Box<crate::downloads::Copy>>,
) -> Result<()> {
    let output = output::Output::open(&c.state, probe)?;
    // Reserve once before decoding. Growing and moving the queue while
    // holding the audio callback's lock can cause audible dropouts.
    let source = VecDeque::with_capacity(decode::capacity(output.rate, c.session.is_some()));
    c.state.flow.lock().unwrap().source = source;
    let _stage = tempo::Stage::start(&c.state, output.rate)?;
    let timeline = album::timeline(&edition.layout)?;
    let meter = crate::progress::daily::Meter::new(&log, edition.item, output.rate);
    // Never swap sources after the online journal has begun. Quota,
    // authentication, TLS, and changed versions are terminal for this request.
    let online = if c.session.is_some() {
        let pending = if at < 0 {
            log.pending_start(edition.item, &timeline)?
        } else {
            None
        };
        let start = if at >= 0 {
            Some(point(timeline.position(at)))
        } else {
            pending.map(|(p, _)| {
                if p.book_ms == edition.layout.duration_ms {
                    point(timeline.position(0))
                } else {
                    p
                }
            })
        };
        let device = c.call(async |s| Ok(s.device_id()))?;
        let result = c.command(async |s| {
            s.create_playback_as(edition.item, edition.layout.media_version_id, start, c.mode)
                .await
        });
        match result {
            Ok(first) => Some((device, first, pending)),
            Err(e)
                if audnext_site::download::unavailable(e)
                    && local.is_some()
                    && c.call(async |s| Ok(s.is_active() && s.download_channel()))? =>
            {
                c.state.flow.lock().unwrap().substituted = true;
                None
            }
            Err(e) => return Err(e),
        }
    } else {
        None
    };
    if online.is_none() {
        let copy = local.ok_or(INVALID)?;
        copy.check()?;
        let lease = copy.lease.as_ref().filter(|_| copy.sync_allowed());
        let journal = lease
            .map(|v| Journal::offline(log, v, &timeline, output.rate))
            .transpose()?;
        let pos = if at >= 0 {
            at
        } else if copy.position >= 0 {
            copy.position
        } else {
            lease.map_or(0, |v| v.start_position.book_ms)
        };
        let pos = if pos >= edition.layout.duration_ms {
            0
        } else {
            pos
        };
        let mut engine = Engine {
            meter,
            c: c.clone(),
            id: Uuid::nil(),
            branch: Uuid::nil(),
            device: Uuid::nil(),
            journal,
            local: Some(copy),
            edition,
            timeline,
            rate: output.rate,
            renew: Instant::now(),
        };
        engine.initialize(pos, at < 0);
        let result = engine.local_loop(pos);
        drop(output);
        engine.finish(result.is_ok())?;
        return result;
    }
    let (device, first, pending_resume) = online.ok_or(INVALID)?;
    drop(local);
    let id = first.session.session_id;
    if id.is_nil() || first.session.device_id != device || first.session.item_id != edition.item {
        return Err(INVALID);
    }
    // The server may have advanced while a retry was waiting. A stale
    // override must not silently replace another device's confirmed position.
    let open = || {
        if let Some((_, base)) = pending_resume
            && base != first.session.initial_base_revision
            && log.pending_start(edition.item, &timeline)?.is_some()
        {
            return Err("站点进度已变化，请先在「我的收听 → 进度同步」同步并核对");
        }
        Journal::open(log, &first.session, &timeline, output.rate)
    };
    let journal = match open() {
        Ok(j) => j,
        Err(e) => {
            let _ = c.command(async |s| s.close_playback(id).await);
            return Err(e);
        }
    };
    let mut engine = Engine {
        meter,
        branch: first.session.branch_id,
        journal: Some(journal),
        local: None,
        c: c.clone(),
        id,
        device,
        edition,
        timeline,
        rate: output.rate,
        renew: Instant::now(),
    };
    engine.initialize(first.position.book_ms, at < 0);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| engine.run(first)))
        .unwrap_or(Err(DECODE));
    drop(output);
    let recorded = engine.finish(result.is_ok());
    c.command(async |s| s.close_playback(id).await)
        .map_err(|_| CLOSE_FAILED)?;
    recorded?;
    result
}

struct Engine {
    meter: crate::progress::daily::Meter,
    branch: Uuid,
    journal: Option<Journal>,
    local: Option<Box<crate::downloads::Copy>>,
    c: Connection,
    id: Uuid,
    device: Uuid,
    edition: Edition,
    timeline: Timeline,
    rate: u32,
    renew: Instant,
}

impl Engine {
    fn initialize(&self, pos: i64, automatic: bool) {
        let mut f = self.c.state.flow.lock().unwrap();
        if f.seek.is_none() && !f.stop {
            if let Some(j) = &self.journal
                && j.last_ms() != pos
            {
                f.mark(Action::Seek(pos));
            }
            f.locate(pos, automatic);
        }
    }

    // Don't open a new track at a timed stop. A resumed chapter may have
    // its own intro, or the user may seek elsewhere before pressing Play.
    fn take_seek(&mut self) -> Result<Option<i64>> {
        loop {
            {
                let mut f = self.c.state.flow.lock().unwrap();
                if f.stop {
                    return Err(INTERRUPTED);
                }
                if f.seek.is_none() {
                    return Ok(None);
                }
                // Keep a timer stop at the end of a selection resumable.
                // Completing here would also discard the remaining queue.
                if !f.paused {
                    f.source_error = None;
                    return Ok(f.seek.take());
                }
            }
            self.record()?;
            self.check_lease()?;
            let f = self.c.state.flow.lock().unwrap();
            if f.paused && f.seek.is_some() {
                self.wait_for_output(f);
            }
        }
    }
    fn finish(&mut self, natural: bool) -> Result<()> {
        {
            let mut flow = self.c.state.flow.lock().unwrap();
            let whole = natural
                && !flow.stop
                && !flow.paused
                && !flow.schedule.timer.fired
                && flow.selection.is_none()
                && flow.seek.is_none()
                && flow.rendered > 0;
            if whole {
                // The final renderer timestamp can round down by a fraction of
                // a sample. Only a successfully drained whole book reaches EOF.
                flow.position = self.edition.layout.duration_ms;
            }
            let action = if whole && flow.auto_finish {
                Action::Complete
            } else {
                Action::Stop
            };
            flow.mark(action);
        }
        self.record()
    }
    fn record(&mut self) -> Result<()> {
        loop {
            let next = {
                let mut flow = self.c.state.flow.lock().unwrap();
                if flow.rendered.saturating_sub(flow.last_mark) >= u64::from(self.rate) * 10 {
                    flow.mark(Action::Checkpoint);
                }
                flow.marks.pop_front()
            };
            let Some(m) = next else {
                return Ok(());
            };
            self.meter.record(m.rendered);
            if let Some(copy) = &self.local {
                if !copy.sync_allowed() {
                    self.journal = None;
                }
                if self.c.state.flow.lock().unwrap().rendered > 0
                    || matches!(m.action, Action::Seek(_))
                {
                    copy.bookmark(if let Action::Seek(dest) = m.action {
                        dest
                    } else {
                        m.at
                    })?;
                }
            }
            if let Some(j) = self.journal.as_mut() {
                j.mark(&self.timeline, m)?;
            }
        }
    }
    fn bind(&mut self, lease: &Lease) -> Result<()> {
        if lease.session_id != self.id
            || lease.branch_id != self.branch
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
        self.record()?;
        self.c.state.check()?;
        self.check_lease()
    }
    fn check_lease(&mut self) -> Result<()> {
        if let Some(copy) = &self.local {
            return copy.check();
        }
        if Instant::now() >= self.renew {
            let lease = self.c.command(async |s| s.renew(self.id).await)?;
            self.bind(&lease)?;
        }
        Ok(())
    }
    // Full queue, pending paused seek, or end-of-track drain. Do not miss
    // a mark arriving between record() and taking the lock. Even when no
    // samples are consumed we still check the licence and renew on time.
    fn wait_for_output(&self, f: MutexGuard<'_, Flow>) {
        if f.stop || !f.marks.is_empty() || f.source_error.is_some() && f.seek.is_none() {
            return;
        }
        let mut timeout = Duration::from_secs(1);
        if self.local.is_none() {
            timeout = timeout.min(self.renew.saturating_duration_since(Instant::now()));
        }
        drop(self.c.state.decoder_ready.wait_timeout(f, timeout).unwrap());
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

    fn drain(&mut self, end: i64) -> Result<()> {
        self.c.state.flow.lock().unwrap().draining = true;
        self.c.state.tempo_ready.notify_one();
        loop {
            self.check()?;
            {
                let mut f = self.c.state.flow.lock().unwrap();
                if f.stop || f.seek.is_some() {
                    return Err(INTERRUPTED);
                }
                if f.queue.is_empty() && f.source.is_empty() && !f.stretching {
                    if f.crossing(end) {
                        return Err(INTERRUPTED);
                    }
                    f.draining = false;
                    break;
                }
                self.wait_for_output(f);
            }
        }
        if end == self.edition.layout.duration_ms {
            self.wait(Duration::from_millis(100))?;
        }

        Ok(())
    }

    fn reached_limit(&self, at: i64) -> bool {
        at >= self.edition.layout.duration_ms
            || self
                .c
                .state
                .flow
                .lock()
                .unwrap()
                .selection
                .is_some_and(|(_, end)| at >= end)
    }

    fn local_loop(&mut self, mut at: i64) -> Result<()> {
        loop {
            let result = self.local_track(at);
            let seek = self.take_seek()?;
            if let Some(dest) = seek {
                if self.reached_limit(dest) {
                    return Ok(());
                }
                at = dest;
                continue;
            }
            let end = result?;
            if end >= self.edition.layout.duration_ms {
                return Ok(());
            }
            at = end;
        }
    }

    fn local_track(&mut self, at: i64) -> Result<i64> {
        self.check()?;
        let tracks = &self.edition.layout.tracks;
        let n = tracks
            .partition_point(|t| t.offset_ms <= at)
            .checked_sub(1)
            .ok_or(INVALID)?;
        let track = &tracks[n];
        let end = track.offset_ms + track.duration_ms;
        let offset = at - track.offset_ms;
        let copy = self.local.as_ref().ok_or(INVALID)?;
        let state = self.c.state.clone();
        let file = copy.open(
            n,
            || self.c.state.check(),
            move || {
                state.media_error(crate::downloads::CORRUPT);
            },
        )?;
        let mime = copy.manifest.files[n].content_type.clone();
        self.c.state.flow.lock().unwrap().enter(at, Route::Local);
        self.decode_source(file, Some(&mime), decode::Start::Track(offset), at, end)?;
        if end == self.edition.layout.duration_ms
            || self.c.state.flow.lock().unwrap().timed_boundary(end)
        {
            self.drain(end)?;
        }
        Ok(end)
    }

    fn run(&mut self, mut receipt: Playback) -> Result<()> {
        let mut recovery = None;
        loop {
            let result = self.window(&mut receipt, &mut recovery);
            let seek = self.take_seek()?;
            let next = if let Some(at) = seek {
                if self.reached_limit(at) {
                    return Ok(());
                }
                at
            } else {
                match result {
                    Ok(end) if self.reached_limit(end) => return Ok(()),
                    Ok(end) => end,
                    Err(e) => return Err(e),
                }
            };
            let position = point(self.timeline.position(next));
            let previous =
                (seek.is_none() && receipt.session.track_selection).then_some(receipt.target_id);
            if recovery != Some(position.track_id) || !receipt.session.track_selection {
                recovery = None;
            }
            let selected = self.c.command(async |s| {
                s.select(self.id, position, recovery.is_some(), previous)
                    .await
            });
            // A foreground seek can race a conditional prefetch. A stale
            // receipt must never drop the pending seek, retry it as a normal
            // selection after window() observes the interruption.
            if matches!(selected, Err(audnext_site::media::TARGET_CHANGED))
                && self.c.state.flow.lock().unwrap().seek.is_some()
            {
                continue;
            }
            receipt = selected?;
            if receipt.position != position {
                return Err(INVALID);
            }
        }
    }

    fn window(&mut self, receipt: &mut Playback, recovery: &mut Option<Uuid>) -> Result<i64> {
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
                        *receipt = self.c.media_get(async |s| s.ready(self.id, target).await)?;
                    }
                    _ => return Err("音频准备失败或等待超时"),
                }
            }
            let (media, end) = self.resource(receipt)?;
            let at = receipt.position.book_ms;
            let route = match media.kind.as_str() {
                "tracks" => Route::Original,
                _ if self.c.mode == PlaybackMode::DirectOnly => {
                    return Err("站点未提供原音直放资源，请检查播放设置");
                }
                "artifacts" => Route::Remux,
                "manifests" if recovery.is_some() => Route::Recovery,
                "manifests" => Route::Hls,
                _ => return Err(INVALID),
            };
            self.c.state.flow.lock().unwrap().enter(at, route);
            let result = self.decode(&media, at, end);
            self.check()?;
            if result == Err(DECODE) && self.c.mode == PlaybackMode::DirectOnly {
                return Err("无法解码这条原音，请在播放设置中改为自动或优先转码");
            }
            if result == Err(DECODE)
                && self.c.mode == PlaybackMode::Auto
                && recovery.is_none()
                && media.kind != "manifests"
                && receipt.session.track_selection
            {
                let start = {
                    // Retain audio already decoded (including the previous
                    // track's tail) and resume exactly after the last sample.
                    let f = self.c.state.flow.lock().unwrap();
                    f.buffer.until.max(f.position).max(at).min(end - 1)
                };
                let p = point(self.timeline.position(start));
                *receipt = self
                    .c
                    .command(async |s| s.select(self.id, p, true, None).await)?;
                if receipt.position.book_ms != start || receipt.position.track_id != p.track_id {
                    return Err(INVALID);
                }
                *recovery = Some(p.track_id);
                continue;
            }
            let complete = result?;
            // Only a completely read window can be replaced. The last seconds
            // of queued PCM can then play while the next target is prepared.
            if !receipt.session.track_selection
                || !complete
                || end == self.edition.layout.duration_ms
                || self.c.state.flow.lock().unwrap().timed_boundary(end)
            {
                self.drain(end)?;
            }
            return Ok(end);
        }
    }
}
