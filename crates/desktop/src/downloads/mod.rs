//! A single transfer queue per device profile. Download blocks use the
//! authenticated media reader so a slow response cannot starve playback.
mod activity;
mod meter;
pub(crate) mod network;
mod store;
pub(crate) mod tasks;
use audnext_site::{
    Book, Books, Result, Session,
    download::{self, Entry, Manifest},
    media::{Album, Lease, MediaReader},
};
use rusqlite::params;
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
pub(crate) use store::{
    Catalog, LocalCard, Status, active, file, owner, private_dir, size, title_order,
};
use store::{db, decode};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::runtime::Handle;
use uuid::Uuid;

pub(crate) const QUEUED: i32 = 1;
pub(crate) const RUNNING: i32 = 2;
pub(crate) const PAUSED: i32 = 3;
pub const READY: i32 = 4;
pub(crate) const FAILED: i32 = 5;
pub const DENIED: i32 = 6;
pub const EXPIRED: i32 = 7;
const NO_LOCAL: &str = "暂无可打开的本机下载，请先登录并下载专辑";
const INTERRUPTED: &str = "下载已暂停";
const DISK: &str = "无法读写下载目录，请检查权限与磁盘空间";
const CORRUPT: &str = "音频文件缺失或校验失败，请联网修复";
const BUSY: &str = "正在结束下载，请稍后重试";
pub type Account = Arc<tokio::sync::Mutex<Session>>;

pub(crate) fn now() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

const LOW_SPACE: &str = "本机剩余空间不足，请释放空间后继续下载";
fn ensure_space(dir: &Path, required: u64) -> Result<()> {
    if required > 0
        && fs4::available_space(dir)
            .is_ok_and(|bytes| bytes < required.saturating_add(8 * 1024 * 1024))
    {
        return Err(LOW_SPACE);
    }
    Ok(())
}

fn remaining(dir: &Path, files: &[Entry]) -> u64 {
    files
        .iter()
        .map(|entry| {
            let audio = dir.join(format!("{}.audio", entry.resource_id));
            let len = |p: &Path| {
                p.symlink_metadata()
                    .ok()
                    .filter(|m| m.is_file())
                    .map_or(0, |m| m.len())
            };
            if len(&audio) == entry.length_bytes {
                return 0;
            }
            let partial = len(&audio.with_extension("part"));
            if partial <= entry.length_bytes {
                entry.length_bytes - partial
            } else {
                entry.length_bytes
            }
        })
        .fold(0, u64::saturating_add)
}

fn verified(path: &Path, entry: &Entry, check: impl Fn() -> Result<()>) -> Result<File> {
    if path.is_symlink() {
        return Err(CORRUPT);
    }
    let mut f = File::open(path).map_err(|_| CORRUPT)?;
    let meta = f.metadata().map_err(|_| CORRUPT)?;
    if !meta.is_file() || meta.len() != entry.length_bytes {
        return Err(CORRUPT);
    }
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        check()?;
        let n = f.read(&mut buf).map_err(|_| DISK)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    let actual: String = hash
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if entry.sha256 != actual {
        return Err(CORRUPT);
    }
    f.rewind().map_err(|_| DISK)?;
    Ok(f)
}

#[derive(Clone)]
struct SiteLink {
    rt: Handle,
    account: Account,
}
impl SiteLink {
    fn call<T>(&self, action: impl AsyncFnOnce(&mut Session) -> Result<T>) -> Result<T> {
        self.rt.block_on(async {
            let mut session = self.account.lock().await;
            action(&mut session).await
        })
    }
    fn album(
        &self,
        id: Uuid,
        expected: Option<Uuid>,
        check: &(dyn Fn() -> Result<()> + Sync),
    ) -> Result<Album> {
        let reader = MediaReader::interruptible(&self.account, check);
        self.rt.block_on(async {
            let book = reader.album(id).await?;
            if !reader.wait_allowed(&book).await? {
                return Err(download::DENIED);
            }
            if expected.is_some() && book.media_version_id != expected {
                return Err(download::CHANGED);
            }
            Ok(book)
        })
    }
    async fn manifest(reader: &MediaReader<'_>, book: &Album) -> Result<Manifest> {
        let version = book.media_version_id.ok_or(download::DENIED)?;
        let manifest = reader.download_manifest(book.item_id, version).await?;
        manifest.validate(
            book.item_id,
            book.timeline.as_ref().ok_or(download::INVALID)?,
        )?;
        manifest.expires(now())?;
        Ok(manifest)
    }
    fn prepare(&self, id: Uuid, version: Uuid) -> Result<Lease> {
        let reader = MediaReader::new(&self.account);
        self.rt.block_on(async {
            let lease = reader.create_playback(id, version, None).await?.session;
            reader.close_playback(lease.session_id).await?;
            Ok(lease)
        })
    }
}

