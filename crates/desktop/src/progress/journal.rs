use super::*;
use crate::playback::Timeline;
use audnext_site::media::Point;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Clone, Copy)]
pub(crate) enum Action {
    Checkpoint,
    Pause,
    Resume,
    Seek(i64),
    Stop,
    Complete,
}
#[derive(Clone, Copy)]
pub(crate) struct Mark {
    pub at: i64,
    pub rendered: u64,
    pub action: Action,
}

pub(crate) struct Journal {
    log: Log,
    key: String,
    session: Uuid,
    device: Uuid,
    item: Uuid,
    version: Uuid,
    last: Point,
    elapsed: u64,
    rate: u32,
    started: bool,
}

fn location(t: &Timeline, ms: i64) -> Point {
    let pos = t.position(ms);
    Point {
        book_ms: pos.book_ms,
        track_ms: pos.track_ms,
        media_version_id: Uuid::from_u128(pos.media_version_id),
        track_id: Uuid::from_u128(pos.track_id),
    }
}

impl Journal {
    pub fn open(log: Log, lease: &Lease, t: &Timeline, rate: u32) -> Result<Self> {
        Self::prepare(log, lease, t, rate, false)
    }
    pub fn offline(log: Log, lease: &Lease, t: &Timeline, rate: u32) -> Result<Self> {
        Self::prepare(log, lease, t, rate, true)
    }
    fn prepare(log: Log, lease: &Lease, t: &Timeline, rate: u32, local: bool) -> Result<Self> {
        let last = if log.enabled && local {
            log.store.reopen(lease)?.unwrap_or(lease.start_position)
        } else {
            lease.start_position
        };
        let p = location(t, last.book_ms);
        if p.track_id != last.track_id
            || p.media_version_id != last.media_version_id
            || p.track_ms != last.track_ms
            || p.book_ms != last.book_ms
            || p.media_version_id != lease.media_version_id
        {
            return Err("同步起始位置无效");
        }
        if log.enabled && !local {
            log.store.open_branch(lease)?;
        }
        Ok(Self {
            log,
            key: lease.branch_id.to_string(),
            session: lease.session_id,
            device: lease.device_id,
            item: lease.item_id,
            version: lease.media_version_id,
            last,
            elapsed: 0,
            rate,
            started: false,
        })
    }

    pub fn last_ms(&self) -> i64 {
        self.last.book_ms
    }
    fn event(&self, action: &str, p: Point) -> Value {
        json!({"action":action,"event_id":Uuid::new_v4(),"session_id":self.session,"device_id":self.device,
            "item_id":self.item,"media_version_id":self.version,"position":p,
            "client_at":OffsetDateTime::now_utc().format(&Rfc3339).ok()})
    }

    /// 'rendered' counts consumed PCM frames, including actual encoded silence
    /// but excluding device underruns. Round the running total, never each buffer.
    pub fn mark(&mut self, t: &Timeline, m: Mark) -> Result<()> {
        if !self.log.enabled {
            return Ok(());
        }
        let total = m.rendered.saturating_mul(1000) / u64::from(self.rate);
        let heard = total.saturating_sub(self.elapsed);
        let mut events = Vec::new();
        if !self.started && m.rendered != 0 {
            events.push(self.event("play", self.last));
            self.started = true;
        }
        if heard > 0 && m.at > self.last.book_ms {
            let begin = self.last.book_ms;
            let mut emitted = 0;
            while emitted < heard {
                let n = (heard - emitted).min(120_000);
                emitted += n;
                let at = begin + ((m.at - begin) as i128 * emitted as i128 / heard as i128) as i64;
                let p = location(t, at);
                if p.book_ms <= self.last.book_ms {
                    continue;
                }
                let mut e = self.event("listen", p);
                e["interval_start"] = json!(self.last);
                e["listened_ms"] = n.into();
                events.push(e);
                self.last = p;
            }
            self.elapsed = total;
        }
        let finished = matches!(m.action, Action::Stop | Action::Complete);
        let complete = matches!(m.action, Action::Complete)
            && self.started
            && m.at == t.position(i64::MAX).book_ms;
        if complete && self.last.book_ms != m.at {
            self.last = location(t, m.at);
            events.push(self.event("seek", self.last));
        }
        match m.action {
            Action::Seek(dest) => {
                self.last = location(t, dest);
                self.elapsed = total;
                events.push(self.event("seek", self.last));
            }
            Action::Pause if self.started => events.push(self.event("pause", self.last)),
            Action::Resume if self.started => events.push(self.event("play", self.last)),
            Action::Stop | Action::Complete if self.started => {
                events.push(self.event("stop", self.last))
            }
            _ => {}
        }
        if !events.is_empty() || finished {
            let end = complete.then_some(super::finish::Automatic {
                revision: self.log.completion_revision,
            });
            self.log
                .store
                .append(&self.key, &mut events, finished, end)?;
            if !events.is_empty() {
                let _ = self.log.tx.send(Signal::Wake);
            }
        }
        Ok(())
    }
}
