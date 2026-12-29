//! One SQLite database per origin, server account and registered device.
//! Store exact pending JSON before POST, and atomically advance only on a
//! verified durable receipt. Network waits never hold a database lock.
use super::*;
use ring::digest::{SHA256, digest};
use rusqlite::{Connection, OptionalExtension, params};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const BAD_RECEIPT: &str = "进度回执校验失败，已保留本机记录";
pub(super) const STALE: &str = "站点进度已变化，请再次确认";

pub(super) fn hex(data: &[u8]) -> String {
    digest(&SHA256, data)
        .as_ref()
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

pub(super) struct Batch {
    pub branch: String,
    pub item: Uuid,
    pub body: String,
    pub id: Uuid,
    pub recovery: bool,
    pub expired: bool,
}

pub(super) struct Branch {
    pub key: String,
    pub item: Uuid,
    pub conflict: Option<Uuid>,
    pub decision: Option<String>,
    pub snapshot: Option<String>,
}

pub(super) fn parse(data: &str) -> Result<Value> {
    serde_json::from_str(data).map_err(|_| DISK)
}
fn db<T>(v: rusqlite::Result<T>) -> Result<T> {
    v.map_err(|_| DISK)
}
fn uuid(v: &Value) -> Result<Uuid> {
    v.as_str()
        .and_then(|s| s.parse().ok())
        .filter(|u: &Uuid| !u.is_nil())
        .ok_or(BAD_RECEIPT)
}
fn revision(v: &Value) -> Result<i64> {
    v.as_i64()
        .filter(|n| (0..=9_007_199_254_740_991).contains(n))
        .ok_or(BAD_RECEIPT)
}

pub(super) fn verify(body: &str, receipt: &Value) -> Result<()> {
    let batch = parse(body)?;
    let events = batch["events"]
        .as_array()
        .filter(|a| !a.is_empty())
        .ok_or(DISK)?;
    let ids: Vec<_> = events.iter().map(|e| &e["event_id"]).collect();
    if receipt["durable"] != true
        || receipt["batch_id"] != batch["batch_id"]
        || receipt["branch_id"] != batch["branch_id"]
        || receipt["base_revision"] != batch["base_revision"]
        || receipt["request_sha256"] != hex(body.as_bytes())
        || receipt["event_ids"] != json!(ids)
        || receipt["accepted_through_sequence"] != events.last().ok_or(DISK)?["sequence"]
    {
        return Err(BAD_RECEIPT);
    }
    match receipt["outcome"].as_str() {
        Some("applied" | "history_only") if receipt["conflict_id"].is_null() => {
            let next = revision(&receipt["next_base_revision"])?;
            if receipt["outcome"] == "applied" && next != revision(&batch["base_revision"])? + 1 {
                return Err(BAD_RECEIPT);
            }
        }
        Some("conflict_pending") if receipt.get("next_base_revision") == Some(&Value::Null) => {
            uuid(&receipt["conflict_id"])?;
        }
        _ => return Err(BAD_RECEIPT),
    }
    Ok(())
}

#[derive(Clone)]
pub(super) struct Store(pub Arc<Mutex<Connection>>);
impl Store {
    pub fn open(dir: &std::path::Path, identity: (&str, Uuid, Uuid)) -> Result<Self> {
        let (origin, user, device) = identity;
        let key = hex(format!("{origin}\n{user}\n{device}").as_bytes());
        Self::open_key(dir, &key)
    }
    pub fn open_key(dir: &std::path::Path, key: &str) -> Result<Self> {
        if key.len() != 64 || !key.bytes().all(|ch| ch.is_ascii_hexdigit()) {
            return Err(DISK);
        }
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(dir).map_err(|_| DISK)?;
        let path = dir.join(format!("{key}.sqlite3"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .open(&path)
                .map_err(|_| DISK)?;
        }
        Self::new(db(Connection::open(path))?)
    }
    pub fn new(c: Connection) -> Result<Self> {
        db(c.execute_batch("PRAGMA journal_mode=WAL;
            PRAGMA synchronous=FULL;
            PRAGMA foreign_keys=ON;
            PRAGMA busy_timeout=2000;
            CREATE TABLE IF NOT EXISTS local_days(
                day INTEGER NOT NULL,item TEXT NOT NULL,ms INTEGER NOT NULL,
                PRIMARY KEY(day,item)
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS caption_modes(
                item TEXT NOT NULL, version TEXT NOT NULL, single INTEGER NOT NULL,
                PRIMARY KEY(item,version)
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS caption_files(
                item TEXT NOT NULL, version TEXT NOT NULL, slot TEXT NOT NULL,
                name TEXT NOT NULL, shift INTEGER NOT NULL, cues BLOB NOT NULL,
                PRIMARY KEY(item,version,slot)
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS reader_notes(
                item TEXT NOT NULL, id TEXT NOT NULL, body TEXT NOT NULL, pending INTEGER NOT NULL,
                PRIMARY KEY(item,id)
            ) WITHOUT ROWID;
            CREATE INDEX IF NOT EXISTS reader_note_queue ON reader_notes(pending,item,id);
            CREATE TABLE IF NOT EXISTS note_labels(
                item TEXT NOT NULL,id TEXT NOT NULL,version TEXT NOT NULL,
                title TEXT NOT NULL,chapter TEXT NOT NULL, PRIMARY KEY(item,id),
                FOREIGN KEY(item,id) REFERENCES reader_notes(item,id) ON DELETE CASCADE
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS desktop_preferences(name TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS skip_rules(
                item TEXT PRIMARY KEY, revision INTEGER NOT NULL,
                intro INTEGER NOT NULL, outro INTEGER NOT NULL, state INTEGER NOT NULL,
                request TEXT
            );
            CREATE TABLE IF NOT EXISTS branch_positions(branch TEXT PRIMARY KEY,point TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS settings(id INTEGER PRIMARY KEY CHECK(id=1),speed INTEGER NOT NULL);
            INSERT OR IGNORE INTO settings VALUES(1,100);
            CREATE TABLE IF NOT EXISTS branches(
                branch TEXT PRIMARY KEY,item TEXT NOT NULL,base INTEGER NOT NULL,seq INTEGER NOT NULL,
                mode TEXT NOT NULL,deadline INTEGER NOT NULL,finished INTEGER NOT NULL DEFAULT 0,
                body TEXT,conflict TEXT,candidate TEXT,decision TEXT,receipt TEXT,
                error TEXT,blocked INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS pending_finishes(
                item TEXT PRIMARY KEY,branch TEXT NOT NULL REFERENCES branches(branch) ON DELETE CASCADE,
                request TEXT UNIQUE NOT NULL,point TEXT NOT NULL,revision INTEGER,error TEXT
            );
            CREATE INDEX IF NOT EXISTS progress_item ON branches(item);
            CREATE TABLE IF NOT EXISTS events(
                branch TEXT NOT NULL REFERENCES branches(branch) ON DELETE CASCADE,
                sequence INTEGER NOT NULL,body TEXT NOT NULL,PRIMARY KEY(branch,sequence)
            );"))?;
        Ok(Self(Arc::new(Mutex::new(c))))
    }
    pub fn speed(&self) -> Result<u32> {
        db(self
            .0
            .lock()
            .unwrap()
            .query_row("SELECT speed FROM settings WHERE id=1", [], |r| r.get(0)))
    }
    pub fn set_speed(&self, speed: u32) -> Result<()> {
        db(self
            .0
            .lock()
            .unwrap()
            .execute("UPDATE settings SET speed=? WHERE id=1", [speed]))?;
        Ok(())
    }
    pub fn open_branch(&self, lease: &Lease) -> Result<()> {
        let deadline = OffsetDateTime::parse(&lease.sync_deadline_at, &Rfc3339)
            .map_err(|_| DISK)?
            .unix_timestamp();
        if lease.branch_id.is_nil()
            || lease.initial_base_revision < 0
            || !matches!(lease.branch_mode.as_str(), "progress" | "history_only")
        {
            return Err("同步分支无效");
        }
        db(self.0.lock().unwrap().execute(
            "INSERT INTO branches(branch,item,base,seq,mode,deadline)
            VALUES(?,?,?,1,?,?)",
            params![
                lease.branch_id.to_string(),
                lease.item_id.to_string(),
                lease.initial_base_revision,
                lease.branch_mode,
                deadline
            ],
        ))?;
        Ok(())
    }

    pub fn reopen(&self, lease: &Lease) -> Result<Option<audnext_site::media::Point>> {
        let key = lease.branch_id.to_string();
        let mut c = self.0.lock().unwrap();
        let tx = db(c.transaction())?;
        let existing = db(tx
            .query_row(
                "SELECT item,blocked FROM branches WHERE branch=?",
                [&key],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)),
            )
            .optional())?;
        if let Some((item, blocked)) = existing {
            if item != lease.item_id.to_string() || blocked {
                return Err(DISK);
            }
            db(tx.execute("UPDATE branches SET finished=0 WHERE branch=?", [&key]))?;
            let raw: Option<String> = db(tx
                .query_row(
                    "SELECT point FROM branch_positions WHERE branch=?",
                    [&key],
                    |r| r.get(0),
                )
                .optional())?;
            db(tx.commit())?;
            return raw
                .map(|text| serde_json::from_str(&text).map_err(|_| DISK))
                .transpose();
        }
        drop(tx);
        drop(c);
        self.open_branch(lease)?;
        Ok(None)
    }

    pub fn append(
        &self,
        key: &str,
        entries: &mut [Value],
        finished: bool,
        automatic: Option<super::finish::Automatic>,
    ) -> Result<()> {
        let mut conn = self.0.lock().unwrap();
        let tx = db(conn.transaction())?;
        let mut seq: i64 = db(tx.query_row(
            "SELECT seq FROM branches WHERE branch=? AND finished=0",
            [key],
            |r| r.get(0),
        ))?;
        if let Some(last) = entries.last() {
            // Any new playback for this book supersedes a stale offline finish.
            db(tx.execute("DELETE FROM pending_finishes WHERE item=(SELECT item FROM branches WHERE branch=?)",[key]))?;
            if let Some(end) = automatic {
                db(tx.execute("INSERT INTO pending_finishes(item,branch,request,point,revision)
                    SELECT item,branch,?2,?3,?4 FROM branches WHERE branch=?1 AND mode='progress' AND blocked=0",
                    params![key,Uuid::new_v4().to_string(),last["position"].to_string(),end.revision]))?;
            }
            db(tx.execute(
                "INSERT OR REPLACE INTO branch_positions VALUES(?,?)",
                params![key, last["position"].to_string()],
            ))?;
        }
        for event in entries {
            event["sequence"] = seq.into();
            db(tx.execute(
                "INSERT INTO events VALUES(?,?,?)",
                params![key, seq, event.to_string()],
            ))?;
            seq += 1;
        }
        db(tx.execute(
            "UPDATE branches SET seq=?,finished=? WHERE branch=?",
            params![seq, finished, key],
        ))?;
        db(tx.commit())
    }

    // branch_positions is replaced on every successful journal append. Its
    // row order, unlike the branch creation time or the largest book_ms,
    // also handles an older offline branch being reused or a deliberate rewind.
    pub fn pending_start(
        &self,
        item: Uuid,
        timeline: &crate::playback::Timeline,
    ) -> Result<Option<(audnext_site::media::Point, i64)>> {
        let c = self.0.lock().unwrap();
        let key = item.to_string();
        let conflict: bool = db(c.query_row(
            "SELECT EXISTS(SELECT 1 FROM branches WHERE item=? AND conflict IS NOT NULL)",
            [&key],
            |r| r.get(0),
        ))?;
        if conflict {
            return Err("这本书有不同的续听位置，请到「我的收听 → 进度同步」核对");
        }
        // Filter after choosing the latest position. Never resurrect older
        // unsent events when a newer branch already has a durable receipt.
        let row: Option<(String, i64, bool)> = db(c
            .query_row(
                "SELECT p.point,b.base,b.mode='progress' AND b.blocked=0 AND b.deadline>unixepoch()
             AND EXISTS(SELECT 1 FROM events e WHERE e.branch=b.branch)
             FROM branch_positions p JOIN branches b ON b.branch=p.branch
             WHERE b.item=? ORDER BY p.rowid DESC LIMIT 1",
                [key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional())?;
        let Some((raw, base, true)) = row else {
            return Ok(None);
        };
        let p: audnext_site::media::Point = serde_json::from_str(&raw).map_err(|_| DISK)?;
        let v = timeline.position(p.book_ms);
        Ok((v.media_version_id == p.media_version_id.as_u128()
            && v.track_id == p.track_id.as_u128()
            && v.book_ms == p.book_ms
            && v.track_ms == p.track_ms)
            .then_some((p, base)))
    }

    pub fn branches(&self) -> Result<Vec<Branch>> {
        let c = self.0.lock().unwrap();
        let mut stmt=db(c.prepare("SELECT branch,item,conflict,decision,candidate FROM branches b WHERE blocked=0 AND
            (conflict IS NOT NULL OR body IS NOT NULL OR EXISTS(SELECT 1 FROM events e WHERE e.branch=b.branch)) ORDER BY rowid"))?;
        let rows = db(stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        }))?;
        let mut result = Vec::new();
        for row in rows {
            let (key, item, conflict, decision, snapshot) = db(row)?;
            result.push(Branch {
                key,
                item: item.parse().map_err(|_| DISK)?,
                conflict: conflict.map(|v| v.parse()).transpose().map_err(|_| DISK)?,
                decision,
                snapshot,
            });
        }
        Ok(result)
    }

    pub fn batch(&self, b: &Branch, limit: usize) -> Result<Option<Batch>> {
        let mut c = self.0.lock().unwrap();
        let tx = db(c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate))?;
        let row=db(tx.query_row("SELECT base,deadline,body FROM branches WHERE branch=? AND conflict IS NULL AND blocked=0",
            [&b.key],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,Option<String>>(2)?))).optional())?;
        let Some((base, deadline, saved)) = row else {
            return Ok(None);
        };
        let expired = OffsetDateTime::now_utc().unix_timestamp() >= deadline;
        let recovery = saved.is_some();
        let body = if let Some(body) = saved {
            body
        } else {
            if expired {
                return Err(sync::ARCHIVED);
            }
            let mut events = Vec::new();
            {
                let mut stmt = db(
                    tx.prepare("SELECT body FROM events WHERE branch=? ORDER BY sequence LIMIT ?")
                )?;
                let rows = db(
                    stmt.query_map(params![b.key, limit.clamp(1, 24) as i64], |r| {
                        r.get::<_, String>(0)
                    }),
                )?;
                for r in rows {
                    events.push(parse(&db(r)?)?);
                }
            }
            if events.is_empty() {
                return Ok(None);
            }
            let mut value = json!({"base_revision":base,"batch_id":Uuid::new_v4(),"branch_id":b.key,"events":events});
            value.sort_all_objects();
            let body = value.to_string();
            db(tx.execute(
                "UPDATE branches SET body=? WHERE branch=?",
                params![body, b.key],
            ))?;
            body
        };
        db(tx.commit())?;
        let id = uuid(&parse(&body)?["batch_id"])?;
        Ok(Some(Batch {
            branch: b.key.clone(),
            item: b.item,
            id,
            body,
            recovery,
            expired,
        }))
    }

    pub fn accept(&self, batch: &Batch, r: &Value) -> Result<()> {
        verify(&batch.body, r)?;
        let conflict = r["conflict_id"].as_str();
        let next = r["next_base_revision"].as_i64();
        let last = revision(&r["accepted_through_sequence"])?;
        let mut c = self.0.lock().unwrap();
        let tx = db(c.transaction())?;
        let n = db(tx.execute(
            "UPDATE branches SET body=NULL,receipt=?,base=coalesce(?,base),conflict=?,error=NULL,
            mode=CASE WHEN ? THEN 'history_only' ELSE mode END WHERE branch=? AND body=?",
            params![
                r.to_string(),
                next,
                conflict,
                r["outcome"] == "history_only",
                batch.branch,
                batch.body
            ],
        ))?;
        if n == 1 {
            if r["outcome"] == "history_only" {
                db(tx.execute(
                    "DELETE FROM pending_finishes WHERE branch=?",
                    [&batch.branch],
                ))?;
            }
            db(tx.execute(
                "DELETE FROM events WHERE branch=? AND sequence<=?",
                params![batch.branch, last],
            ))?;
        }
        db(tx.commit())
    }
    pub fn report(&self, key: &str, error: &str) {
        let db = self.0.lock().unwrap();
        if error == sync::ARCHIVED {
            let _ = db.execute(
                "UPDATE pending_finishes SET error=? WHERE branch=?",
                [error, key],
            );
        }
        let _ = db.execute(
            "UPDATE branches SET error=?,blocked=? WHERE branch=?",
            params![error, error == sync::ARCHIVED, key],
        );
    }

    pub fn candidate(&self, key: &str, v: &Value) -> Result<()> {
        db(self.0.lock().unwrap().execute(
            "UPDATE branches SET candidate=?,error=NULL WHERE branch=? AND conflict=?",
            params![v.to_string(), key, uuid(&v["conflict_id"])?.to_string()],
        ))?;
        Ok(())
    }

    pub fn resolve(&self, key: &str, r: &Value) -> Result<()> {
        let id = uuid(&r["conflict_id"])?;
        let mode = r["branch_mode"]
            .as_str()
            .filter(|v| matches!(*v, "progress" | "history_only"))
            .ok_or(BAD_RECEIPT)?;
        let next = revision(&r["next_base_revision"])?;
        if r["state"] != "resolved" {
            return Err(BAD_RECEIPT);
        }
        let mut db_lock = self.0.lock().unwrap();
        let tx = db(db_lock.transaction())?;
        let updated=db(tx.execute("UPDATE branches SET mode=?,base=?,conflict=NULL,candidate=NULL,decision=NULL,error=NULL
            WHERE branch=? AND conflict=?",params![mode,next,key,id.to_string()]))?;
        if updated == 1 && mode == "history_only" {
            db(tx.execute("DELETE FROM pending_finishes WHERE branch=?", [key]))?;
            // Preserve the chosen site position for an immediate offline restart.
            // Do not repurpose the original branch's event coordinates.
            if db(tx.table_exists(None, "downloads"))?
                && let Some(progress) = r.get("progress")
            {
                let item = uuid(&progress["item_id"])?;
                if progress["position"].is_null() {
                    db(tx.execute(
                        "UPDATE downloads SET position=0 WHERE item=?1 AND EXISTS(
                        SELECT 1 FROM branches WHERE item=?1 AND branch=?2)",
                        params![item.to_string(), key],
                    ))?;
                } else if let Ok(pos) = serde_json::from_value::<audnext_site::media::Point>(
                    progress["position"].clone(),
                ) {
                    db(tx.execute("UPDATE downloads SET position=?1 WHERE item=?2 AND version=?3 AND ?1 BETWEEN 0 AND duration
                        AND EXISTS(SELECT 1 FROM branches WHERE item=?2 AND branch=?4)",
                        params![pos.book_ms,item.to_string(),pos.media_version_id.to_string(),key]))?;
                }
            }
        }
        db(tx.commit())
    }

    pub fn decision(&self, key: &str, snapshot: &str, choice: &str) -> Result<()> {
        let candidate = parse(snapshot)?;
        let version = uuid(&candidate["current_media_version_id"])?;
        let body = json!({"choice":choice,"expected_revision":revision(&candidate["current"]["revision"])?,"expected_media_version_id":version});
        let value = json!({"id":Uuid::new_v4(),"body":body});
        let n=db(self.0.lock().unwrap().execute("UPDATE branches SET decision=?,error=NULL WHERE branch=? AND candidate=? AND decision IS NULL",
            params![value.to_string(),key,snapshot]))?;
        if n != 1 {
            return Err(STALE);
        }
        Ok(())
    }
    pub fn reset_choice(&self, key: &str) -> Result<()> {
        db(self.0.lock().unwrap().execute(
            "UPDATE branches SET decision=NULL,candidate=NULL WHERE branch=?",
            [key],
        ))?;
        Ok(())
    }
}
