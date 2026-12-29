//! Durable, account-scoped progress. Events are produced outside the audio
//! callback, batched locally, and sent by a separate, serialized worker.
pub(crate) mod daily;
mod finish;
pub(crate) mod hearts;
mod journal;
mod store;
mod summary;
#[cfg(test)]
mod tests;
use audnext_site::{
    Result, Session,
    media::{Lease, MediaReader},
    sync,
};
pub(crate) use journal::{Action, Journal, Mark};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use store::{Branch, Store, parse};
use tokio::runtime::Handle;
use uuid::Uuid;

pub(crate) const DISK: &str = "无法读写本机收听记录";
const BAD: &str = "同步响应不符合当前账号或书目";
type Account = Arc<tokio::sync::Mutex<Session>>;

#[derive(Clone)]
pub(crate) struct Log {
    store: Store,
    tx: mpsc::Sender<Signal>,
    pub enabled: bool,
    pub completion_revision: Option<i64>,
}

impl Log {
    pub fn pending_start(
        &self,
        item: Uuid,
        layout: &crate::playback::Timeline,
    ) -> Result<Option<(audnext_site::media::Point, i64)>> {
        if !self.enabled {
            return Ok(None);
        }
        self.store.pending_start(item, layout)
    }
}

enum Signal {
    Wake,
    Tracks(Uuid, Uuid, Uuid),
    Skip(Uuid, mpsc::SyncSender<()>),
    Flush(mpsc::SyncSender<()>),
    Quit,
}
pub(crate) struct Service {
    closing: Arc<AtomicBool>,
    skip_updated: Arc<AtomicBool>,
    hearts: hearts::Hearts,
    pub log: Log,
    worker: Option<thread::JoinHandle<()>>,
    labels: Arc<Mutex<HashMap<Uuid, String>>>,
}

#[derive(Default, Clone, Copy)]
#[repr(C)]
pub(crate) struct Info {
    pub state: i32,
    pub speed: u32,
    pub local_ms: i64,
    pub remote_ms: i64,
    pub token: u64,
}

fn token(key: &str, snapshot: &str) -> u64 {
    let hash = store::hex(format!("{key}:{snapshot}").as_bytes());
    u64::from_str_radix(&hash[..16], 16).unwrap_or_default()
}

struct Worker {
    closing: Arc<AtomicBool>,
    skip_updated: Arc<AtomicBool>,
    hearts: hearts::Hearts,
    rt: Handle,
    session: Account,
    store: Store,
    labels: Arc<Mutex<HashMap<Uuid, String>>>,
    limit: Option<usize>,
}

