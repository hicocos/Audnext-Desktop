//! Completion has its own site revision. A natural end is only a candidate
//! until every event is durable, the branch still owns progress and the site
//! reports exactly the same book, edition, track, position and base revision.
use super::*;
use audnext_site::media::Point;
use rusqlite::params;
const CHANGED: &str = "完听状态已变化，请在专辑详情重新核对";

pub(super) struct Automatic {
    pub revision: Option<i64>,
}
pub(super) struct Pending {
    item: Uuid,
    request: Uuid,
    position: Point,
    base: i64,
    revision: Option<i64>,
}

impl Store {
    pub(super) fn eligible_finishes(&self) -> Result<Vec<Pending>> {
        let c = self.0.lock().unwrap();
        let mut query=c.prepare(
            "SELECT f.item,f.request,f.point,b.base,f.revision FROM pending_finishes f
             JOIN branches b ON b.branch=f.branch AND b.item=f.item
             JOIN branch_positions p ON p.branch=f.branch AND p.point=f.point
             WHERE f.error IS NULL AND b.finished=1 AND b.mode='progress' AND b.blocked=0
               AND b.conflict IS NULL AND b.body IS NULL AND b.error IS NULL
               AND NOT EXISTS (SELECT 1 FROM branches s WHERE s.item=f.item AND
                   (s.conflict IS NOT NULL OR EXISTS(SELECT 1 FROM events e WHERE e.branch=s.branch)))
             ORDER BY f.rowid LIMIT 12"
        ).map_err(|_|DISK)?;
        let mut rows = query.query([]).map_err(|_| DISK)?;
        let mut result = vec![];
        while let Some(r) = rows.next().map_err(|_| DISK)? {
            let uuid = |n: usize| {
                r.get::<_, String>(n)
                    .map_err(|_| DISK)?
                    .parse()
                    .map_err(|_| DISK)
            };
            let position: Point = serde_json::from_str(&r.get::<_, String>(2).map_err(|_| DISK)?)
                .map_err(|_| DISK)?;
            result.push(Pending {
                item: uuid(0)?,
                request: uuid(1)?,
                position,
                base: r.get(3).map_err(|_| DISK)?,
                revision: r.get(4).map_err(|_| DISK)?,
            })
        }
        Ok(result)
    }
    fn forget_finish(&self, key: Uuid) -> Result<()> {
        self.0
            .lock()
            .unwrap()
            .execute(
                "DELETE FROM pending_finishes WHERE request=?",
                [key.to_string()],
            )
            .map_err(|_| DISK)?;
        Ok(())
    }
}

impl Service {
    pub fn dismiss_finish(&self, request: Uuid) -> Result<()> {
        let count = self
            .log
            .store
            .0
            .lock()
            .unwrap()
            .execute(
                "DELETE FROM pending_finishes WHERE request=? AND error IS NOT NULL",
                [request.to_string()],
            )
            .map_err(|_| DISK)?;
        if count != 1 {
            return Err(CHANGED);
        }
        Ok(())
    }
}

impl Worker {
    pub(super) fn upload_finishes(&self) {
        let Ok(list) = self.store.eligible_finishes() else {
            return;
        };
        for pending in list {
            if self.closing.load(Ordering::Acquire) {
                return;
            }
            if let Err(e) = self.finish_one(&pending) {
                if audnext_site::download::unavailable(e)
                    || e == audnext_site::lan::PAUSED
                    || !self.call(async |s| Ok(s.is_active())).unwrap_or(false)
                    || e == DISK
                    || e == "请求过于频繁，请稍后再试"
                {
                    break;
                }
                let _ = self.store.0.lock().unwrap().execute(
                    "UPDATE pending_finishes SET error=? WHERE request=?",
                    params![e, pending.request.to_string()],
                );
            }
        }
    }
    fn finish_one(&self, p: &Pending) -> Result<()> {
        let progress = self
            .rt
            .block_on(MediaReader::new(&self.session).download_bookmark(p.item))?;
        if progress.position != Some(p.position) || progress.revision != p.base {
            return self.store.forget_finish(p.request);
        }
        let current = self.call(async |s| s.completion(p.item, None).await)?;
        if current.completed {
            return self.store.forget_finish(p.request);
        }
        if p.revision.is_some_and(|r| r != current.revision) {
            return Err(CHANGED);
        }
        if self.closing.load(Ordering::Acquire) {
            return Ok(());
        }
        self.call(async |s| {
            // A manual choice shares this session lock. Pin the exact revision
            // and request id before sending. A lost response is safe to retry.
            let changed = self
                .store
                .0
                .lock()
                .unwrap()
                .execute(
                    "UPDATE pending_finishes SET revision=?1 WHERE request=?2 AND error IS NULL
                  AND (revision IS NULL OR revision=?1)",
                    params![current.revision, p.request.to_string()],
                )
                .map_err(|_| DISK)?;
            if changed != 1 {
                return Ok(());
            }
            s.set_completion(p.item, current.revision, true, p.request)
                .await?;
            self.store.forget_finish(p.request)
        })
    }
}