#[derive(Default)]
struct Active {
    item: std::sync::Mutex<Option<Uuid>>,
    released: std::sync::Condvar,
}

struct Transfer {
    meter: Arc<meter::Meter>,
    network: Arc<network::Gate>,
    catalog: Catalog,
    link: SiteLink,
    closing: Arc<AtomicBool>,
    current: Arc<Active>,
}

// Target two seconds of useful progress per committed range. Include request
// latency and retries. A tiny final remainder must not bias the next track.
fn next_block(bytes: u64, elapsed: Duration) -> u64 {
    let ms = elapsed.as_millis().clamp(1, 300_000) as u64;
    (bytes * 2000 / ms)
        .clamp(32 * 1024, download::BLOCK)
        .next_multiple_of(4096)
}

impl Transfer {
    fn check(&self, item: Uuid) -> Result<()> {
        self.network.check()?;
        if self.closing.load(Ordering::Acquire) || self.catalog.get(item)?.0.state != RUNNING {
            return Err(INTERRUPTED);
        }
        Ok(())
    }

    fn run(&self, rx: mpsc::Receiver<()>) {
        while rx.recv().is_ok() && !self.closing.load(Ordering::Acquire) {
            while let Ok(Some(id)) = self.catalog.next() {
                if self.closing.load(Ordering::Acquire) || self.network.reason().is_some() {
                    break;
                }
                *self.current.item.lock().unwrap() = Some(id);
                if self.catalog.step(id, QUEUED, RUNNING, "").is_ok()
                    && let Err(e) = self.transfer(id)
                {
                    // Return a waiting transfer to its original queue position.
                    // A simultaneous explicit pause has already changed state
                    // and cannot be undone by this conditional update.
                    let state = if e == network::WAITING
                        || (download::unavailable(e) && self.network.reason().is_some())
                    {
                        QUEUED
                    } else if e == INTERRUPTED {
                        PAUSED
                    } else if download::denied(e) {
                        DENIED
                    } else {
                        FAILED
                    };
                    let message = if state == QUEUED { "" } else { e };
                    let _ = self.catalog.step(id, RUNNING, state, message);
                }
                self.meter.clear();
                *self.current.item.lock().unwrap() = None;
                self.current.released.notify_all();
            }
        }
    }

