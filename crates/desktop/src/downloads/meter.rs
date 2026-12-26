//! Estimate throughput from newly written network chunks. Existing partials,
//! verified local files and subsequent playback reservations add no bytes.
use super::*;
use std::{collections::VecDeque, sync::Mutex};

#[derive(Default)]
pub(super) struct Meter(Mutex<Option<Window>>);

struct Window {
    item: Uuid,
    remaining: u64,
    received: u64,
    samples: VecDeque<(Instant, u64)>,
}

impl Window {
    fn record(&mut self, start: Instant, end: Instant, bytes: u64) {
        if self.samples.is_empty() {
            self.samples.push_back((start, 0));
        }
        self.received = self.received.saturating_add(bytes);
        self.remaining = self.remaining.saturating_sub(bytes);
        self.samples.push_back((end, self.received));
        while self.samples.len() > 2
            && (self.samples.len() > 256 || end.duration_since(self.samples[1].0).as_secs() >= 8)
        {
            self.samples.pop_front();
        }
    }
    fn summary(&self, now: Instant) -> Option<String> {
        let &(first, prior) = self.samples.front()?;
        let &(last, count) = self.samples.back()?;
        if self.remaining == 0 {
            return Some("正在校验".into());
        }
        if now.duration_since(last).as_secs() >= 12 {
            return Some("等待数据".into());
        }
        let elapsed = now.duration_since(first).as_millis();
        if elapsed < 250 {
            return None;
        }
        let speed = (u128::from(count - prior) * 1000 / elapsed).clamp(1, i64::MAX as u128) as i64;
        let rate = if speed < 1024 {
            format!("{speed} B")
        } else {
            size(speed)
        };
        let seconds = self.remaining.div_ceil(speed as u64);
        let eta = match seconds {
            0..=59 => format!("{seconds} 秒"),
            60..=3599 => format!("{} 分", seconds.div_ceil(60)),
            3600..=86399 => format!("{} 小时 {} 分", seconds / 3600, seconds % 3600 / 60),
            _ => "超过一天".into(),
        };
        Some(format!("{rate}/s · 约剩 {eta}"))
    }
}
impl Meter {
    pub fn begin(&self, item: Uuid, remaining: u64) {
        *self.0.lock().unwrap() = Some(Window {
            item,
            remaining,
            received: 0,
            samples: VecDeque::new(),
        });
    }
    pub fn record(&self, start: Instant, bytes: usize) {
        if let Some(w) = self.0.lock().unwrap().as_mut() {
            w.record(start, Instant::now(), bytes as u64)
        }
    }
    pub fn clear(&self) {
        *self.0.lock().unwrap() = None
    }
    pub fn description(&self) -> Option<(Uuid, String)> {
        let guard = self.0.lock().unwrap();
        let w = guard.as_ref()?;
        Some((w.item, w.summary(Instant::now())?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn speed_uses_only_new_data_and_expires_when_stalled() {
        let at = Instant::now();
        let mut w = Window {
            item: Uuid::new_v4(),
            remaining: 3 * 1024 * 1024,
            received: 0,
            samples: VecDeque::new(),
        };
        assert!(w.summary(at).is_none());
        let second = Duration::from_secs(1);
        w.record(at, at + second, 1024 * 1024);
        assert_eq!(w.summary(at + second).unwrap(), "1.0 MB/s · 约剩 2 秒");
        assert_eq!(w.summary(at + second * 15).unwrap(), "等待数据");
        for _ in 0..300 {
            w.record(at + second * 15, at + second * 16, 1)
        }
        assert!(w.samples.len() <= 256);
        w.record(at + second * 16, at + second * 17, 2 * 1024 * 1024);
        assert_eq!(w.summary(at + second * 17).unwrap(), "正在校验");
    }
}