impl Worker {
    fn run(mut self, rx: mpsc::Receiver<Signal>) {
        let mut favorites = None;
        self.pump();
        while !self.closing.load(Ordering::Acquire) {
            match rx.recv_timeout(Duration::from_secs(15)) {
                Ok(Signal::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Ok(Signal::Tracks(item, version, nonce)) => {
                    // The previous book has been invalidated by follow_tracks.
                    if let Some(task) = favorites.take() {
                        let _ = self.rt.block_on(task);
                    }
                    favorites = Some(self.fetch_tracks(item, version, nonce));
                }
                Ok(Signal::Skip(item, done)) => {
                    let _ = self.send_skip(item);
                    let _ = done.send(());
                }
                Ok(Signal::Flush(done)) => {
                    self.pump();
                    let _ = done.send(());
                }
                Ok(Signal::Wake) | Err(mpsc::RecvTimeoutError::Timeout) => self.pump(),
            }
        }
        // Finish any ongoing credential exchange before releasing the account.
        if let Some(task) = favorites {
            let _ = self.rt.block_on(task);
        }
    }

    fn call<T>(&self, f: impl AsyncFnOnce(&mut Session) -> Result<T>) -> Result<T> {
        self.rt.block_on(async {
            let mut s = self.session.lock().await;
            f(&mut s).await
        })
    }

    fn send_skip(&self, item: Uuid) -> Result<()> {
        let skips = crate::skip::Store(self.store.0.clone());
        self.rt
            .block_on(skips.reconcile(&MediaReader::new(&self.session), item))?;
        self.skip_updated.store(true, Ordering::Release);
        Ok(())
    }

    fn pump(&mut self) {
        let skips = crate::skip::Store(self.store.0.clone());
        if let Ok(items) = skips.pending() {
            for item in items {
                if self.closing.load(Ordering::Acquire) {
                    return;
                }
                match self.send_skip(item) {
                    Ok(()) => (),
                    Err(e) if audnext_site::download::unavailable(e) => break,
                    // A malformed response for one album must not starve the
                    // remaining edits or keep progress from going out.
                    Err(_) => continue,
                }
            }
        }
        let Ok(branches) = self.store.branches() else {
            return;
        };
        for b in branches {
            if self.closing.load(Ordering::Acquire) {
                return;
            }
            if let Err(e) = self.transfer(&b) {
                self.store.report(&b.key, e);
            }
        }
        self.upload_finishes();
        let notes = crate::notes::Store(self.store.0.clone());
        if let Ok(batch) = notes.pending(None) {
            for (item, id) in batch {
                if self.closing.load(Ordering::Acquire) {
                    return;
                }
                if let Err(e) = self.call(async |s| notes.send(s, item, id).await)
                    && (audnext_site::download::unavailable(e) || e == audnext_site::lan::PAUSED)
                {
                    break;
                }
            }
        }
    }

    fn transfer(&mut self, b: &Branch) -> Result<()> {
        if let Some(id) = b.conflict
            && !self.conflict(b, id)?
        {
            return Ok(());
        }
        for _ in 0..16 {
            if self.closing.load(Ordering::Acquire) {
                return Ok(());
            }
            let limit = if let Some(n) = self.limit {
                n
            } else {
                let n = self
                    .rt
                    .block_on(MediaReader::new(&self.session).sync_limit())?;
                self.limit = Some(n);
                n
            };
            let Some(batch) = self.store.batch(b, limit)? else {
                break;
            };
            // Authenticate each request under the account lock, then allow
            // audio reads and seeks to run throughout the network wait.
            let client = sync::BatchClient::new(&self.session);
            let saved = if batch.recovery {
                self.rt.block_on(client.receipt(batch.id))?
            } else {
                None
            };
            let receipt = if let Some(saved) = saved {
                saved
            } else {
                if self.closing.load(Ordering::Acquire) {
                    return Ok(());
                }
                if batch.expired {
                    return Err(sync::ARCHIVED);
                }
                if batch.recovery {
                    self.rt.block_on(client.verify_playable(batch.item))?;
                }
                if self.closing.load(Ordering::Acquire) {
                    return Ok(());
                }
                self.rt.block_on(client.submit(&batch.body))?
            };
            self.store.accept(&batch, &receipt)?;
            if receipt["outcome"] == "conflict_pending" {
                let id = receipt["conflict_id"]
                    .as_str()
                    .and_then(|v| v.parse().ok())
                    .ok_or(BAD)?;
                self.conflict(b, id)?;
                break;
            }
        }
        Ok(())
    }

    fn conflict(&self, b: &Branch, id: Uuid) -> Result<bool> {
        let client = sync::BatchClient::new(&self.session);
        let candidate = self.rt.block_on(client.conflict(id))?;
        if candidate["conflict_id"] != id.to_string()
            || candidate["branch_id"] != b.key
            || candidate["item_id"] != b.item.to_string()
            || candidate["current"]["item_id"] != b.item.to_string()
        {
            return Err(BAD);
        }
        if candidate["state"] == "resolved" {
            self.store.resolve(&b.key, &candidate["resolution"])?;
            return Ok(true);
        }
        if candidate["state"] != "pending" {
            return Err(BAD);
        }
        if let Some(request) = &b.decision {
            let data = parse(request)?;
            let key = data["id"]
                .as_str()
                .and_then(|k| k.parse().ok())
                .ok_or(DISK)?;
            let body = &data["body"];
            if body["expected_revision"] != candidate["current"]["revision"]
                || body["expected_media_version_id"] != candidate["current_media_version_id"]
            {
                self.store.reset_choice(&b.key)?;
                self.store.candidate(&b.key, &candidate)?;
                return Err(store::STALE);
            }
            let result = self.rt.block_on(client.resolve(id, &body.to_string(), key));
            match result {
                Ok(response)
                    if response["conflict_id"] == id.to_string()
                        && response["choice"] == body["choice"] =>
                {
                    self.store.resolve(&b.key, &response)?;
                    return Ok(true);
                }
                Ok(_) => return Err(BAD),
                Err(sync::CHANGED | "专辑版本已更新，请重新打开详情") => {
                    self.store.reset_choice(&b.key)?;
                    return Err(store::STALE);
                }
                Err(e) => return Err(e),
            }
        }
        if !self.labels.lock().unwrap().contains_key(&b.item)
            && let Ok(title) = self.call(async |s| s.album(b.item).await.map(|a| a.title))
        {
            self.labels.lock().unwrap().insert(b.item, title);
        }
        self.store.candidate(&b.key, &candidate)?;
        Ok(false)
    }
}

impl Service {
    pub fn new(rt: Handle, session: Account, dir: &std::path::Path) -> Result<Self> {
        let identity = rt.block_on(async {
            let s = session.lock().await;
            let (origin, user, device) = s.identity();
            (origin.to_owned(), user, device)
        });
        let store = Store::open(dir, (&identity.0, identity.1, identity.2))?;
        let (tx, rx) = mpsc::channel();
        let labels = Arc::new(Mutex::new(HashMap::new()));
        let closing = Arc::new(AtomicBool::new(false));
        let skip_updated = Arc::new(AtomicBool::new(false));
        let hearts = hearts::Hearts::default();
        let worker = Worker {
            hearts: hearts.clone(),
            closing: closing.clone(),
            skip_updated: skip_updated.clone(),
            rt,
            session,
            store: store.clone(),
            labels: labels.clone(),
            limit: None,
        };
        let thread = thread::Builder::new()
            .name("audnext-progress".into())
            .spawn(move || worker.run(rx))
            .map_err(|_| DISK)?;
        Ok(Self {
            closing,
            skip_updated,
            hearts,
            log: Log {
                store,
                tx,
                enabled: true,
                completion_revision: None,
            },
            worker: Some(thread),
            labels,
        })
    }

