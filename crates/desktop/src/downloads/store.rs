//! Only UUIDs and a SHA-256 account scope form on-disk paths. Titles and
//! response URLs are data, never filenames. A completed file is published by rename.
use super::*;
use rusqlite::{OptionalExtension, params};
use std::sync::Mutex;

pub type Database = Arc<Mutex<rusqlite::Connection>>;
pub fn db<T>(v: rusqlite::Result<T>) -> Result<T> {
    v.map_err(|_| DISK)
}
pub fn encode<T: serde::Serialize>(v: &T) -> Result<String> {
    serde_json::to_string(v).map_err(|_| DISK)
}
pub fn decode<T: serde::de::DeserializeOwned>(s: &str) -> Result<T> {
    serde_json::from_str(s).map_err(|_| DISK)
}

pub fn private_dir(dir: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(dir).map_err(|_| DISK)?;
    if dir.symlink_metadata().map_err(|_| DISK)?.is_symlink() {
        return Err(DISK);
    }
    Ok(())
}

pub fn file(path: &Path) -> Result<File> {
    if path.is_symlink() {
        return Err(DISK);
    }
    let mut options = File::options();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path).map_err(|_| DISK)
}

pub fn owner(origin: &str, user: Uuid, device: Uuid) -> String {
    ring::digest::digest(
        &ring::digest::SHA256,
        format!("{origin}\n{user}\n{device}").as_bytes(),
    )
    .as_ref()
    .iter()
    .map(|b| format!("{b:02x}"))
    .collect()
}

// A single pointer to the last signed-in profile. Sign-out removes the pointer.
// No site name, account string, password, access cookie or refresh credential.
fn pointer(root: &Path) -> Result<rusqlite::Connection> {
    private_dir(root)?;
    let p = root.join("active.sqlite3");
    drop(file(&p)?);
    let c = db(rusqlite::Connection::open(p))?;
    db(c.execute_batch("CREATE TABLE IF NOT EXISTS active(id INTEGER PRIMARY KEY CHECK(id=1),owner TEXT NOT NULL,device TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS loopback(owner TEXT PRIMARY KEY);"))?;
    Ok(c)
}
pub fn active(root: &Path) -> Result<(String, Uuid, bool)> {
    let (key, device, loopback): (String, String, bool) = pointer(root)?
        .query_row(
            "SELECT owner,device,owner IN (SELECT owner FROM loopback) FROM active WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|_| NO_LOCAL)?;
    if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(NO_LOCAL);
    }
    Ok((key, device.parse().map_err(|_| NO_LOCAL)?, loopback))
}

#[derive(Clone)]
pub struct Catalog {
    pub database: Database,
    pub root: PathBuf,
    pub key: String,
    pub device: Uuid,
    _guard: Arc<File>,
}

/// A display-only snapshot paired with a book from the same SQLite row.
/// It cannot be passed back to the reader as an authority to play a file.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct LocalCard {
    pub state: i32,
    pub bytes_fraction: i32,
    pub played: i64,
    pub until: i64,
    pub due: i32,
    pub local_only: i32,
    pub resolved: i32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Status {
    pub state: i32, // 0 absent, 1 queued, 2 active, 3 paused, 4 ready, 5 failed, 6 denied, 7 expired
    pub allowed: i32,
    pub bytes: i64,
    pub total: i64,
    pub done: u32,
    pub count: u32,
    pub until: i64,
    pub local: i32,
    pub pending: u32,
}

pub fn size(n: i64) -> String {
    if n >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", n as f64 / 1073741824.0)
    } else if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / 1048576.0)
    } else {
        format!("{} KB", n / 1024)
    }
}
pub fn display_wait(s: Status, message: &str, waiting: Option<&str>) -> String {
    if matches!(s.state, QUEUED | RUNNING)
        && let Some(reason) = waiting
    {
        return if s.bytes > 0 {
            format!("{reason} · 已保存 {}", size(s.bytes))
        } else {
            reason.to_owned()
        };
    }
    display(s, message)
}
pub(super) fn valid_until(s: Status) -> String {
    OffsetDateTime::from_unix_timestamp(s.until)
        .ok()
        .and_then(|v| v.checked_to_offset(time::UtcOffset::from_hms(8, 0, 0).ok()?))
        .map(|v| format!("{} {:02}:{:02}", v.date(), v.hour(), v.minute()))
        .unwrap_or_default()
}