    fn chunk(
        &self,
        id: Uuid,
        version: Uuid,
        entry: &Entry,
        offset: u64,
        block: u64,
    ) -> Result<Vec<u8>> {
        // Retry only a read of this exact byte range, outside the session lock.
        for delay in [5, 15, 0] {
            self.check(id)?;
            let live = || self.check(id);
            let media = MediaReader::interruptible(&self.link.account, &live)
                .with_idle_timeout(Duration::from_secs(8));
            match self
                .link
                .rt
                .block_on(media.download_chunk(version, entry, offset, block))
            {
                Err(e) if delay > 0 && audnext_site::media::retryable(e) => {
                    let _ = self
                        .catalog
                        .step(id, RUNNING, RUNNING, "连接中断，正在重试");
                    for _ in 0..delay {
                        self.check(id)?;
                        thread::sleep(Duration::from_millis(100));
                    }
                    self.check(id)?;
                }
                result => return result,
            }
        }
        Err(INTERRUPTED)
    }
    fn transfer(&self, id: Uuid) -> Result<()> {
        let expected = self.catalog.version(id)?;
        let planned = self.catalog.planned(id)?;
        let live = || self.check(id);
        let reader = MediaReader::interruptible(&self.link.account, &live);
        let book = self.link.album(
            id,
            (!planned || !expected.is_nil()).then_some(expected),
            &live,
        )?;
        self.check(id)?;
        let version = book
            .media_version_id
            .filter(|v| !v.is_nil())
            .ok_or(download::INVALID)?;
        if planned {
            let art = book
                .cover
                .as_ref()
                .filter(|c| c.media_version_id == version)
                .and_then(|c| {
                    self.network.check().ok()?;
                    self.link.rt.block_on(reader.cover(c, true)).ok()
                })
                .and_then(|bytes| crate::album::png(bytes, 480).ok());
            self.check(id)?;
            self.catalog.resolve(&book, version, art.as_deref())?;
        }
        self.check(id)?;
        let manifest = self.link.rt.block_on(SiteLink::manifest(&reader, &book))?;
        self.check(id)?;
        let layout = book.timeline.as_ref().ok_or(download::INVALID)?;
        crate::album::timeline(layout)?;
        let total = manifest.validate(id, layout)?;
        if self
            .catalog
            .manifest(id)?
            .is_some_and(|v| !v.compatible(&manifest))
        {
            return Err(download::CHANGED);
        }
        let checked = now();
        let expiry = manifest.expires(checked)?;
        self.catalog.save_manifest(id, &manifest, total, checked)?;
        let dir = self.catalog.root.join(version.to_string());
        private_dir(&dir)?;
        let missing = remaining(&dir, &manifest.files);
        ensure_space(&dir, missing)?;
        self.meter.begin(id, missing);
        let mut saved = 0u64;
        let mut block = 128 * 1024;
        for (i, entry) in manifest.files.iter().enumerate() {
            self.check(id)?;
            if now() >= expiry {
                return Err(download::EXPIRED);
            }
            let target = dir.join(format!("{}.audio", entry.resource_id));
            if target.exists() {
                match verified(&target, entry, || self.check(id)) {
                    Ok(_) => {
                        saved += entry.length_bytes;
                        self.catalog.progress(id, saved, i + 1)?;
                        continue;
                    }
                    Err(CORRUPT) => fs::remove_file(&target).map_err(|_| DISK)?,
                    Err(e) => return Err(e),
                }
            }
            let partial = target.with_extension("part");
            let mut f = file(&partial)?;
            let mut offset = f.seek(SeekFrom::End(0)).map_err(|_| DISK)?;
            if offset > entry.length_bytes {
                f.set_len(0).map_err(|_| DISK)?;
                f.rewind().map_err(|_| DISK)?;
                offset = 0;
            }
            self.catalog.progress(id, saved + offset, i)?;
            ensure_space(&dir, entry.length_bytes - offset)?;
            while offset < entry.length_bytes {
                self.check(id)?;
                if now() >= expiry {
                    return Err(download::EXPIRED);
                }
                let start = Instant::now();
                let data = self.chunk(id, version, entry, offset, block)?;
                self.check(id)?;
                if now() >= expiry {
                    return Err(download::EXPIRED);
                }
                if data.len() as u64 == block {
                    block = next_block(block, start.elapsed());
                }
                f.write_all(&data).map_err(|e| {
                    if e.kind() == std::io::ErrorKind::StorageFull {
                        LOW_SPACE
                    } else {
                        DISK
                    }
                })?;
                self.meter.record(start, data.len());
                offset += data.len() as u64;
                self.catalog.progress(id, saved + offset, i)?;
            }
            f.sync_all().map_err(|_| DISK)?;
            drop(f);
            if let Err(e) = verified(&partial, entry, || self.check(id)) {
                if e == CORRUPT {
                    fs::remove_file(&partial).map_err(|_| DISK)?;
                    self.catalog.progress(id, saved, i)?;
                }
                return Err(e);
            }
            fs::rename(&partial, &target).map_err(|_| DISK)?;
            saved += entry.length_bytes;
            self.catalog.progress(id, saved, i + 1)?;
        }
        self.check(id)?;
        // Like Android, a failed optional online progress reservation must
        // not throw away already verified, independently licensed tracks.
        let lease = match self.link.prepare(id, version) {
            Ok(lease) => Some(lease),
            Err(e) if download::denied(e) => return Err(e),
            Err(_) => None,
        };
        if !self.link.call(async |s| Ok(s.is_active()))? {
            return Err(download::DENIED);
        }
        self.catalog.ready(id, lease.as_ref())
    }
}

