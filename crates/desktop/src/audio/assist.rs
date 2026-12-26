//! All boundaries are on the original book timeline. Neither prefetch nor
//! a UI refresh advances the clock used to decide what has actually played.
use super::{Action, Duration, Flow, Instant, Player, Result};
use audnext_site::{media::Layout, skip::Rule};

#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct Sleep {
    pub mode: i32, // off, elapsed, chapter, expired
    pub seconds: u32,
    pub end_ms: i64,
    pub chapters: u32,
    pub finish_chapter: i32,
    pub fade_seconds: u32,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Timer {
    deadline: Option<Instant>,
    end: Option<i64>,
    finish: bool,
    fade: u32,
    fired: bool,
    at_boundary: bool,
}
#[derive(Clone, Copy, Debug)]
struct Region {
    start: i64,
    end: i64,
}
#[derive(Default)]
pub(super) struct Schedule {
    regions: Vec<Region>,
    rule: Rule,
    pub timer: Timer,
    next: Option<(i64, i64)>, // trigger and destination
}
impl Schedule {
    pub(super) fn new(layout: &Layout, rule: Rule, timer: Timer) -> Self {
        let mut regions = Vec::new();
        let mut last = 0;
        for ch in &layout.chapters {
            if ch.start_ms >= last && ch.end_ms > ch.start_ms && ch.end_ms <= layout.duration_ms {
                regions.push(Region {
                    start: ch.start_ms,
                    end: ch.end_ms,
                });
                last = ch.end_ms;
            }
        }
        if regions.is_empty() {
            regions.extend(layout.tracks.iter().map(|t| Region {
                start: t.offset_ms,
                end: t.offset_ms + t.duration_ms,
            }));
        }
        Self {
            regions,
            rule,
            timer,
            next: None,
        }
    }
    fn index(&self, at: i64) -> usize {
        self.regions.partition_point(|c| c.end <= at)
    }
    fn fits(&self, c: Region) -> bool {
        i64::from(self.rule.intro_seconds + self.rule.outro_seconds) * 1000 < c.end - c.start
    }
    fn intro(&self, at: i64) -> i64 {
        if let Some(&c) = self.regions.get(self.index(at))
            && at == c.start
            && self.fits(c)
        {
            at + i64::from(self.rule.intro_seconds) * 1000
        } else {
            at
        }
    }
    fn plan(&mut self, at: i64) {
        self.next = None;
        if self.rule.intro_seconds == 0 && self.rule.outro_seconds == 0 {
            return;
        }
        for &c in &self.regions[self.index(at)..] {
            if !self.fits(c) {
                continue;
            }
            if at < c.start && self.rule.intro_seconds > 0 {
                self.next = Some((c.start, c.start + i64::from(self.rule.intro_seconds) * 1000));
                break;
            }
            let tail = c.end - i64::from(self.rule.outro_seconds) * 1000;
            if at < tail && self.rule.outro_seconds > 0 {
                self.next = Some((tail, c.end));
                break;
            }
        }
    }
    fn limit(&self, at: i64, count: u32) -> Option<i64> {
        let regions = self.regions.get(self.index(at)..)?;
        regions
            .get((count as usize).min(regions.len()).checked_sub(1)?)
            .map(|r| r.end)
    }
    fn sleep_cut(&self) -> Option<i64> {
        let end = self.timer.end?;
        Some(match self.next {
            Some((cut, to)) if to == end => cut,
            _ => end,
        })
    }
    fn info(&self, at: i64, now: Instant) -> Sleep {
        let t = self.timer;
        let mut s = Sleep {
            finish_chapter: t.finish.into(),
            fade_seconds: t.fade,
            ..Sleep::default()
        };
        if let Some(end) = t.deadline {
            s.mode = 1;
            s.seconds = end
                .saturating_duration_since(now)
                .as_millis()
                .div_ceil(1000) as u32;
        } else if let Some(end) = t.end {
            s.mode = 2;
            s.end_ms = end;
            s.chapters = self.index(end).saturating_sub(self.index(at)) as u32;
        } else if t.fired {
            s.mode = 3;
        }
        s
    }
    fn configure(
        &mut self,
        at: i64,
        now: Instant,
        mode: i32,
        value: u32,
        finish: bool,
        fade: u32,
    ) -> Result<()> {
        if fade > 60 {
            return Err("淡出时间最多 60 秒");
        }
        let mut t = Timer {
            finish,
            fade,
            ..Timer::default()
        };
        match mode {
            0 => t = Timer::default(),
            1 if (1..=21600).contains(&value) => {
                t.deadline = Some(now + Duration::from_secs(value.into()))
            }
            2 if (1..=999).contains(&value) => {
                t.end = Some(self.limit(at, value).ok_or("当前没有可定时的章节")?);
                t.finish = false;
            }
            3 if (1..=21600).contains(&value) => {
                t = self.timer;
                let next =
                    t.deadline.ok_or("当前未按时间定时")? + Duration::from_secs(value.into());
                t.deadline = Some(next.min(now + Duration::from_secs(21600)));
            }
            4 => {
                t = self.timer;
                let end = t.end.ok_or("当前未按章节定时")?;
                t.end = Some(self.limit(end, 1).ok_or("已是最后一章")?);
            }
            _ => return Err("请设置有效的定时时间或章节数"),
        }
        self.timer = t;
        Ok(())
    }
}