// The narrow album panel has room for two lines. Keep the exact date and
// zone together, with any additional notice available in its tooltip.
pub(super) fn ready_album(s: Status, message: &str) -> String {
    let prefix = if s.local == 0 { "已下载 · " } else { "" };
    let extra = if message.is_empty() {
        String::new()
    } else {
        format!("\n{message}")
    };
    format!(
        "{prefix}{} · {} 集\n许可至 {} 北京时间{extra}",
        size(s.bytes),
        s.count,
        valid_until(s)
    )
}

pub fn display(s: Status, message: &str) -> String {
    let label = match s.state {
        0 => return String::new(),
        QUEUED => "等待下载",
        RUNNING => "下载中",
        PAUSED => "已暂停",
        READY => "已下载",
        FAILED => "下载失败",
        DENIED => "授权失效",
        _ => "许可已过期",
    };
    if s.state == READY {
        let date = valid_until(s);
        let extra = if message.is_empty() {
            String::new()
        } else {
            format!(" · {message}")
        };
        format!(
            "{label} · {} · {} 集 · 许可至 {date} 北京时间{extra}",
            size(s.bytes),
            s.count
        )
    } else if !message.is_empty() && (s.state != PAUSED || s.total == 0) {
        format!("{label} · {message}")
    } else if s.total > 0 {
        let percent = (i128::from(s.bytes) * 100 / i128::from(s.total)).clamp(0, 100);
        format!(
            "{label} {percent}% · {} / {} · {}/{} 集",
            size(s.bytes),
            size(s.total),
            s.done,
            s.count
        )
    } else {
        label.into()
    }
}

pub(super) fn status(row: &rusqlite::Row<'_>) -> rusqlite::Result<(Status, String)> {
    status_at(row, now())
}

pub(super) fn status_at(row: &rusqlite::Row<'_>, clock: i64) -> rusqlite::Result<(Status, String)> {
    let mut s = Status {
        state: row.get(0)?,
        bytes: row.get(1)?,
        total: row.get(2)?,
        done: row.get(3)?,
        count: row.get(4)?,
        until: row.get(5)?,
        ..Default::default()
    };
    let mut message: String = row.get(6)?;
    if s.state == READY && (clock >= s.until || clock + 300 < row.get::<_, i64>(7)?) {
        s.state = EXPIRED;
        message = "请联网更新离线许可".into();
    } else if s.state == READY
        && !row
            .get::<_, Option<String>>("lease")?
            .and_then(|value| decode::<Lease>(&value).ok())
            .as_ref()
            .is_some_and(sync_valid)
    {
        message = "进度仅保存在本机".into();
    }
    Ok((s, message))
}
// Compare numeric runs by length and then digits. This keeps episode 2
// before 10, without converting potentially very long titles to integers.
pub(crate) fn title_order(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering::Equal;
    let (mut x, mut y) = (a.as_bytes(), b.as_bytes());
    while let (Some(ax), Some(by)) = (x.first(), y.first()) {
        let cmp = if ax.is_ascii_digit() && by.is_ascii_digit() {
            fn number<'a>(s: &mut &'a [u8]) -> &'a [u8] {
                let len = s.iter().take_while(|b| b.is_ascii_digit()).count();
                let (n, rest) = s.split_at(len);
                *s = rest;
                &n[n.iter().take_while(|&&b| b == b'0').count()..]
            }
            let (left, right) = (number(&mut x), number(&mut y));
            left.len().cmp(&right.len()).then_with(|| left.cmp(right))
        } else {
            x = &x[1..];
            y = &y[1..];
            ax.to_ascii_lowercase().cmp(&by.to_ascii_lowercase())
        };
        if cmp != Equal {
            return cmp;
        }
    }
    x.len().cmp(&y.len()).then_with(|| a.cmp(b))
}