pub(crate) struct Snapshot {
    pub status: Status,
    pub message: String,
    pub heading: String,
    pub caption: String,
}

pub(crate) struct Manager {
    meter: Arc<meter::Meter>,
    pub network: Arc<network::Gate>,
    pub catalog: Catalog,
    pub enabled: bool,
    link: Option<SiteLink>,
    current: Arc<Active>,
    closing: Arc<AtomicBool>,
    tx: mpsc::Sender<()>,
    task: Option<thread::JoinHandle<()>>,
}

impl Manager {
    pub fn new(catalog: Catalog, online: Option<(Handle, Account)>) -> Result<Self> {
        let link = online.map(|(rt, account)| SiteLink { rt, account });
        let enabled = if let Some(site) = &link {
            let open = site.call(async |s| Ok(s.download_channel()))?;
            if !open {
                catalog.disable_channel()?;
            }
            open
        } else {
            false
        };
        let closing = Arc::new(AtomicBool::new(false));
        let meter = Arc::new(meter::Meter::default());
        let current = Arc::new(Active::default());
        let (tx, rx) = mpsc::channel();
        let network = network::Gate::new(tx.clone());
        let task = if let Some(link) = link.clone() {
            let t = Transfer {
                meter: meter.clone(),
                network: network.clone(),
                catalog: catalog.clone(),
                link,
                current: current.clone(),
                closing: closing.clone(),
            };
            Some(
                thread::Builder::new()
                    .name("audnext-download".into())
                    .spawn(move || t.run(rx))
                    .map_err(|_| DISK)?,
            )
        } else {
            None
        };
        Ok(Self {
            meter,
            network,
            catalog,
            enabled,
            link,
            current,
            closing,
            tx,
            task,
        })
    }
    pub fn overview(&self) -> Result<(Status, String)> {
        let waiting = self.network.reason();
        let (value, mut text) = self.catalog.overview(waiting)?;
        if waiting.is_none()
            && value.pending > 0
            && let Some((_, rate)) = self.meter.description()
        {
            text.push_str(&format!("  ·  {rate}"));
        }
        Ok((value, text))
    }
    pub fn status(&self, selection: Option<&Selected>) -> Result<Snapshot> {
        let Some(selected) = selection else {
            let (status, message) = self.overview()?;
            return Ok(Snapshot {
                status,
                message,
                heading: String::new(),
                caption: String::new(),
            });
        };
        let (mut s, message) = self.catalog.get(selected.album.item_id)?;
        s.pending = self.catalog.active_jobs()?;
        s.local = i32::from(selected.local);
        s.allowed = i32::from(selected.allowed && self.enabled);
        if s.state != 0 && !selected.local && {
            let version = self.catalog.version(selected.album.item_id)?;
            !version.is_nil() && Some(version) != selected.album.media_version_id
        } {
            s.allowed = 0;
            return Ok(Snapshot {
                status: s,
                message: "已保存其他音频版本，可在「本机下载」中查看".into(),
                heading: "已保存其他版本".into(),
                caption: "请在本机下载中查看".into(),
            });
        }
        let note = if s.state == READY {
            store::ready_album(s, &message)
        } else {
            self.task_label(selected.album.item_id, s, &message)
        };
        // Reserve one line for the source or transfer state and a second
        // for the licence, rate or next step. The full message is a tooltip.
        let (heading, caption) = match s.state {
            0 if s.allowed != 0 => ("离线收听".into(), "下载整本，断网后也能播放".into()),
            0 => ("离线收听".into(), "此专辑暂不可下载".into()),
            READY => {
                let source = if s.local == 0 {
                    "已下载"
                } else if self.link.is_none() {
                    "离线收听"
                } else {
                    "本机播放"
                };
                let heading = format!("{source}  ·  {} 集  ·  {}", s.count, size(s.bytes));
                let until = store::valid_until(s);
                let left = s.until.saturating_sub(now());
                let caption = if !message.is_empty() {
                    let days = (left.max(1) - 1) / 86400 + 1;
                    if left <= 86400 {
                        format!(
                            "进度仅存本机 · 许可不足 {} 小时",
                            (left.max(1) - 1) / 3600 + 1
                        )
                    } else {
                        format!("进度仅存本机 · 许可约 {days} 天")
                    }
                } else if left <= 3 * 86400 {
                    let mins = (left.max(1) - 1) / 60 + 1;
                    if mins <= 60 {
                        format!("许可剩余 {mins} 分钟，请联网更新")
                    } else {
                        format!("许可剩余 {} 小时，请联网更新", (mins + 59) / 60)
                    }
                } else {
                    format!("许可至 {until} 北京时间")
                };
                (heading, caption)
            }
            QUEUED | RUNNING | PAUSED => {
                let mode = if s.state == PAUSED {
                    "已暂停"
                } else if s.state == RUNNING {
                    "下载中"
                } else {
                    "排队中"
                };
                let mut head = mode.into();
                if s.total > 0 {
                    let percent = (i128::from(s.bytes) * 100 / i128::from(s.total)).clamp(0, 100);
                    head = format!(
                        "{mode} {percent}%  ·  {} / {}",
                        size(s.bytes),
                        size(s.total)
                    );
                }
                let line = if s.state == PAUSED {
                    if self.link.is_none() {
                        "登录原账号后可继续下载".into()
                    } else {
                        "已保留分片，可从断点继续".into()
                    }
                } else if let Some(wait) = self.network.reason() {
                    wait.into()
                } else if let Some((id, rate)) = self.meter.description()
                    && id == selected.album.item_id
                {
                    rate
                } else if s.count > 0 {
                    format!("已完成 {} / {} 集", s.done, s.count)
                } else {
                    "正在准备下载".into()
                };
                (head, line)
            }
            FAILED => ("下载失败".into(), message.clone()),
            DENIED => ("授权失效".into(), message.clone()),
            _ => ("离线许可已过期".into(), "联网复核即可更新许可".into()),
        };
        Ok(Snapshot {
            status: s,
            message: note,
            heading,
            caption,
        })
    }
    fn task_label(&self, id: Uuid, status: Status, message: &str) -> String {
        let waiting = self.network.reason();
        let mut info = store::display_wait(status, message, waiting);
        if status.state == RUNNING
            && waiting.is_none()
            && message.is_empty()
            && let Some((active, rate)) = self.meter.description()
            && id == active
        {
            info.push_str(&format!(" · {rate}"));
        }
        info
    }
    pub fn books(
        &self,
        query: &str,
        index: usize,
        limit: usize,
        options: u32,
    ) -> Result<(Books, Vec<LocalCard>)> {
        let waiting = self.network.reason();
        let (mut books, cards) = self.catalog.list(query, index, limit, options, waiting)?;
        if waiting.is_none()
            && let Some((id, rate)) = self.meter.description()
            && let Some(book) = books.items.iter_mut().find(|b| b.id == id)
            && self.catalog.get(id)?.0.state == RUNNING
        {
            book.subtitle = format!("{rate} · {}", book.subtitle);
        }
        Ok((books, cards))
    }
    pub fn action(&self, selection: &Selected, command: i32) -> Result<()> {
        let id = selection.album.item_id;
        let state = self.catalog.get(id)?.0.state;
        match command {
            1 if selection.allowed
                && self.enabled
                && !matches!(state, QUEUED | RUNNING | READY) =>
            {
                if state != 0 && self.catalog.planned(id)? {
                    return self.edit("transfers.resume", id, self.catalog.version(id)?);
                }
                self.catalog
                    .request(&selection.album, selection.cover.as_deref())?;
                self.tx.send(()).map_err(|_| DISK)
            }
            1 => Err(download::DENIED),
            2 => self.catalog.pause(id),
            3 if state != 0 => self.remove(id),
            _ => Err("下载状态已变化，请刷新"),
        }
    }
    fn remove(&self, id: Uuid) -> Result<()> {
        let state = self.catalog.get(id)?.0.state;
        let active = self.current.item.lock().unwrap();
        // Pause updates the DB immediately. Before removing the directory,
        // give an interrupted read time to close its file handle on Windows.
        let active = if state == PAUSED && *active == Some(id) {
            self.current
                .released
                .wait_timeout_while(active, Duration::from_millis(250), |item| *item == Some(id))
                .unwrap()
                .0
        } else {
            active
        };
        if *active == Some(id) || state == RUNNING {
            return Err(BUSY);
        }
        let version = self.catalog.version(id)?;
        let resolved = !version.is_nil() && !self.catalog.planned(id)?;
        let dir = self.catalog.root.join(version.to_string());
        if resolved && dir.exists() {
            if dir.is_symlink() {
                return Err(DISK);
            }
            fs::remove_dir_all(dir).map_err(|_| DISK)?;
        }
        db(self
            .catalog
            .database
            .lock()
            .unwrap()
            .execute("DELETE FROM downloads WHERE item=?", [id.to_string()]))?;
        drop(active);
        if resolved && let Some(link) = &self.link {
            let _ = link.call(async |s| s.release_download(version).await);
        }
        Ok(())
    }
    pub fn playable(&self, book: &Album) -> Result<Copy> {
        self.open_copy(book, true)
    }
    pub fn standby(&self, book: &Album) -> Option<Box<Copy>> {
        if !self.enabled || !book.permissions.download || !book.permissions.play {
            return None;
        }
        self.open_copy(book, false).ok().map(Box::new)
    }
    fn open_copy(&self, book: &Album, refresh: bool) -> Result<Copy> {
        let id = book.item_id;
        let (mut status, _) = self.catalog.get(id)?;
        if !matches!(status.state, READY | EXPIRED) {
            return Err("下载未完成或许可不可用");
        }
        let mut manifest = self.catalog.manifest(id)?.ok_or(CORRUPT)?;
        let layout = book.timeline.as_ref().ok_or(CORRUPT)?;
        manifest.validate(id, layout)?;
        let mut bookmark_result = None;
        if refresh && let Some(link) = &self.link {
            let reader = MediaReader::new(&link.account);
            let query_position = !self.catalog.has_unconfirmed(id)?;
            let (grant, position) = link.rt.block_on(async {
                tokio::join!(SiteLink::manifest(&reader, book), async {
                    if query_position {
                        Some(reader.download_bookmark(id).await)
                    } else {
                        None
                    }
                })
            });
            if let Some(Err(e)) = position
                && download::denied(e)
            {
                let _ = self.catalog.step(id, READY, DENIED, e);
                return Err(e);
            }
            match grant {
                Ok(fresh) if fresh.compatible(&manifest) => {
                    manifest = fresh;
                    let bytes = manifest.validate(id, layout)?;
                    self.catalog.save_manifest(id, &manifest, bytes, now())?;
                    status = self.catalog.get(id)?.0;
                    bookmark_result = position;
                }
                Err(e)
                    if (download::unavailable(e) || e == audnext_site::lan::PAUSED)
                        && status.state == READY => {}
                outcome => {
                    let reason = outcome.err().unwrap_or(download::CHANGED);
                    if download::denied(reason) || reason == download::CHANGED {
                        let _ = self.catalog.step(id, READY, DENIED, reason);
                    }
                    return Err(reason);
                }
            }
        }
        let (lease, mut position, checked): (Option<String>, i64, i64) =
            db(self.catalog.database.lock().unwrap().query_row(
                "SELECT lease,position,checked FROM downloads WHERE item=?",
                [id.to_string()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            ))?;
        if status.state != READY || status.until > manifest.expires(checked)? {
            return Err(download::EXPIRED);
        }
        let mut lease: Option<Lease> = lease.map(|v| decode(&v)).transpose()?;
        if lease.as_ref().is_some_and(|v| {
            v.item_id != id
                || v.device_id != self.catalog.device
                || v.media_version_id != manifest.media_version_id
        }) {
            return Err(CORRUPT);
        }
        let base = match lease.as_ref() {
            Some(v) if sync_valid(v) => self.catalog.branch_base(v)?,
            _ => None,
        };
        let keep_local_bookmark = base.is_none() && position >= 0;
        if base.is_none() {
            lease = None;
        }
        // Pending local events must keep their original branch and position.
        // A phone or browser may have moved the bookmark since this download.
        if let Some(current) = bookmark_result
            && let Some(link) = &self.link
            && !self.catalog.has_unconfirmed(id)?
        {
            if let Ok(bookmark) = current {
                if Some(bookmark.revision) != base {
                    lease = None;
                }
                if let Some(p) = bookmark.position
                    && !keep_local_bookmark
                    && p.media_version_id == layout.media_version_id
                {
                    let expected = crate::album::timeline(layout)?.position(p.book_ms);
                    if expected.book_ms == p.book_ms
                        && expected.track_id == p.track_id.as_u128()
                        && expected.track_ms == p.track_ms
                    {
                        position = p.book_ms;
                    }
                }
            }
            if lease.is_none() {
                lease = match link.prepare(id, layout.media_version_id) {
                    Ok(value) => Some(value),
                    Err(e) if download::denied(e) => {
                        let _ = self.catalog.step(id, READY, DENIED, e);
                        return Err(e);
                    }
                    Err(_) => None,
                };
            }
            self.catalog.set_resume(id, position, lease.as_ref())?;
        }
        let remaining = status.until.saturating_sub(now());
        if remaining <= 0 || remaining > 30 * 86400 {
            return Err(download::EXPIRED);
        }
        Ok(Copy {
            catalog: self.catalog.clone(),
            manifest,
            lease,
            position,
            until: status.until,
            deadline: Instant::now() + Duration::from_secs(remaining as u64),
        })
    }
}

fn sync_valid(lease: &Lease) -> bool {
    OffsetDateTime::parse(&lease.sync_deadline_at, &Rfc3339)
        .is_ok_and(|d| d.unix_timestamp() > now())
}

impl Drop for Manager {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Release);
        let _ = self.tx.send(());
        if let Some(task) = self.task.take() {
            let _ = task.join();
        }
        let _ = self.catalog.database.lock().unwrap().execute(
            "UPDATE downloads SET state=3,message='' WHERE state IN(1,2)",
            [],
        );
    }
}