    pub fn offline(dir: &std::path::Path, key: &str) -> Result<Self> {
        let (tx, _rx) = mpsc::channel();
        Ok(Self {
            closing: Arc::new(AtomicBool::new(false)),
            skip_updated: Arc::new(AtomicBool::new(false)),
            hearts: Default::default(),
            log: Log {
                store: Store::open_key(dir, key)?,
                tx,
                enabled: true,
                completion_revision: None,
            },
            worker: None,
            labels: Arc::new(Mutex::new(HashMap::new())),
        })
    }
    pub fn take_skip_update(&self) -> bool {
        self.skip_updated.swap(false, Ordering::AcqRel)
    }
    pub fn database(&self) -> Arc<Mutex<rusqlite::Connection>> {
        self.log.store.0.clone()
    }
    pub fn speed(&self) -> u32 {
        self.log
            .store
            .speed()
            .ok()
            .filter(|v| crate::audio::tempo::valid(*v))
            .unwrap_or(100)
    }
    pub fn set_speed(&self, speed: u32) -> Result<()> {
        self.log.store.set_speed(speed)
    }

    // Keep fast confirmations and revision conflicts visible to the editor.
    // A slow PUT continues with its saved request key on the same worker.
    pub fn sync_skip(&self, item: Uuid) {
        let (tx, rx) = mpsc::sync_channel(1);
        if self.worker.is_some() && self.log.tx.send(Signal::Skip(item, tx)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_millis(100));
        }
    }

    pub fn flush(&self) {
        if self.worker.is_none() {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        if self.log.tx.send(Signal::Flush(tx)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(2));
        }
    }

