//! Download controls operate on specific local versions. Requeueing never
//! grants new permissions. The transfer worker checks each item on the site.
use super::*;

const CHANGED: &str = "下载任务已变化，请刷新列表";
pub(crate) const PAGE: usize = 16;
pub(crate) type Plan<'a> = (Uuid, Option<Uuid>, &'a str);
pub(crate) struct Task {
    pub id: Uuid,
    pub version: Uuid,
    pub title: String,
    pub info: String,
    pub status: Status,
}
pub(crate) struct Candidate {
    pub task: Task,
    pub due: bool,
    identity: (i64, i64),
}
pub(crate) struct Tasks {
    pub rows: Vec<Task>,
    pub paused: u32,
    pub failed: u32,
    pub pending: u32,
    pub total: usize,
    pub page: usize,
}
impl Manager {
    pub fn schedule(&self, planned: &[Plan<'_>]) -> Result<usize> {
        if !self.enabled {
            return Err(download::DENIED);
        }
        // A row with empty detail is a request only, not a local grant. The
        // worker fills and pins it before fetching a manifest or opening files.
        let mut conn = self.catalog.database.lock().unwrap();
        let tx = db(conn.transaction())?;
        let mut count = 0;
        let queued = now();
        for (id, expected, title) in planned {
            if id.is_nil() || expected.is_some_and(|v| v.is_nil()) {
                return Err(CHANGED);
            }
            count += db(tx.execute(
                "INSERT INTO downloads(item,version,title,credits,detail,state,queued)
                 VALUES(?1,?2,?3,'','',1,?4) ON CONFLICT(item) DO NOTHING",
                params![
                    id.to_string(),
                    expected.unwrap_or_default().to_string(),
                    title,
                    queued
                ],
            ))?;
        }
        db(tx.commit())?;
        if count > 0 {
            self.wake()?;
        }
        Ok(count)
    }
    pub fn space(&self) -> Option<String> {
        fs4::available_space(&self.catalog.root)
            .ok()
            .map(|n| size(n.min(i64::MAX as u64) as i64))
    }
    pub fn tasks(&self, filter: i64, page: usize) -> Result<Tasks> {
        let now = now();
        let (condition, order) = match filter {
            0 => (
                "1",
                "CASE state WHEN 2 THEN 0 WHEN 1 THEN 1 WHEN 5 THEN 2 WHEN 6 THEN 3 WHEN 3 THEN 4 ELSE 5 END, CASE WHEN state=1 THEN queued ELSE -queued END, rowid",
            ),
            1 => (
                "state IN(1,2,3,5)",
                "CASE state WHEN 2 THEN 0 WHEN 1 THEN 1 WHEN 5 THEN 2 ELSE 3 END,queued,rowid",
            ),
            2 => (
                "state=6 OR (state=4 AND (until<=?1+259200 OR checked>?1+300))",
                "until,rowid",
            ),
            3 => ("1", "bytes DESC,rowid"),
            _ => return Err(CHANGED),
        };
        let c = self.catalog.database.lock().unwrap();
        let (pending,paused,failed,total):(u32,u32,u32,u32)=db(c.query_row(
            &format!("SELECT count(*) FILTER (WHERE state IN(1,2)),count(*) FILTER (WHERE state=3),count(*) FILTER (WHERE state=5),
                      count(*) FILTER (WHERE {condition}) FROM downloads WHERE ?1 IS NOT NULL"),[now],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))))?;
        let total = total as usize;
        let page = page.min(total.saturating_sub(1) / PAGE);
        let mut stmt = db(c.prepare(&format!(
            "SELECT {},item,version,title FROM downloads WHERE {condition}
            ORDER BY {order} LIMIT ?2 OFFSET ?3",
            store::FIELDS
        )))?;
        let mut rows = Vec::new();
        for row in db(
            stmt.query_map(params![now, PAGE as i64, (page * PAGE) as i64], |r| {
                let (status, reason) = store::status(r)?;
                Ok((
                    r.get::<_, String>("item")?,
                    r.get::<_, String>("version")?,
                    r.get("title")?,
                    status,
                    reason,
                ))
            }),
        )? {
            let (item, version, title, status, reason) = db(row)?;
            let id = item.parse().map_err(|_| CORRUPT)?;
            rows.push(Task {
                id,
                version: version.parse().map_err(|_| CORRUPT)?,
                title,
                info: self.task_label(id, status, &reason),
                status,
            });
        }
        Ok(Tasks {
            rows,
            paused,
            failed,
            pending,
            total,
            page,
        })
    }
    // These rows cannot be touched by the transfer worker. Capture their
    // identities once so a refresh, requeue or replacement invalidates review.
    pub fn candidates(&self, renew: bool, excluded: Option<Uuid>) -> Result<Vec<Candidate>> {
        if renew && !self.enabled {
            return Err(download::DENIED);
        }
        let (condition, order) = if renew {
            ("state=4", "until,rowid")
        } else {
            ("state IN(3,4,5,6)", "bytes DESC,rowid")
        };
        let conn = self.catalog.database.lock().unwrap();
        let mut stmt=db(conn.prepare(&format!(
            "SELECT {},item,version,substr(title,1,320),rowid,queued FROM downloads WHERE {condition} AND item<>? ORDER BY {order}",store::FIELDS)))?;
        let mut rows = db(stmt.query([excluded.map(|v| v.to_string()).unwrap_or_default()]))?;
        let mut result = vec![];
        let deadline = now() + 3 * 86400;
        while let Some(r) = db(rows.next())? {
            let (status, reason) = db(store::status(r))?;
            let uuid = |column| {
                db(r.get::<_, String>(column))?
                    .parse::<Uuid>()
                    .map_err(|_| CORRUPT)
            };
            result.push(Candidate {
                task: Task {
                    id: uuid(9)?,
                    version: uuid(10)?,
                    title: db(r.get(11))?,
                    info: store::display(status, &reason),
                    status,
                },
                due: renew && (status.state == EXPIRED || status.until <= deadline),
                identity: (db(r.get(12))?, db(r.get(13))?),
            });
        }
        Ok(result)
    }

    pub fn apply_candidate(&self, c: &Candidate, renew: bool) -> Result<()> {
        let t = &c.task;
        let stored = if t.status.state == EXPIRED {
            READY
        } else {
            t.status.state
        };
        let same:bool=db(self.catalog.database.lock().unwrap().query_row(
            "SELECT EXISTS(SELECT 1 FROM downloads WHERE item=? AND version=? AND rowid=? AND queued=?
             AND state=? AND bytes=? AND until=? AND state IN(3,4,5,6))",
            params![t.id.to_string(),t.version.to_string(),c.identity.0,c.identity.1,stored,t.status.bytes,t.status.until],|r|r.get(0)))?;
        if !same {
            return Err(CHANGED);
        }
        self.edit(
            if renew {
                "transfers.renew"
            } else {
                "transfers.remove"
            },
            t.id,
            t.version,
        )
    }
    fn wake(&self) -> Result<()> {
        self.tx.send(()).map_err(|_| DISK)
    }
    pub fn batch(&self, op: &str) -> Result<usize> {
        let statement = match op {
            "transfers.pause_all" => "UPDATE downloads SET state=3,message='' WHERE state IN(1,2)",
            "transfers.resume_all" if self.enabled => {
                "UPDATE downloads SET state=1,message='' WHERE state=3"
            }
            "transfers.retry_all" if self.enabled => {
                "UPDATE downloads SET state=1,message='' WHERE state=5"
            }
            _ => return Err(CHANGED),
        };
        let count = db(self.catalog.database.lock().unwrap().execute(statement, []))?;
        if count > 0 && op != "transfers.pause_all" {
            self.wake()?;
        }
        Ok(count)
    }
    pub fn edit(&self, op: &str, id: Uuid, version: Uuid) -> Result<()> {
        if self.catalog.version(id)? != version {
            return Err(CHANGED);
        }
        let state = self.catalog.get(id)?.0.state;
        match op {
            "transfers.pause" => self.catalog.pause(id),
            "transfers.next" if state == QUEUED => {
                let n=db(self.catalog.database.lock().unwrap().execute("UPDATE downloads SET queued=(SELECT min(queued)-1 FROM downloads WHERE state=1) WHERE item=? AND state=1",[id.to_string()]))?;
                if n == 0 {
                    return Err(CHANGED);
                }
                self.wake()
            }
            "transfers.resume" if self.enabled && matches!(state, PAUSED | FAILED | DENIED) => {
                let n = db(self.catalog.database.lock().unwrap().execute(
                    "UPDATE downloads SET state=1,queued=?,message='' WHERE item=? AND state=?",
                    params![now(), id.to_string(), state],
                ))?;
                if n == 0 {
                    return Err(CHANGED);
                }
                self.wake()
            }
            "transfers.remove" if state != 0 && !matches!(state, QUEUED | RUNNING) => {
                self.remove(id)
            }
            "transfers.renew" if self.enabled && matches!(state, READY | EXPIRED) => {
                let result = self.refresh_license(id, version);
                if let Err(e) = result
                    && (download::denied(e) || e == download::CHANGED)
                {
                    let _ = self.catalog.step(id, READY, DENIED, e);
                }
                result
            }
            _ => Err(CHANGED),
        }
    }
    fn refresh_license(&self, id: Uuid, version: Uuid) -> Result<()> {
        let link = self.link.as_ref().ok_or(download::DENIED)?;
        let current = self.catalog.manifest(id)?.ok_or(CORRUPT)?;
        let book = link.call(async |s| {
            let book = s.album(id).await?;
            if !s.download_allowed(&book) {
                return Err(download::DENIED);
            }
            if book.media_version_id != Some(version) {
                return Err(download::CHANGED);
            }
            Ok(book)
        })?;
        let fresh = link.refresh(&book)?;
        if !fresh.compatible(&current) {
            return Err(download::CHANGED);
        }
        let total = fresh.validate(id, book.timeline.as_ref().ok_or(CORRUPT)?)?;
        self.catalog.save_manifest(id, &fresh, total, now())
    }
}