#[derive(Clone)]
pub struct Selected {
    pub album: Album,
    pub cover: Option<Vec<u8>>,
    pub allowed: bool,
    pub online_detail: bool,
    pub local: bool,
}

pub struct Copy {
    catalog: Catalog,
    pub manifest: Manifest,
    pub lease: Option<Lease>,
    pub position: i64,
    until: i64,
    deadline: Instant,
}
impl Copy {
    pub fn check(&self) -> Result<()> {
        if Instant::now() >= self.deadline || now() >= self.until {
            return Err(download::EXPIRED);
        }
        Ok(())
    }
    pub fn sync_allowed(&self) -> bool {
        self.lease.as_ref().is_some_and(sync_valid)
    }
    pub fn bookmark(&self, at: i64) -> Result<()> {
        db(self.catalog.database.lock().unwrap().execute(
            "UPDATE downloads SET position=?,played=CAST(unixepoch('subsec')*1000 AS INTEGER) WHERE item=? AND version=?
              AND NOT EXISTS(SELECT 1 FROM branches WHERE branch=? AND mode='history_only')",
            params![
                at,
                self.manifest.item_id.to_string(),
                self.manifest.media_version_id.to_string(),
                self.lease.as_ref().map(|v|v.branch_id.to_string())
            ],
        ))?;
        Ok(())
    }
    pub fn open(&self, index: usize, check: impl Fn() -> Result<()>) -> Result<File> {
        let entry = self.manifest.files.get(index).ok_or(CORRUPT)?;
        let path = self
            .catalog
            .root
            .join(self.manifest.media_version_id.to_string())
            .join(format!("{}.audio", entry.resource_id));
        match verified(&path, entry, || {
            self.check()?;
            check()
        }) {
            Ok(f) => Ok(f),
            Err(e) => {
                if e == CORRUPT {
                    let _ = self.catalog.step(self.manifest.item_id, READY, FAILED, e);
                }
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_follow_the_measured_rate_and_stay_bounded() {
        assert_eq!(next_block(128 * 1024, Duration::from_secs(4)), 64 * 1024);
        assert_eq!(next_block(128 * 1024, Duration::from_secs(8)), 32 * 1024);
        assert_eq!(next_block(32 * 1024, Duration::from_secs(20)), 32 * 1024);
        assert_eq!(next_block(128 * 1024, Duration::ZERO), download::BLOCK);
    }
}