pub(super) const FIELDS: &str = "state,bytes,total,done,count,until,message,checked,lease";
impl Catalog {
    pub fn open(database: Database, root: &Path, key: String, device: Uuid) -> Result<Self> {
        let root = root.join(&key);
        private_dir(&root)?;
        let lock = file(&root.join(".lock"))?;
        lock.try_lock()
            .map_err(|_| "另一窗口正在使用该账号的离线书架")?;
        db(database
            .lock()
            .unwrap()
            .create_collation("audio_title", title_order))?;
        db(database.lock().unwrap().execute_batch("CREATE TABLE IF NOT EXISTS downloads(
            item TEXT PRIMARY KEY, version TEXT NOT NULL, title TEXT NOT NULL, credits TEXT NOT NULL,
            detail TEXT NOT NULL, cover BLOB, manifest TEXT, lease TEXT, state INTEGER NOT NULL,
            bytes INTEGER NOT NULL DEFAULT 0,total INTEGER NOT NULL DEFAULT 0,done INTEGER NOT NULL DEFAULT 0,
            count INTEGER NOT NULL DEFAULT 0,until INTEGER NOT NULL DEFAULT 0,checked INTEGER NOT NULL DEFAULT 0,
            message TEXT NOT NULL DEFAULT '', position INTEGER NOT NULL DEFAULT -1, queued INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS audio_blocks(
                item TEXT NOT NULL REFERENCES downloads(item) ON DELETE CASCADE,
                resource TEXT NOT NULL,sha TEXT NOT NULL,hashes BLOB NOT NULL,checksum BLOB NOT NULL,
                PRIMARY KEY(item,resource)) WITHOUT ROWID;
            UPDATE downloads SET state=3,message='上次下载中断，可继续' WHERE state IN(1,2);"))?;
        activity::prepare(&mut database.lock().unwrap())?;
        Ok(Self {
            database,
            root,
            key,
            device,
            _guard: Arc::new(lock),
        })
    }
    pub fn activate(&self, loopback: bool) -> Result<()> {
        let mut c = pointer(self.root.parent().ok_or(DISK)?)?;
        let tx = db(c.transaction())?;
        db(tx.execute("DELETE FROM loopback", []))?;
        if loopback {
            db(tx.execute("INSERT INTO loopback VALUES(?)", [&self.key]))?;
        }
        db(tx.execute(
            "INSERT OR REPLACE INTO active VALUES(1,?,?)",
            params![self.key, self.device.to_string()],
        ))?;
        db(tx.commit())
    }
    pub fn deactivate(&self) -> Result<()> {
        let mut c = pointer(self.root.parent().ok_or(DISK)?)?;
        let tx = db(c.transaction())?;
        db(tx.execute("DELETE FROM loopback WHERE owner=?", [&self.key]))?;
        db(tx.execute("DELETE FROM active WHERE owner=?", [&self.key]))?;
        db(tx.commit())
    }
    pub fn count(&self) -> Result<u32> {
        db(self
            .database
            .lock()
            .unwrap()
            .query_row("SELECT count(*) FROM downloads", [], |r| r.get(0)))
    }
    pub fn overview(&self, waiting: Option<&str>) -> Result<(Status, String)> {
        let value = db(self.database.lock().unwrap().query_row(
            "SELECT count(*),coalesce(sum(bytes),0),count(*) FILTER(WHERE state IN (1,2)),
                count(*) FILTER(WHERE state=4 AND until>?1 AND checked<=?1+300) FROM downloads",
            [now()],
            |row| {
                Ok(Status {
                    count: row.get(0)?,
                    bytes: row.get(1)?,
                    pending: row.get(2)?,
                    done: row.get(3)?,
                    ..Status::default()
                })
            },
        ))?;
        let mut label = format!(
            "可离线收听 {} / {} 本  ·  已保存 {}",
            value.done,
            value.count,
            size(value.bytes)
        );
        if value.pending > 0 {
            label.push_str(&format!(
                "  ·  {} 本{}",
                value.pending,
                waiting.unwrap_or("下载中")
            ));
        }
        Ok((value, label))
    }
    pub fn get(&self, id: Uuid) -> Result<(Status, String)> {
        db(self
            .database
            .lock()
            .unwrap()
            .query_row(
                &format!("SELECT {FIELDS} FROM downloads WHERE item=?"),
                [id.to_string()],
                status,
            )
            .optional())
        .map(|v| v.unwrap_or_default())
    }
    pub fn version(&self, id: Uuid) -> Result<Uuid> {
        let text: String = db(self.database.lock().unwrap().query_row(
            "SELECT version FROM downloads WHERE item=?",
            [id.to_string()],
            |r| r.get(0),
        ))?;
        text.parse().map_err(|_| DISK)
    }
    pub fn active_jobs(&self) -> Result<u32> {
        db(self.database.lock().unwrap().query_row(
            "SELECT count(*) FROM downloads WHERE state IN(1,2)",
            [],
            |r| r.get(0),
        ))
    }
    pub fn next(&self) -> Result<Option<Uuid>> {
        let key: Option<String> = db(self
            .database
            .lock()
            .unwrap()
            .query_row(
                "SELECT item FROM downloads WHERE state=1 ORDER BY queued,rowid LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional())?;
        key.map(|k| k.parse().map_err(|_| DISK)).transpose()
    }
    pub fn step(&self, id: Uuid, from: i32, to: i32, reason: &str) -> Result<()> {
        let n = db(self.database.lock().unwrap().execute(
            "UPDATE downloads SET state=?,message=? WHERE item=? AND state=?",
            params![to, reason, id.to_string(), from],
        ))?;
        if n != 1 {
            return Err(INTERRUPTED);
        }
        Ok(())
    }
    pub fn pause(&self, id: Uuid) -> Result<()> {
        // A queued task can start between the user's click and this transaction.
        let changed = db(self.database.lock().unwrap().execute(
            "UPDATE downloads SET state=3,message='' WHERE item=? AND state IN(1,2)",
            [id.to_string()],
        ))?;
        if changed == 1 {
            Ok(())
        } else {
            Err("下载状态已变化，请刷新")
        }
    }

    pub fn disable_channel(&self) -> Result<()> {
        db(self.database.lock().unwrap().execute(
            "UPDATE downloads SET state=6,message=? WHERE state=4",
            [download::DENIED],
        ))?;
        Ok(())
    }

    pub fn has_unconfirmed(&self, id: Uuid) -> Result<bool> {
        db(self.database.lock().unwrap().query_row(
            "SELECT EXISTS(SELECT 1 FROM branches b WHERE item=? AND
             (conflict IS NOT NULL OR body IS NOT NULL OR EXISTS(SELECT 1 FROM events e WHERE e.branch=b.branch)))",
            [id.to_string()], |row| row.get(0),
        ))
    }

    pub fn branch_base(&self, lease: &Lease) -> Result<Option<i64>> {
        let current: Option<(i64, bool)> = db(self.database.lock().unwrap().query_row(
            "SELECT base,blocked OR mode='history_only' FROM branches WHERE branch=? AND item=?",
            params![lease.branch_id.to_string(),lease.item_id.to_string()], |r| Ok((r.get(0)?,r.get(1)?))
        ).optional())?;
        Ok(match current {
            Some((_, true)) => None,
            Some((base, false)) => Some(base),
            None => Some(lease.initial_base_revision),
        })
    }

    pub fn set_resume(&self, id: Uuid, position: i64, lease: Option<&Lease>) -> Result<()> {
        let info = if lease.is_some() {
            ""
        } else {
            "进度仅保存在本机"
        };
        db(self.database.lock().unwrap().execute(
            "UPDATE downloads SET lease=?,position=?,message=? WHERE item=? AND state=4",
            params![
                lease.map(encode).transpose()?,
                position,
                info,
                id.to_string()
            ],
        ))?;
        Ok(())
    }
    pub fn planned(&self, id: Uuid) -> Result<bool> {
        db(self.database.lock().unwrap().query_row(
            "SELECT detail='' FROM downloads WHERE item=?",
            [id.to_string()],
            |r| r.get(0),
        ))
    }
    pub fn resolve(&self, album: &Album, version: Uuid, cover: Option<&[u8]>) -> Result<()> {
        let credits = activity::credits(album);
        let n = db(self.database.lock().unwrap().execute(
            "UPDATE downloads SET version=?1,title=?2,credits=?3,detail=?4,cover=?5,duration=?8
            WHERE item=?6 AND state=2 AND detail='' AND version IN(?1,?7)",
            params![
                version.to_string(),
                album.title,
                credits,
                encode(album)?,
                cover,
                album.item_id.to_string(),
                Uuid::nil().to_string(),
                album.duration_ms.unwrap_or(0)
            ],
        ))?;
        if n != 1 {
            return Err(INTERRUPTED);
        }
        Ok(())
    }
    pub fn request(&self, album: &Album, cover: Option<&[u8]>) -> Result<()> {
        let id = album.item_id;
        let version = album.media_version_id.ok_or(download::DENIED)?;
        let current = self.get(id)?.0;
        if current.state != 0 && self.version(id)? != version {
            return Err(download::CHANGED);
        }
        let credits = activity::credits(album);
        let n=db(self.database.lock().unwrap().execute("INSERT INTO downloads(item,version,title,credits,detail,cover,state,queued,duration) VALUES(?,?,?,?,?,?,1,?,?)
            ON CONFLICT(item) DO UPDATE SET title=excluded.title,credits=excluded.credits,detail=excluded.detail,duration=excluded.duration,
              cover=coalesce(excluded.cover,cover),queued=excluded.queued,state=1,message=''
            WHERE downloads.state NOT IN(1,2) AND downloads.version=excluded.version",
            params![id.to_string(),version.to_string(),album.title,credits,encode(album)?,cover,now(),album.duration_ms.unwrap_or(0)]))?;
        if n != 1 {
            return Err("已有下载任务");
        }
        Ok(())
    }
    pub fn progress(&self, id: Uuid, bytes: u64, done: usize) -> Result<()> {
        let n = db(self.database.lock().unwrap().execute(
            "UPDATE downloads SET bytes=?,done=?,message='' WHERE item=? AND state=2",
            params![bytes as i64, done as i64, id.to_string()],
        ))?;
        if n != 1 {
            return Err(INTERRUPTED);
        }
        Ok(())
    }
    pub fn manifest(&self, id: Uuid) -> Result<Option<Manifest>> {
        let raw: Option<String> = db(self.database.lock().unwrap().query_row(
            "SELECT manifest FROM downloads WHERE item=?",
            [id.to_string()],
            |r| r.get(0),
        ))?;
        raw.map(|s| decode(&s)).transpose()
    }
    pub fn save_manifest(&self, id: Uuid, m: &Manifest, total: u64, checked: i64) -> Result<()> {
        let expires = m.expires(checked)?;
        db(self.database.lock().unwrap().execute("UPDATE downloads SET manifest=?,total=?,count=?,until=?,checked=? WHERE item=? AND version=?",
            params![encode(m)?,total as i64,m.files.len() as i64,expires,checked,id.to_string(),m.media_version_id.to_string()]))?;
        Ok(())
    }
    pub fn ready(&self, id: Uuid, lease: Option<&Lease>) -> Result<()> {
        let message = if lease.is_none() {
            "进度仅保存在本机"
        } else {
            ""
        };
        let n=db(self.database.lock().unwrap().execute("UPDATE downloads SET lease=?,state=4,message=? WHERE item=? AND state=2 AND bytes=total AND done=count AND total>0",
            params![lease.map(encode).transpose()?,message,id.to_string()]))?;
        if n != 1 {
            return Err(INTERRUPTED);
        }
        Ok(())
    }
    pub fn detail(&self, id: Uuid) -> Result<Album> {
        let raw: String = db(self.database.lock().unwrap().query_row(
            "SELECT detail FROM downloads WHERE item=?",
            [id.to_string()],
            |r| r.get(0),
        ))?;
        if raw.is_empty() {
            return Err("尚未取得专辑详情，请在「下载管理」中查看任务");
        }
        let album: Album = decode(&raw)?;
        if album.item_id != id || album.media_version_id != Some(self.version(id)?) {
            return Err(CORRUPT);
        }
        Ok(album)
    }
    /// A downloaded volume is only a safe successor if the adjacent volume
    /// is unique in this library. Older cached details can lack these fields.
    pub fn next_volume(
        &self,
        library: Uuid,
        series: Uuid,
        volume: u32,
        item: Uuid,
    ) -> Result<Option<(Uuid, u32)>> {
        if library.is_nil() || series.is_nil() || !(1..1_000_000).contains(&volume) {
            return Ok(None);
        }
        let next = volume + 1;
        let guard = self.database.lock().unwrap();
        let mut stmt=db(guard.prepare(
            "SELECT item FROM downloads d WHERE d.state=4 AND d.until>?1 AND d.checked<=?1+300 AND item<>?2
                AND json_extract(d.detail,'$.library_id')=?3
                AND EXISTS(SELECT 1 FROM json_each(d.detail,'$.series') s WHERE
                    json_extract(s.value,'$.id')=?4 AND json_extract(s.value,'$.volume')=?5)
             LIMIT 2"))?;
        let mut rows = db(stmt.query(params![
            now(),
            item.to_string(),
            library.to_string(),
            series.to_string(),
            next
        ]))?;
        let Some(first) = db(rows.next())? else {
            return Ok(None);
        };
        let id = db(first.get::<_, String>(0))?
            .parse()
            .map_err(|_| CORRUPT)?;
        Ok(db(rows.next())?.is_none().then_some((id, next)))
    }
    // One snapshot for a potentially long book list. Never read or decode
    // a cover or manifest unless the corresponding row is actually shown.
    pub fn editions(&self) -> Result<std::collections::HashMap<Uuid, Uuid>> {
        let lock = self.database.lock().unwrap();
        let mut stmt = db(lock.prepare(
            "SELECT item,version FROM downloads
            WHERE state=4 AND until>?1 AND checked<=?1+300",
        ))?;
        let mut rows = db(stmt.query([now()]))?;
        let mut result = std::collections::HashMap::new();
        while let Some(r) = db(rows.next())? {
            let item = db(r.get::<_, String>(0))?.parse().map_err(|_| CORRUPT)?;
            let version = db(r.get::<_, String>(1))?.parse().map_err(|_| CORRUPT)?;
            result.insert(item, version);
        }
        Ok(result)
    }
    pub fn at_end(&self, id: Uuid) -> Result<bool> {
        db(self.database.lock().unwrap().query_row(
            "SELECT duration>0 AND position=duration FROM downloads WHERE item=?",
            [id.to_string()],
            |r| r.get(0),
        ))
    }
    pub fn transfer_cover(&self, id: Uuid, version: Uuid) -> Result<Option<Vec<u8>>> {
        db(self
            .database
            .lock()
            .unwrap()
            .query_row(
                "SELECT cover FROM downloads WHERE item=?1 AND version=?2 AND state<>6
             AND (state<>4 OR (until>?3 AND checked<=?3+300))",
                params![id.to_string(), version.to_string(), now()],
                |r| r.get(0),
            )
            .optional())
        .map(Option::flatten)
    }
    pub fn artwork(&self, id: Uuid) -> Result<Option<Vec<u8>>> {
        db(self.database.lock().unwrap().query_row(
            "SELECT cover FROM downloads WHERE item=?",
            [id.to_string()],
            |r| r.get(0),
        ))
    }
    pub fn list(
        &self,
        query: &str,
        index: usize,
        limit: usize,
        options: u32,
        waiting: Option<&str>,
    ) -> Result<(Books, Vec<LocalCard>)> {
        let condition = match options & 7 {
            0 => "1",
            1 => "state=4 AND until>?2 AND checked<=?2+300",
            2 => "state IN (1,2,3)",
            3 => "state IN (5,6) OR (state=4 AND (until<=?2 OR checked>?2+300))",
            4 => "state=4 AND until>?2 AND until<=?2+259200 AND checked<=?2+300",
            5 => "state=4 AND until>?2 AND checked<=?2+300 AND position>0 AND position<duration",
            6 => "state=4 AND until>?2 AND checked<=?2+300 AND position<=0",
            7 => "state=4 AND until>?2 AND checked<=?2+300 AND position=duration AND duration>0",
            _ => return Err("下载筛选条件无效"),
        };
        let order = match (options >> 4) & 7 {
            4 => "played DESC,rowid DESC",
            1 => "bytes DESC,rowid DESC",
            2 => "CASE WHEN state=4 THEN until ELSE 9223372036854775807 END,rowid DESC",
            3 => "title COLLATE audio_title,rowid DESC",
            _ => "rowid DESC",
        };
        let offset = index
            .checked_mul(limit)
            .filter(|v| *v < i64::MAX as usize)
            .ok_or(DISK)?;
        let c = self.database.lock().unwrap();
        let mut stmt = db(c.prepare(&format!(
            "SELECT {FIELDS},item,title,credits,position,duration,played,detail<>'' AS resolved FROM downloads WHERE
            ({condition}) AND ?2 IS NOT NULL AND instr(lower(title || ' ' || credits),lower(?1))>0
            ORDER BY {order} LIMIT ?3 OFFSET ?4"
        )))?;
        let clock = now();
        let rows = db(stmt.query_map(
            params![query, clock, limit as i64 + 1, offset as i64],
            |row| {
                let (s, msg) = status_at(row, clock)?;
                let id: String = row.get("item")?;
                let credits: String = row.get("credits")?;
                let mut subtitle = display_wait(s, &msg, waiting);
                let position = row.get("position")?;
                let duration = row.get("duration")?;
                let quick_play = s.state == READY && duration > 0 && position < duration;
                let mut resume = None;
                if s.state == READY
                    && let Some((text, progress)) = activity::progress(position, duration)
                {
                    subtitle = format!("{text} · {subtitle}");
                    resume = Some(progress);
                }
                if !credits.is_empty() {
                    subtitle.push_str(&format!(" · {credits}"));
                }
                let local = LocalCard {
                    state: s.state,
                    bytes_fraction: if s.total > 0 {
                        (i128::from(s.bytes) * 10_000 / i128::from(s.total)).clamp(0, 10_000) as i32
                    } else {
                        -1
                    },
                    played: row.get("played")?,
                    until: s.until,
                    due: i32::from(s.state == READY && s.until <= clock + 3 * 86400),
                    local_only: i32::from(s.state == READY && !msg.is_empty()),
                    resolved: row.get("resolved")?,
                };
                let short = match s.state {
                    READY if local.due != 0 => "许可将到期".into(),
                    READY if position == duration && duration > 0 => "已播至结尾".into(),
                    READY if position > 0 && duration > 0 => format!(
                        "已听 {}% · {} 集",
                        i128::from(position) * 100 / i128::from(duration),
                        s.count
                    ),
                    READY => format!("可离线 · {} 集", s.count),
                    QUEUED | RUNNING if waiting.is_some() => "等待网络".into(),
                    PAUSED => "已暂停".into(),
                    RUNNING if local.bytes_fraction >= 0 => {
                        format!("下载中 {}%", local.bytes_fraction / 100)
                    }
                    RUNNING => "下载中".into(),
                    QUEUED => "排队中".into(),
                    FAILED => "下载失败".into(),
                    DENIED => "授权失效".into(),
                    _ => "许可已过期".into(),
                };
                Ok((
                    id,
                    local,
                    short,
                    row.get::<_, String>("title")?,
                    subtitle,
                    resume,
                    quick_play,
                    duration,
                ))
            },
        ))?;
        let mut items = Vec::new();
        let mut cards = Vec::new();
        for r in rows {
            let (key, local, short, title, subtitle, resume, quick_play, duration) = db(r)?;
            cards.push(local);
            items.push(Book {
                home_group: Default::default(),
                portrait: None,
                byline: Some(short),
                completed: false,
                duration_ms: duration.try_into().ok(),
                id: key.parse().map_err(|_| DISK)?,
                title,
                subtitle,
                favorite: None,
                completion_revision: None,
                resume,
                quick_play,
                cover: None,
            });
        }
        let next = (items.len() > limit).then(|| (index + 1).to_string());
        items.truncate(limit);
        cards.truncate(limit);
        Ok((
            Books {
                items,
                next,
                numbers: None,
            },
            cards,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temporary(PathBuf);
    impl Drop for Temporary {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn folder() -> Temporary {
        Temporary(std::env::temp_dir().join(format!("audnext-download-test-{}", Uuid::new_v4())))
    }

    fn sample_album() -> Album {
        Album {
            favorite: None,
            library_id: None,
            item_id: Uuid::new_v4(),
            media_version_id: Some(Uuid::new_v4()),
            title: "临时测试专辑".into(),
            authors: vec![],
            narrators: vec![],
            series: vec![],
            description: None,
            cover: None,
            availability: "available".into(),
            permissions: audnext_site::Permissions {
                play: true,
                download: true,
            },
            duration_ms: None,
            timeline: None,
        }
    }

    #[test]
    fn display_uses_completed_bytes_even_near_the_storage_limit() {
        let task = Status {
            state: RUNNING,
            bytes: i64::MAX / 2,
            total: i64::MAX - 1,
            ..Status::default()
        };
        assert!(display(task, "").contains("50%"));
        let resumed = Status {
            state: PAUSED,
            bytes: 512 * 1024,
            total: 1536088,
            ..task
        };
        assert!(display(resumed, "上次下载中断，可继续").contains("34%"));
    }

    #[test]
    fn active_library_is_scoped_locked_and_cleared_by_owner() {
        let root = folder();
        let user = Uuid::new_v4();
        let device = Uuid::new_v4();
        let key = owner("https://books.example", user, device);
        assert_ne!(key, owner("https://other.example", user, device));
        assert_ne!(key, owner("https://books.example", user, Uuid::new_v4()));
        assert_ne!(key, owner("https://books.example", Uuid::new_v4(), device));
        assert!(active(&root.0).is_err());
        let open = |key| {
            Catalog::open(
                Arc::new(Mutex::new(rusqlite::Connection::open_in_memory().unwrap())),
                &root.0,
                key,
                device,
            )
        };
        let a = open(key.clone()).unwrap();
        a.activate(false).unwrap();
        assert!(open(key.clone()).is_err());
        let b = open(owner("https://127.0.0.1:1000", user, device)).unwrap();
        b.activate(true).unwrap();
        a.deactivate().unwrap();
        assert_eq!(active(&root.0).unwrap(), (b.key.clone(), device, true));
        b.deactivate().unwrap();
        assert!(active(&root.0).is_err());
        drop(a);
        assert!(open(key).is_ok());
    }

    #[test]
    fn only_valid_downloads_offer_a_first_play_or_resume_position() {
        let root = folder();
        let device = Uuid::new_v4();
        let key = owner("https://books.example", Uuid::new_v4(), device);
        let conn = Arc::new(Mutex::new(rusqlite::Connection::open_in_memory().unwrap()));
        let catalog = Catalog::open(conn.clone(), &root.0, key, device).unwrap();
        let mut book = sample_album();
        book.duration_ms = Some(20_000);
        catalog.request(&book, None).unwrap();
        let position = || {
            let row = catalog.list("", 0, 5, 0, None).unwrap().0.items.remove(0);
            (row.quick_play, row.resume)
        };
        assert_eq!(position(), (false, None));
        let update = |state, until: i64, checked: i64, at: i64| {
            conn.lock()
                .unwrap()
                .execute(
                    "UPDATE downloads SET state=?,until=?,checked=?,position=?",
                    params![state, until, checked, at],
                )
                .unwrap();
        };
        let t = now();
        update(READY, t + 900, t, -1);
        assert_eq!(position(), (true, None));
        update(READY, t + 900, t, 4200);
        assert_eq!(position(), (true, Some((4200, 20_000))));
        update(READY, t + 900, t, 20_000);
        assert_eq!(position(), (false, Some((20_000, 20_000))));
        update(READY, t - 1, t, 4200);
        assert_eq!(position(), (false, None));
        update(READY, t + 900, t + 600, 0);
        assert_eq!(position(), (false, None));
        update(DENIED, t + 900, t, 0);
        assert_eq!(position(), (false, None));
    }

    #[test]
    fn local_series_only_follows_a_unique_adjacent_volume_with_a_valid_license() {
        let root = folder();
        let device = Uuid::new_v4();
        let key = owner("https://books.example", Uuid::new_v4(), device);
        let conn = Arc::new(Mutex::new(rusqlite::Connection::open_in_memory().unwrap()));
        let catalog = Catalog::open(conn.clone(), &root.0, key, device).unwrap();
        let library = Uuid::new_v4();
        let series = Uuid::new_v4();
        let current = Uuid::new_v4();
        let add = |lib, volume, until| {
            let mut album = sample_album();
            album.library_id = Some(lib);
            album.series = vec![audnext_site::media::Person {
                id: Some(series),
                name: "远方".into(),
                volume: Some(volume),
            }];
            catalog.request(&album, None).unwrap();
            conn.lock()
                .unwrap()
                .execute(
                    "UPDATE downloads SET state=4,until=? WHERE item=?",
                    params![until, album.item_id.to_string()],
                )
                .unwrap();
            album.item_id
        };
        let next = || catalog.next_volume(library, series, 1, current).unwrap();
        add(library, 3, now() + 300);
        add(Uuid::new_v4(), 2, now() + 300);
        add(library, 2, now() - 300);
        assert_eq!(next(), None);
        let second = add(library, 2, now() + 300);
        assert_eq!(next(), Some((second, 2)));
        add(library, 2, now() + 300);
        assert_eq!(next(), None);
    }

    #[test]
    fn queue_reopens_paused_and_old_writes_cannot_complete_it() {
        let root = folder();
        let device = Uuid::new_v4();
        let key = owner("https://books.example", Uuid::new_v4(), device);
        let db = Arc::new(Mutex::new(rusqlite::Connection::open_in_memory().unwrap()));
        let open = || Catalog::open(db.clone(), &root.0, key.clone(), device).unwrap();
        let catalog = open();
        let mut a = sample_album();
        let mut b = sample_album();
        a.title = "广播剧第2集".into();
        b.title = "广播剧第10集".into();
        catalog.request(&a, None).unwrap();
        catalog.request(&b, None).unwrap();
        assert_eq!(catalog.next(), Ok(Some(a.item_id)));
        let (tasks, cards) = catalog
            .list("广播剧", 0, 2, 2 | (3 << 4), Some("等待网络"))
            .unwrap();
        assert_eq!(cards[0].state, QUEUED);
        assert_eq!(cards[0].resolved, 1);
        assert_eq!(tasks.items[0].id, a.item_id);
        assert!(tasks.items[1].subtitle.contains("等待网络"));
        assert!(catalog.list("", 0, 10, 1, None).unwrap().0.items.is_empty());
        catalog.step(a.item_id, QUEUED, RUNNING, "").unwrap();
        catalog.progress(a.item_id, 1024, 0).unwrap();
        assert_eq!(catalog.next(), Ok(Some(b.item_id)));
        catalog.pause(a.item_id).unwrap();
        assert_eq!(catalog.progress(a.item_id, 2048, 0), Err(INTERRUPTED));
        assert_eq!(catalog.ready(a.item_id, None), Err(INTERRUPTED));
        drop(catalog);
        let reopened = open();
        assert_eq!(reopened.get(b.item_id).unwrap().0.state, PAUSED);
        let info = reopened.overview(None).unwrap().0;
        assert_eq!((info.count, info.pending, info.bytes), (2, 0, 1024));
        a.media_version_id = Some(Uuid::new_v4());
        assert_eq!(reopened.request(&a, None), Err(download::CHANGED));
        assert!(
            reopened
                .list("未知书名", 0, 10, 0, None)
                .unwrap()
                .0
                .items
                .is_empty()
        );
    }
}