    pub fn info(&self, item: Option<Uuid>) -> Result<(Info, String)> {
        let mut info = Info {
            speed: self.speed(),
            local_ms: -1,
            remote_ms: -1,
            ..Info::default()
        };
        if self.worker.is_none() {
            return Ok((info, "离线收听 · 进度保存在本机".into()));
        }
        let db = self.log.store.0.lock().unwrap();
        let filter = item.map(|v| v.to_string());
        let mut q=db.prepare("SELECT branch,item,mode,error,blocked,conflict,candidate,decision,
            EXISTS(SELECT 1 FROM events WHERE events.branch=b.branch) AS pending
            FROM branches b WHERE (?1 IS NULL OR item=?1) ORDER BY (conflict IS NOT NULL) DESC,pending DESC,rowid DESC").map_err(|_|DISK)?;
        let mut rows = q.query([filter]).map_err(|_| DISK)?;
        let Some(r) = rows.next().map_err(|_| DISK)? else {
            return Ok((info, "进度同步已开启".into()));
        };
        let key: String = r.get(0).map_err(|_| DISK)?;
        let id: String = r.get(1).map_err(|_| DISK)?;
        let error: Option<String> = r.get(3).map_err(|_| DISK)?;
        let conflict: Option<String> = r.get(5).map_err(|_| DISK)?;
        let pending: bool = r.get(8).map_err(|_| DISK)?;
        let snapshot: Option<String> = r.get(6).map_err(|_| DISK)?;
        let decision: Option<String> = r.get(7).map_err(|_| DISK)?;
        if conflict.is_some()
            && (error.is_none() || error.as_deref() == Some(store::STALE))
            && decision.is_none()
            && let Some(snapshot) = snapshot
        {
            let v = parse(&snapshot)?;
            if v["current_media_version_id"].is_null() {
                return Ok((
                    Info { state: 2, ..info },
                    "媒体版本暂不可用，等待重新确认".into(),
                ));
            }
            if v["branch_position"]["media_version_id"] != v["current_media_version_id"] {
                return Ok((
                    Info { state: 2, ..info },
                    "旧版进度待核对，请打开「我的收听 → 进度同步」".into(),
                ));
            }
            info.state = 3;
            info.token = token(&key, &snapshot);
            info.local_ms = v["branch_position"]["book_ms"].as_i64().ok_or(BAD)?;
            info.remote_ms = v["current"]["position"]["book_ms"].as_i64().unwrap_or(-1);
            let name = self
                .labels
                .lock()
                .unwrap()
                .get(&id.parse().map_err(|_| DISK)?)
                .cloned()
                .unwrap_or_else(|| "待确认专辑".into());
            return Ok((info, format!("进度冲突 · {name}")));
        }
        let message = if let Some(error) = error {
            info.state = 2;
            format!("进度已暂存 · {error}")
        } else if pending || conflict.is_some() {
            info.state = 1;
            "正在同步进度…".into()
        } else if r.get::<_, String>(2).map_err(|_| DISK)? == "history_only" {
            info.state = 4;
            "仅同步收听历史".into()
        } else {
            "进度已同步".into()
        };
        Ok((info, message))
    }

    pub fn action(&self, choice: i32, proof: u64) -> Result<()> {
        if self.worker.is_none() {
            return Err("请登录原账号同步进度");
        }
        if choice != 0 {
            let name = match choice {
                1 => "branch",
                2 => "current",
                _ => return Err(BAD),
            };
            let (branch, data) = self
                .log
                .store
                .branches()?
                .into_iter()
                .find_map(|b| {
                    let snap = b.snapshot?;
                    (token(&b.key, &snap) == proof).then_some((b.key, snap))
                })
                .ok_or(store::STALE)?;
            self.log.store.decision(&branch, &data, name)?;
        }
        self.log.tx.send(Signal::Wake).map_err(|_| DISK)
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        // Leave offline batches intact and skip already queued retry wakes.
        self.closing.store(true, Ordering::Release);
        let _ = self.log.tx.send(Signal::Quit);
        if let Some(task) = self.worker.take() {
            let _ = task.join();
        }
    }
}
