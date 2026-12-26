//! Cost is process-wide. The "unmetered only" choice belongs to a single
//! account. Native path callbacks never acquire a reader, database or session.
use super::*;
use std::sync::{Mutex, Weak, atomic::AtomicI32};

const UNKNOWN: i32 = 0;
const FREE: i32 = 1;
const LIMITED: i32 = 2;
const DISCONNECTED: i32 = 3;

static COST: AtomicI32 = AtomicI32::new(UNKNOWN);
static QUEUES: Mutex<Vec<Weak<Gate>>> = Mutex::new(Vec::new());
pub(super) const WAITING: &str = "等待网络条件满足";

pub struct Gate {
    unmetered_only: AtomicBool,
    wake: mpsc::Sender<()>,
}

pub fn update(cost: i32) {
    let cost = match cost {
        FREE | LIMITED | DISCONNECTED => cost,
        _ => UNKNOWN,
    };
    if COST.swap(cost, Ordering::AcqRel) != cost {
        QUEUES.lock().unwrap().retain(|weak| {
            if let Some(gate) = weak.upgrade() {
                let _ = gate.wake.send(());
                true
            } else {
                false
            }
        });
    }
}
pub fn unmetered() -> bool {
    COST.load(Ordering::Acquire) == FREE
}

pub fn description() -> &'static str {
    match COST.load(Ordering::Acquire) {
        FREE => "非计费网络",
        LIMITED => "计费或低数据模式",
        DISCONNECTED => "网络未连接",
        _ => "未能识别网络费用",
    }
}

fn waiting(cost: i32, restricted: bool) -> Option<&'static str> {
    match cost {
        DISCONNECTED => Some("等待网络连接"),
        LIMITED if restricted => Some("等待非计费网络"),
        UNKNOWN if restricted => Some("等待确认非计费网络"),
        _ => None,
    }
}

impl Gate {
    pub(super) fn new(wake: mpsc::Sender<()>) -> Arc<Self> {
        let gate = Arc::new(Self {
            unmetered_only: AtomicBool::new(false),
            wake,
        });
        let mut queues = QUEUES.lock().unwrap();
        queues.retain(|q| q.strong_count() != 0);
        queues.push(Arc::downgrade(&gate));
        gate
    }
    pub fn restrict(&self, value: bool) {
        if self.unmetered_only.swap(value, Ordering::AcqRel) != value {
            let _ = self.wake.send(());
        }
    }
    pub fn restricted(&self) -> bool {
        self.unmetered_only.load(Ordering::Acquire)
    }
    pub fn reason(&self) -> Option<&'static str> {
        waiting(COST.load(Ordering::Acquire), self.restricted())
    }
    pub(super) fn check(&self) -> Result<()> {
        if self.reason().is_some() {
            return Err(WAITING);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_cost_is_not_an_unmetered_grant() {
        for cost in [UNKNOWN, LIMITED] {
            assert!(waiting(cost, true).is_some());
            assert!(waiting(cost, false).is_none());
        }
        for restricted in [true, false] {
            assert!(waiting(DISCONNECTED, restricted).is_some());
            assert!(waiting(FREE, restricted).is_none());
        }
    }
}