pub(crate) fn chapter_target(layout: &Layout, rule: Rule, at: i64) -> i64 {
    Schedule::new(layout, rule, Timer::default()).intro(at)
}

impl Flow {
    pub(super) fn locate(&mut self, at: i64, automatic: bool) -> i64 {
        let dest = if automatic {
            self.schedule.intro(at)
        } else {
            at
        };
        self.position = at;
        if dest != at {
            self.jump(dest);
        } else {
            self.schedule.plan(at);
        }
        dest
    }
    pub(super) fn jump(&mut self, at: i64) {
        self.mark(Action::Seek(at));
        self.clear_pcm();
        self.position = at;
        self.seek = Some(at);
        self.buffering = true;
        self.schedule.plan(at);
    }
    pub(super) fn manual(&mut self, at: i64) {
        if self.schedule.timer.end.is_some_and(|end| at >= end) || self.schedule.timer.fired {
            self.schedule.timer = Timer::default();
        }
        self.jump(at)
    }
    fn finish_timer(&mut self, boundary: bool) {
        if !self.paused {
            self.mark(Action::Pause);
        }
        self.paused = true;
        self.schedule.timer = Timer {
            fired: true,
            at_boundary: boundary,
            ..Timer::default()
        };
    }
    pub(super) fn resume(&mut self) {
        if self.paused {
            self.mark(Action::Resume);
            if self.schedule.timer.at_boundary {
                let at = self.schedule.intro(self.position);
                if at != self.position {
                    self.jump(at);
                }
            }
            if self.schedule.timer.fired {
                self.schedule.timer = Timer::default();
            }
            self.paused = false;
        }
    }
    pub(super) fn tick(&mut self, now: Instant) {
        let t = self.schedule.timer;
        if t.deadline.is_some_and(|end| now >= end) {
            if t.finish
                && !self.paused
                && let Some(end) = self.schedule.limit(self.position, 1)
            {
                self.schedule.timer = Timer {
                    end: Some(end),
                    fade: t.fade,
                    ..Timer::default()
                };
            } else {
                self.finish_timer(false);
            }
        }
    }
    // Called before consuming a frame. The skipped interval is a seek, not
    // part of the preceding listen mark. A sleep stop wins over the next intro.
    pub(super) fn crossing(&mut self, at: i64) -> bool {
        if let Some(end) = self.schedule.timer.end
            && self.schedule.sleep_cut().is_some_and(|cut| at >= cut)
        {
            self.jump(end);
            self.finish_timer(true);
            return true;
        }
        if let Some((trigger, target)) = self.schedule.next
            && at >= trigger
        {
            let dest = self.schedule.intro(target);
            self.jump(dest);
            return true;
        }
        false
    }
    pub(super) fn gain(&self, now: Instant) -> f32 {
        let t = self.schedule.timer;
        if t.fade == 0 {
            return 1.;
        }
        let seconds = if let Some(end) = t.deadline {
            if t.finish {
                return 1.;
            }
            end.saturating_duration_since(now).as_secs_f32()
        } else if let Some(cut) = self.schedule.sleep_cut() {
            (cut - self.position).max(0) as f32 / (10. * self.percent.max(50) as f32)
        } else {
            return 1.;
        };
        (seconds / t.fade as f32).clamp(0., 1.)
    }
    pub(super) fn timed_boundary(&self, end: i64) -> bool {
        self.schedule.timer.end.is_some_and(|v| v <= end)
    }
}

impl Player {
    pub fn set_rule(&self, rule: Rule) {
        let mut f = self.control.flow.lock().unwrap();
        let at = f.position;
        f.schedule.rule = rule;
        f.schedule.plan(at);
    }
    pub fn timer(&self) -> Sleep {
        let mut f = self.control.flow.lock().unwrap();
        if f.ended || f.error.is_some() {
            return Sleep::default();
        }
        let now = Instant::now();
        f.tick(now);
        f.schedule.info(f.position, now)
    }
    pub fn clock(&self) -> Timer {
        let f = self.control.flow.lock().unwrap();
        if !f.ended && f.schedule.timer.deadline.is_some() {
            f.schedule.timer
        } else {
            Timer::default()
        }
    }
    pub fn set_timer(&self, mode: i32, value: u32, finish: bool, fade: u32) -> Result<()> {
        let mut f = self.control.flow.lock().unwrap();
        if f.ended || f.error.is_some() {
            return Err("请先播放专辑");
        }
        let at = f.position;
        f.schedule
            .configure(at, Instant::now(), mode, value, finish, fade)
    }
}
