//! Per-account listening on this device, independent of server receipts.
//! Store no titles or raw events. At most thirty days of daily totals.
use super::*;
use rusqlite::params;
use time::OffsetDateTime;
const DAY: i64 = 86_400_000;
const OFFSET: i64 = 8 * 3600 * 1000;
fn now() -> i64 {
    (OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64 + OFFSET
}

pub(crate) struct Meter {
    log: Log,
    rate: u32,
    item: Uuid,
    previous: u64,
}
impl Meter {
    pub fn new(log: &Log, item: Uuid, rate: u32) -> Self {
        Self {
            log: log.clone(),
            rate,
            item,
            previous: 0,
        }
    }
    pub fn record(&mut self, frames: u64) {
        let total = frames.saturating_mul(1000) / self.rate as u64;
        let delta = total.saturating_sub(self.previous);
        if !self.log.enabled || delta == 0 {
            return;
        }
        self.previous = total;
        let end = now();
        let day = end.div_euclid(DAY);
        let current = (delta as i64).min(end.rem_euclid(DAY));
        let mut db = self.log.store.0.lock().unwrap();
        let Ok(tx) = db.transaction() else { return };
        for (d, ms) in [(day, current), (day - 1, delta as i64 - current)] {
            if ms > 0
                && tx
                    .execute(
                        "INSERT INTO local_days VALUES(?,?,?)
                ON CONFLICT(day,item) DO UPDATE SET ms=ms+excluded.ms",
                        params![d, self.item.to_string(), ms],
                    )
                    .is_err()
            {
                return;
            }
        }
        let _ = tx.execute("DELETE FROM local_days WHERE day<?", [day - 29]);
        let _ = tx.commit();
    }
}

pub(crate) struct Totals {
    pub count: i64,
    pub total: i64,
    pub days: Vec<(String, i64, i64)>,
}
impl Service {
    pub fn local_listening(&self, days: i64) -> Result<Totals> {
        let day = now().div_euclid(DAY);
        let db = self.log.store.0.lock().unwrap();
        let (total,count)=db.query_row("SELECT COALESCE(sum(ms),0),count(DISTINCT item) FROM local_days WHERE day BETWEEN ? AND ?",
            [day-days+1,day],|r|Ok((r.get(0)?,r.get(1)?))).map_err(|_|DISK)?;
        let mut stmt=db.prepare("SELECT day,sum(ms),count(*) FROM local_days WHERE day BETWEEN ? AND ? GROUP BY day ORDER BY day DESC")
            .map_err(|_|DISK)?;
        let mut result = Totals {
            count,
            total,
            days: vec![],
        };
        let values = stmt
            .query_map([day - days + 1, day], |r| {
                Ok((r.get::<_, i64>(0)?, r.get(1)?, r.get(2)?))
            })
            .map_err(|_| DISK)?;
        for row in values {
            let (d, ms, books) = row.map_err(|_| DISK)?;
            let date = OffsetDateTime::from_unix_timestamp(d * 86400)
                .map_err(|_| DISK)?
                .date();
            result.days.push((date.to_string(), ms, books));
        }
        Ok(result)
    }
}
