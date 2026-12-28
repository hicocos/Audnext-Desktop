//! One public-release monitor per process. It owns a dedicated runtime and
//! never queues work on the reader, playlist, or playback workers.
mod files;

use audnext_site::{
    Result,
    releases::{self, Kind, Package, Release},
};
use serde::{Deserialize, Serialize};
use std::{
    ffi::{CString, c_char},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::sync::{mpsc, watch};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const INTERVAL: i64 = 6 * 3600;
const LATER: i64 = 24 * 3600;
const CHANGED: &str = "发布内容已变化，请重新检查更新";
const SETTINGS: &str = "无法保存更新设置，请检查文件权限";

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}
fn recent(at: i64, t: i64, span: i64) -> bool {
    at > 0 && (0..span).contains(&t.saturating_sub(at))
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Cache {
    disabled: bool,
    attempted: i64,
    checked: i64,
    etag: String,
    release: Option<Release>,
    later_tag: String,
    later_at: i64,
}

impl Cache {
    fn read(root: &Path) -> Self {
        let path = root.join("state.json");
        if !path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 65536)
        {
            return Self::default();
        }
        let mut saved: Self = fs::read(path)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        if !saved.release.as_ref().is_some_and(Release::valid) {
            saved.release = None;
            saved.checked = 0;
            saved.etag.clear();
        }
        saved
    }

    fn write(&self, root: &Path) -> Result<()> {
        files::store(
            &root.join("state.json"),
            &serde_json::to_vec(self).map_err(|_| SETTINGS)?,
        )
        .map_err(|_| SETTINGS)
    }

    fn due(&self, t: i64) -> bool {
        !self.disabled && !recent(self.checked, t, INTERVAL) && !recent(self.attempted, t, INTERVAL)
    }

    fn available(&self) -> Option<&Release> {
        self.release.as_ref().filter(|r| r.newer_than(CURRENT))
    }

    fn remind(&self, t: i64) -> bool {
        !self.disabled
            && recent(self.checked, t, INTERVAL)
            && self
                .available()
                .is_some_and(|r| self.later_tag != r.tag || !recent(self.later_at, t, LATER))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
enum Phase {
    #[default]
    Idle,
    Checking,
    Downloading,
    Verifying,
    Ready,
}

fn default_kind() -> Kind {
    if cfg!(target_os = "macos") {
        Kind::Mac
    } else if cfg!(windows)
        && std::env::current_exe().is_ok_and(|p| p.with_file_name("Audnext.install").is_file())
    {
        Kind::Setup
    } else {
        Kind::Portable
    }
}

#[derive(Serialize, Clone)]
struct Snapshot {
    revision: u64,
    current: &'static str,
    automatic: bool,
    checked: i64,
    latest: String,
    notes: String,
    prompt: bool,
    kind: Kind,
    installed: bool,
    alternate: bool,
    size: u64,
    phase: Phase,
    percent: u64,
    error: String,
    // Only present once, in the response to a user-initiated, verified open.
    file: String,
    #[serde(skip)]
    opened: Option<Arc<fs::File>>,
}

impl Snapshot {
    fn new(kind: Kind) -> Self {
        Self {
            revision: 0,
            current: CURRENT.strip_suffix(".0").unwrap_or(CURRENT),
            automatic: true,
            checked: 0,
            latest: String::new(),
            notes: String::new(),
            prompt: false,
            kind,
            installed: kind == Kind::Setup,
            alternate: false,
            size: 0,
            phase: Phase::Idle,
            percent: 0,
            error: String::new(),
            file: String::new(),
            opened: None,
        }
    }

    fn alternative(&self) -> Option<Kind> {
        match self.kind {
            Kind::Portable => Some(Kind::Setup),
            Kind::Setup if !self.installed => Some(Kind::Portable),
            _ => None,
        }
    }
}

type Shared = Arc<Mutex<Snapshot>>;
struct Updates {
    root: PathBuf,
    cache: Cache,
    view: Snapshot,
    published: Shared,
    // A local cache or a 304 alone must never authorize an executable.
    live: bool,
}

impl Updates {
    fn publish(&mut self) {
        self.view.revision += 1;
        if let Ok(mut latest) = self.published.lock() {
            *latest = self.view.clone();
        }
        self.view.file.clear();
        self.view.opened = None;
    }

    fn save(&mut self) {
        if let Err(message) = self.cache.write(&self.root) {
            self.view.error = message.into();
        }
    }

    fn selected(&self) -> Option<&Package> {
        self.cache.available()?.package(self.view.kind)
    }

    fn refresh(&mut self) {
        let release = self.cache.available();
        self.view.automatic = !self.cache.disabled;
        self.view.checked = self.cache.checked;
        self.view.latest = release
            .map(|r| r.tag.trim_start_matches('v').to_string())
            .unwrap_or_default();
        self.view.notes = release.map(|r| r.notes.clone()).unwrap_or_default();
        self.view.alternate = self
            .view
            .alternative()
            .and_then(|k| release?.package(k))
            .is_some();
        self.view.percent = 0;
        self.view.size = self.selected().map_or(0, |p| p.size);
        // A cached file is only a candidate. It is fully rehashed before opening.
        self.view.phase = if self.selected().is_some_and(|p| {
            self.root
                .join(p.filename())
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() == p.size)
        }) {
            Phase::Ready
        } else {
            Phase::Idle
        };
    }

    async fn fetch(&mut self, automatic: bool) -> Result<()> {
        let tag = (automatic && self.cache.release.is_some() && self.cache.checked <= now())
            .then_some(self.cache.etag.as_str());
        if let Some((release, etag)) = releases::check(tag).await? {
            self.cache.release = Some(release);
            self.cache.etag = etag;
            self.live = true;
        }
        self.cache.checked = now();
        self.save();
        Ok(())
    }

    async fn check(&mut self, automatic: bool) {
        self.view.phase = Phase::Checking;
        self.view.prompt = false;
        self.view.error.clear();
        self.publish();
        if automatic {
            self.cache.attempted = now();
            self.save();
        }
        if let Err(message) = self.fetch(automatic).await {
            self.view.error = message.into();
        } else {
            self.view.prompt = automatic && self.cache.remind(now());
        }
        self.refresh();
        self.publish();
    }

    async fn confirm_source(&mut self, package: &Package) -> Result<()> {
        if !self.live || !recent(self.cache.checked, now(), INTERVAL) {
            self.fetch(false).await?;
        }
        if self.selected() != Some(package) {
            return Err(CHANGED);
        }
        Ok(())
    }

    async fn transfer(&mut self, package: &Package) -> Result<()> {
        self.confirm_source(package).await?;
        let root = self.root.clone();
        files::download(&root, package, |percent| {
            self.view.percent = percent;
            self.publish();
        })
        .await
    }

    async fn open(&mut self, package: &Package) -> Result<()> {
        self.confirm_source(package).await?;
        let (path, file) = files::verify(&self.root, package).inspect_err(|_| {
            let _ = fs::remove_file(self.root.join(package.filename()));
        })?;
        self.view.file = path.to_str().ok_or(files::DISK)?.into();
        self.view.opened = Some(Arc::new(file));
        Ok(())
    }

    async fn action(&mut self, command: Command, mut cancel: watch::Receiver<u64>) {
        // A queued click can refer to an older release or download. In that case
        // require a new click instead of ever launching a different artifact.
        if command.revision != self.view.revision {
            return;
        }
        self.view.error.clear();
        self.view.prompt = false;
        match command.operation {
            CHECK => return self.check(false).await,
            ENABLE | DISABLE => {
                self.cache.disabled = command.operation == DISABLE;
                self.save();
                if self.cache.due(now()) {
                    return self.check(true).await;
                }
            }
            SNOOZE => {
                if let Some(release) = self.cache.available() {
                    self.cache.later_tag = release.tag.clone();
                    self.cache.later_at = now();
                    self.save();
                }
            }
            SWITCH if self.view.alternate => {
                if let Some(kind) = self.view.alternative() {
                    self.view.kind = kind;
                }
            }
            DOWNLOAD | OPEN => {
                let Some(package) = self.selected().cloned() else {
                    return;
                };
                let open = command.operation == OPEN;
                if open != (self.view.phase == Phase::Ready) {
                    return;
                }
                self.view.phase = if open {
                    Phase::Verifying
                } else {
                    Phase::Downloading
                };
                self.view.percent = 0;
                self.publish();
                let result = if open {
                    self.open(&package).await
                } else {
                    tokio::select! {
                        biased;
                        _ = cancel.changed() => Ok(()),
                        result = self.transfer(&package) => result,
                    }
                };
                if let Err(message) = result {
                    self.view.error = message.into();
                }
            }
            _ => return,
        }
        self.refresh();
        self.publish();
    }

    async fn run(mut self, mut commands: mpsc::Receiver<Command>, cancel: watch::Receiver<u64>) {
        files::cleanup(&self.root, CURRENT);
        self.refresh();
        self.view.prompt = self.cache.remind(now());
        self.publish();
        loop {
            if self.cache.due(now()) {
                self.check(true).await;
            }
            tokio::select! {
                input = commands.recv() => {
                    let Some(cmd) = input else { break; };
                    let mut signal = cancel.clone();
                    signal.borrow_and_update();
                    self.action(cmd, signal).await;
                }
                _ = tokio::time::sleep(Duration::from_secs(60)), if !self.cache.disabled => {}
            }
        }
    }
}

const START: u32 = 0;
const CHECK: u32 = 1;
const ENABLE: u32 = 2;
const DISABLE: u32 = 3;
const SNOOZE: u32 = 4;
const DOWNLOAD: u32 = 5;
const CANCEL: u32 = 6;
const OPEN: u32 = 7;
const SWITCH: u32 = 8;
struct Command {
    operation: u32,
    revision: u64,
}
struct Service {
    view: Shared,
    commands: mpsc::Sender<Command>,
    cancel: watch::Sender<u64>,
}

static SERVICE: OnceLock<Service> = OnceLock::new();

fn service() -> Service {
    let (commands, rx) = mpsc::channel(8);
    let (cancel, signal) = watch::channel(0);
    let view = Arc::new(Mutex::new(Snapshot::new(Kind::Portable)));
    let published = view.clone();
    std::thread::spawn(move || {
        let ready = crate::reader::directory().ok().zip(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .ok(),
        );
        let Some((directory, runtime)) = ready else {
            if let Ok(mut current) = published.lock() {
                current.revision = 1;
                current.error = "更新服务暂不可用，请打开发布页".into();
            }
            return;
        };
        let root = directory.with_file_name("updates");
        let cache = Cache::read(&root);
        let updates = Updates {
            root,
            cache,
            view: Snapshot::new(default_kind()),
            published,
            live: false,
        };
        runtime.block_on(updates.run(rx, signal));
    });
    Service {
        view,
        commands,
        cancel,
    }
}

// The FFI endpoints only enqueue commands or copy an already-published
// immutable view. In particular they never enter a reader handle.
#[unsafe(no_mangle)]
extern "C" fn aud_update_command(operation: u32, revision: u64) -> i32 {
    let source = SERVICE.get_or_init(service);
    if operation == START {
        return 1;
    }
    if operation == CANCEL {
        source
            .cancel
            .send_modify(|counter| *counter = counter.wrapping_add(1));
        return 1;
    }
    i32::from(
        source
            .commands
            .try_send(Command {
                operation,
                revision,
            })
            .is_ok(),
    )
}

#[unsafe(no_mangle)]
extern "C" fn aud_update_snapshot(previous: u64) -> *mut c_char {
    let Some(service) = SERVICE.get() else {
        return std::ptr::null_mut();
    };
    let Ok(mut snapshot) = service.view.lock() else {
        return std::ptr::null_mut();
    };
    if previous == snapshot.revision || snapshot.revision == 0 {
        return std::ptr::null_mut();
    }
    let result = serde_json::to_vec(&*snapshot)
        .ok()
        .and_then(|json| CString::new(json).ok());
    snapshot.file.clear();
    result.map_or(std::ptr::null_mut(), CString::into_raw)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_update_snapshot_free(data: *mut c_char) {
    if !data.is_null() {
        drop(unsafe { CString::from_raw(data) });
        // The UI retains the snapshot until the shell has opened the file.
        // Don't release a newer file that has not yet reached the UI.
        if let Some(service) = SERVICE.get()
            && let Ok(mut snapshot) = service.view.lock()
            && snapshot.file.is_empty()
        {
            snapshot.opened = None;
        }
    }
}

#[cfg(test)]
mod tests;
