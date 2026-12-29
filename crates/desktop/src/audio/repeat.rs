//! Repetition always uses absolute book coordinates. It can span files and
//! chapters, but cannot escape the current entry in selected-track mode.
use super::{Flow, Player, Result};

#[derive(Debug, Clone, Copy)]
pub(super) struct Segment {
    pub start: i64,
    pub end: i64,
    pub count: u32,
    pub pass: u32,
}
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub(crate) struct Repeat {
    pub start: i64,
    pub end: i64,
    pub chapter_start: i64,
    pub chapter_end: i64,
    pub lower: i64,
    pub upper: i64,
    pub count: u32,
    pub current: u32,
}
impl Segment {
    fn covers(self, at: i64) -> bool {
        at >= self.start && at < self.end
    }
}
impl Flow {
    pub(super) fn leave_repeat(&mut self, at: i64) {
        if self.repeat.is_some_and(|s| !s.covers(at)) {
            self.repeat = None;
        }
    }
    pub(super) fn repeat_at(&mut self, at: i64) -> bool {
        let Some(mut repeat) = self.repeat else {
            return false;
        };
        if at < repeat.end {
            return false;
        }
        if repeat.count > 0 && repeat.pass >= repeat.count {
            self.repeat = None;
            // An intro or chapter boundary exactly at B still applies on
            // the final pass. Never replay a cut inside the chosen segment.
            self.schedule.plan(repeat.end.saturating_sub(1));
            return false;
        }
        repeat.pass = repeat.pass.saturating_add(1);
        self.repeat = Some(repeat);
        self.jump(repeat.start);
        true
    }
}
impl Player {
    pub fn repeat_info(&self) -> Repeat {
        let f = self.control.flow.lock().unwrap();
        if f.ended || f.error.is_some() {
            return Repeat::default();
        }
        let (lower, upper) = f.selection.unwrap_or((0, self.duration));
        let (a, b) = f.schedule.chapter(f.position).unwrap_or((lower, upper));
        let mut info = Repeat {
            lower,
            upper,
            chapter_start: a.max(lower),
            chapter_end: b.min(upper),
            ..Default::default()
        };
        if let Some(segment) = f.repeat {
            info.start = segment.start;
            info.end = segment.end;
            info.count = segment.count;
            info.current = segment.pass;
        }
        info
    }

    pub fn set_repeat(&self, start: i64, end: i64, count: u32) -> Result<()> {
        let mut f = self.control.flow.lock().unwrap();
        if f.ended || f.error.is_some() {
            return Err("播放已结束");
        }
        if start == -1 && end == -1 {
            f.repeat = None;
            let pos = f.position;
            f.schedule.plan(pos);
            return Ok(());
        }
        if f.disconnected {
            return Err("请先选择可用的音频设备");
        }
        if !matches!(count, 0 | 2 | 3 | 5 | 10)
            || start < 0
            || end > self.duration
            || end.saturating_sub(start) < 2000
        {
            return Err("复听片段至少 2 秒，次数可选 2、3、5、10 或循环");
        }
        if f.selection.is_some_and(|(a, b)| start < a || end > b) {
            return Err("选集连播时只能复听当前音频中的片段");
        }
        f.schedule.cancel_chapter_stop();
        f.repeat = Some(Segment {
            start,
            end,
            count,
            pass: 1,
        });
        f.manual(start);
        f.resume();
        self.control.wake();
        Ok(())
    }
}
