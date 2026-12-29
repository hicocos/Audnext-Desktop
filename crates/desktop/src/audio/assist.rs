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
    pub(super) fired: bool,
}
/// Relative interval retained by normal playback. Explicit seeks still
/// land exactly where requested, including inside the two skipped spans.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SkipWindow {
    pub start: i64,
    pub end: i64,
    pub state: i32,
}

pub(crate) fn skip_window(duration: i64, intro: u32, outro: u32) -> SkipWindow {
    if duration <= 0 || intro > 180 || outro > 180 {
        return SkipWindow {
            state: -1,
            ..Default::default()
        };
    }
    let start = i64::from(intro) * 1000;
    let end = duration - i64::from(outro) * 1000;
    if end <= start {
        SkipWindow {
            start: 0,
            end: duration,
            state: 2,
        }
    } else {
        SkipWindow {
            start,
            end,
            state: i32::from(intro != 0 || outro != 0),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Region {
    start: i64,
    end: i64,
}
#[derive(Default)]
pub(super) struct Schedule {
    regions: Vec<Region>,
    book: Option<Vec<Region>>,
    rule: Rule,
    pub timer: Timer,
    // Replacing a fired timer must not forget that the next chapter is unplayed.
    resume_intro: bool,
    cuts: Vec<(i64, i64)>,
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
        let mut s = Self {
            regions,
            timer,
            ..Self::default()
        };
        s.update_rule(rule);
        s
    }
    // In a selected-track queue, one entry is one chapter even if the
    // embedded book chapters cross file boundaries.
    pub(super) fn focus(&mut self, selection: Option<(i64, i64)>) {
        if let Some((start, end)) = selection {
            if self.book.is_none() {
                self.book = Some(std::mem::take(&mut self.regions));
            }
            self.regions.clear();
            self.regions.push(Region { start, end });
        } else if let Some(book) = self.book.take() {
            self.regions = book;
        } else {
            return;
        }
        self.update_rule(self.rule);
    }
    fn index(&self, at: i64) -> usize {
        self.regions.partition_point(|c| c.end <= at)
    }
    fn fits(&self, c: Region) -> bool {
        matches!(
            skip_window(
                c.end - c.start,
                self.rule.intro_seconds,
                self.rule.outro_seconds
            )
            .state,
            0 | 1
        )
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
    // Build the list outside the output callback, including for a book with
    // thousands of consecutive chapters too short for these settings.
    fn update_rule(&mut self, rule: Rule) {
        self.rule = rule;
        self.cuts.clear();
        if rule.intro_seconds == 0 && rule.outro_seconds == 0 {
            return;
        }
        for &c in &self.regions {
            if !self.fits(c) {
                continue;
            }
            if rule.intro_seconds > 0 {
                self.cuts
                    .push((c.start, c.start + i64::from(rule.intro_seconds) * 1000));
            }
            if rule.outro_seconds > 0 {
                self.cuts
                    .push((c.end - i64::from(rule.outro_seconds) * 1000, c.end));
            }
        }
    }
    pub(super) fn chapter(&self, at: i64) -> Option<(i64, i64)> {
        self.regions.get(self.index(at)).map(|r| (r.start, r.end))
    }
    pub(super) fn cancel_chapter_stop(&mut self) {
        if self.timer.end.is_some() {
            self.timer = Timer::default();
        }
    }
    pub(super) fn plan(&mut self, at: i64) {
        // An explicit seek onto a trigger is exact. Only crossing it from
        // earlier audio, or selecting a chapter, should skip that material.
        let i = self.cuts.partition_point(|&(cut, _)| cut <= at);
        self.next = self.cuts.get(i).copied();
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
        if fade > 120 {
            return Err("淡出时间最多 120 秒");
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
            5 => {
                t = self.timer;
                if t.deadline.is_some() {
                    t.finish = finish;
                }
                t.fade = fade;
            }
            _ => return Err("请设置有效的定时时间或章节数"),
        }
        self.timer = t;
        Ok(())
    }
}

pub(crate) fn track_target(bounds: (i64, i64), rule: Rule) -> i64 {
    let mut s = Schedule {
        rule,
        ..Schedule::default()
    };
    s.focus(Some(bounds));
    s.intro(bounds.0)
}

pub(crate) fn chapter_target(layout: &Layout, rule: Rule, at: i64) -> i64 {
    Schedule::new(layout, rule, Timer::default()).intro(at)
}

impl Flow {
    pub(super) fn locate(&mut self, at: i64, automatic: bool) -> i64 {
        // A chapter count armed while the initial position was being fetched
        // is relative to the resolved bookmark, not necessarily chapter one.
        if let Some(end) = self.schedule.timer.end {
            let count = self
                .schedule
                .index(end)
                .saturating_sub(self.schedule.index(self.position));
            self.schedule.timer.end = self.schedule.limit(at, count as u32);
        }
        let dest = if automatic {
            let from = if self.selection.is_none() {
                (at - i64::from(self.rewind) * 1000).max(0)
            } else {
                at
            };
            self.schedule.intro(from)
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
        if self
            .selection
            .is_some_and(|(start, end)| at < start || at >= end)
        {
            self.selection = None;
            self.schedule.focus(None);
            self.schedule.cancel_chapter_stop();
        }
        self.paused_at = None;
        self.leave_repeat(at);
        self.schedule.resume_intro = false;
        if self.schedule.timer.end.is_some_and(|end| at >= end) || self.schedule.timer.fired {
            self.schedule.timer = Timer::default();
        }
        self.jump(at)
    }
    fn finish_timer(&mut self) {
        if !self.paused {
            self.mark(Action::Pause);
        }
        self.paused = true;
        self.paused_at = None;
        self.schedule.timer = Timer {
            fired: true,
            ..Timer::default()
        };
    }
    pub(super) fn resume(&mut self) {
        if self.paused && !self.disconnected {
            self.mark(Action::Resume);
            let rewind = self
                .paused_at
                .take()
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(30))
                && self.rewind > 0
                && !self.schedule.timer.fired;
            if rewind {
                let floor = self
                    .repeat
                    .map(|s| s.start)
                    .or_else(|| self.selection.map(|s| s.0))
                    .unwrap_or(0);
                let to = (self.position - i64::from(self.rewind) * 1000).max(floor);
                if to != self.position {
                    self.jump(to);
                }
            }
            if std::mem::take(&mut self.schedule.resume_intro) {
                let at = self.schedule.intro(self.position);
                let at = self.selection.map_or(at, |(_, limit)| at.min(limit));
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
                if self.repeat.take().is_some() {
                    self.schedule.plan(self.position);
                }
                self.schedule.timer = Timer {
                    end: Some(end),
                    fade: t.fade,
                    ..Timer::default()
                };
            } else {
                self.finish_timer();
            }
        }
    }
    // Called before consuming a frame. The skipped interval is a seek, not
    // part of the preceding listen mark. A sleep stop wins over the next intro.
    pub(super) fn crossing(&mut self, at: i64) -> bool {
        if self.repeat.is_some() {
            if self.repeat_at(at) {
                return true;
            }
            if self.repeat.is_some() {
                return false;
            }
        }
        if let Some(end) = self.schedule.timer.end
            && self.schedule.sleep_cut().is_some_and(|cut| at >= cut)
        {
            self.jump(self.selection.map_or(end, |(_, limit)| end.min(limit)));
            self.schedule.resume_intro = true;
            self.finish_timer();
            return true;
        }
        if let Some((_, limit)) = self.selection
            && at >= limit
        {
            self.jump(limit);
            return true;
        }
        if let Some((trigger, target)) = self.schedule.next
            && at >= trigger
        {
            let dest = self.schedule.intro(target);
            self.jump(self.selection.map_or(dest, |(_, limit)| dest.min(limit)));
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
        self.repeat.is_some_and(|s| s.end <= end)
            || self.schedule.timer.end.is_some_and(|v| v <= end)
            || self.selection.is_some_and(|(_, limit)| limit <= end)
    }
}

impl Timer {
    pub(crate) fn stop_at(end: i64, fade: u32) -> Self {
        Self {
            end: Some(end),
            fade,
            ..Default::default()
        }
    }
}

impl Player {
    // This runs on the serialized reader worker, never in the output callback.
    pub fn select_track(&self, bounds: (i64, i64), timer: Timer, rule: Rule) -> bool {
        let mut f = self.control.flow.lock().unwrap();
        if f.stop || f.ended || f.error.is_some() || f.disconnected {
            return false;
        }
        f.repeat = None;
        f.selection = Some(bounds);
        f.schedule.rule = rule;
        f.schedule.focus(Some(bounds));
        f.schedule.timer = timer;
        let target = f.schedule.intro(bounds.0);
        f.manual(target);
        f.resume();
        self.control.wake();
        true
    }
    pub fn playing_rule(&self) -> Rule {
        let f = self.control.flow.lock().unwrap();
        if f.stop || f.ended || f.error.is_some() {
            return Rule::default();
        }
        f.schedule.rule
    }
    pub fn set_rule(&self, rule: Rule) {
        let mut f = self.control.flow.lock().unwrap();
        if f.schedule.rule == rule {
            return;
        }
        let at = f.position;
        f.schedule.update_rule(rule);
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
        if f.schedule.timer.deadline.is_some() && !f.schedule.timer.fired {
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
            .configure(at, Instant::now(), mode, value, finish, fade)?;
        if mode == 2 && f.repeat.take().is_some() {
            f.schedule.plan(at);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audnext_site::media::{Chapter, Track};
    use uuid::Uuid;

    fn layout(spans: &[(i64, i64)]) -> Layout {
        Layout {
            media_version_id: Uuid::new_v4(),
            duration_ms: 30_000,
            tracks: (0..2)
                .map(|i| Track {
                    track_id: Uuid::new_v4(),
                    label: None,
                    offset_ms: i * 15_000,
                    duration_ms: 15_000,
                })
                .collect(),
            chapters: spans
                .iter()
                .map(|&(start_ms, end_ms)| Chapter {
                    start_ms,
                    end_ms,
                    title: String::new(),
                })
                .collect(),
        }
    }

    fn flow() -> Flow {
        Flow {
            schedule: Schedule::new(
                &layout(&[(0, 10_000), (10_000, 20_000), (20_000, 30_000)]),
                Rule {
                    revision: 1,
                    intro_seconds: 1,
                    outro_seconds: 2,
                },
                Timer::default(),
            ),
            percent: 100,
            ..Flow::default()
        }
    }

    #[test]
    fn preview_matches_the_scheduled_cuts_and_selected_episode() {
        let mut f = flow();
        assert_eq!(skip_window(0, 0, 0).state, -1);
        assert_eq!(skip_window(10_000, 181, 0).state, -1);
        assert_eq!(skip_window(10_000, 0, u32::MAX).state, -1);
        assert_eq!(skip_window(10_000, 0, 0).state, 0);
        for duration in [1, 2999, 3000, 3001, 8000, 15_000] {
            let preview = skip_window(duration, 1, 2);
            f.schedule.focus(Some((1200, 1200 + duration)));
            assert_eq!(f.schedule.intro(1200), 1200 + preview.start);
            if duration <= 3000 {
                assert_eq!(preview.state, 2);
                assert_eq!(preview.end, duration);
                assert!(f.schedule.cuts.is_empty());
            } else {
                assert_eq!(preview.state, 1);
                assert_eq!(
                    f.schedule.cuts,
                    vec![
                        (1200, 1200 + preview.start),
                        (1200 + preview.end, 1200 + duration)
                    ]
                );
            }
        }
    }

    #[test]
    fn exact_manual_targets_are_never_forced_out_of_a_skipped_region() {
        let mut f = flow();
        assert_eq!(f.locate(0, true), 1000);
        assert_eq!(f.seek.take(), Some(1000));
        assert!(!f.crossing(7999));
        assert!(f.crossing(8000));
        assert_eq!(f.seek.take(), Some(11000));
        assert_eq!(f.locate(150, true), 150);
        for at in [0, 150, 8000, 9250, 10000, 10500] {
            f.manual(at);
            assert_eq!(f.seek.take(), Some(at));
            assert!(!f.crossing(at));
        }
        assert!(!f.crossing(15000)); // a track transition inside chapter two
        assert!(f.crossing(18000));
        assert_eq!(f.seek, Some(21000));
    }

    #[test]
    fn short_sections_gaps_and_track_fallback() {
        let mut f = flow();
        let rule = f.schedule.rule;
        let book = layout(&[
            (-2, 1),
            (0, 3000),
            (3000, 4000),
            (5000, 16000),
            (16000, 31000),
        ]);
        f.schedule = Schedule::new(&book, rule, Timer::default());
        assert_eq!(f.locate(0, true), 0);
        assert_eq!(chapter_target(&book, rule, 3000), 3000);
        assert!(!f.crossing(4999));
        assert!(f.crossing(5000));
        assert_eq!(f.seek.take(), Some(6000));
        assert!(f.crossing(14000));
        assert_eq!(f.seek.take(), Some(16000));
        assert!(!f.crossing(30000));
        for spans in [vec![], vec![(0, 0), (1, 30001)]] {
            let mut s = Schedule::new(&layout(&spans), rule, Timer::default());
            s.plan(12000);
            assert_eq!(s.next, Some((13000, 15000)));
            assert_eq!(s.intro(15000), 16000);
            assert_eq!(s.limit(2000, 999), Some(30000));
        }
    }

    #[test]
    fn chapter_timer_stops_before_outro_and_defers_intro_until_resume() {
        let now = Instant::now();
        let mut f = flow();
        f.locate(4000, false);
        f.schedule.configure(4000, now, 2, 1, false, 5).unwrap();
        f.percent = 200;
        assert!((f.gain(now) - 0.4).abs() < 0.001);
        f.rendered = 1234;
        assert!(!f.crossing(7999));
        assert!(f.crossing(8000));
        assert!(f.paused);
        assert_eq!(f.position, 10000);
        assert_eq!(f.schedule.info(f.position, now).mode, 3);
        assert!(matches!(f.marks[0].action, Action::Seek(10000)));
        assert_eq!(f.marks[0].rendered, 1234);
        assert!(matches!(f.marks[1].action, Action::Pause));
        assert_eq!(f.gain(now), 1.);
        f.schedule.configure(10000, now, 2, 1, false, 0).unwrap();
        f.resume();
        assert_eq!(f.seek.take(), Some(11000));
        assert_eq!(f.schedule.timer.end, Some(20000));
        assert!(f.crossing(18000));
        f.manual(20000);
        f.resume();
        assert_eq!(f.seek, Some(20000));
        assert_eq!(f.schedule.info(f.position, now).mode, 0);
    }

    #[test]
    fn count_uses_resolved_resume_position_and_extension_stops_at_book_end() {
        let now = Instant::now();
        let mut f = flow();
        f.schedule.configure(0, now, 2, 1, false, 0).unwrap();
        f.locate(15000, true);
        assert_eq!(f.schedule.timer.end, Some(20000));
        f.schedule.configure(15000, now, 4, 0, false, 0).unwrap();
        assert_eq!(f.schedule.info(15000, now).chapters, 2);
        assert!(f.schedule.configure(15000, now, 4, 0, false, 0).is_err());
        assert_eq!(f.schedule.info(21000, now).chapters, 1);
        assert_eq!(f.schedule.timer.end, Some(30000));
        f.schedule.configure(15000, now, 2, 1, false, 0).unwrap();
        f.manual(20000);
        assert_eq!(f.schedule.info(f.position, now).mode, 0);
    }

    #[test]
    fn clock_uses_elapsed_time_and_only_fades_during_the_last_seconds() {
        let now = Instant::now();
        for paused in [false, true] {
            let mut f = flow();
            f.paused = paused;
            f.buffering = true;
            f.percent = 300;
            f.schedule.configure(0, now, 1, 10, false, 5).unwrap();
            assert_eq!(f.gain(now), 1.);
            assert_eq!(f.gain(now + Duration::from_millis(7500)), 0.5);
            assert_eq!(
                f.schedule
                    .info(0, now + Duration::from_millis(9999))
                    .seconds,
                1
            );
            f.tick(now + Duration::from_secs(10));
            assert!(f.paused);
            assert_eq!(f.schedule.info(0, now).mode, 3);
            assert_eq!(f.marks.len(), usize::from(!paused));
            f.resume();
            assert_eq!(f.gain(now), 1.);
            assert_eq!(f.schedule.info(0, now).mode, 0);
        }
    }

    #[test]
    fn finish_current_chapter_delays_fade_but_never_restarts_paused_audio() {
        let now = Instant::now();
        let mut f = flow();
        f.locate(15500, false);
        f.schedule.configure(15500, now, 1, 2, true, 5).unwrap();
        assert_eq!(f.gain(now), 1.);
        f.tick(now + Duration::from_secs(2));
        assert!(!f.paused);
        assert_eq!(f.schedule.timer.end, Some(20000));
        assert_eq!(f.gain(now), 0.5);
        assert!(f.crossing(18000));
        f.schedule.configure(20000, now, 1, 2, true, 5).unwrap();
        f.tick(now + Duration::from_secs(3));
        assert!(f.paused && f.schedule.timer.fired);
        f.resume();
        assert_eq!(f.position, 21000);
    }

    #[test]
    fn repeat_overrides_cuts_and_restores_only_future_boundaries() {
        let player = Player {
            control: Default::default(),
            task: None,
            duration: 30000,
            probe: true,
        };
        *player.control.flow.lock().unwrap() = flow();
        player.set_timer(2, 2, false, 5).unwrap();
        player.set_repeat(100, 10_000, 2).unwrap();
        assert_eq!(player.timer().mode, 0);
        {
            let mut f = player.control.flow.lock().unwrap();
            assert_eq!(f.seek.take(), Some(100));
            assert!(!f.crossing(8000));
            assert!(f.crossing(10000));
            assert_eq!(f.seek.take(), Some(100));
            assert!(!f.crossing(8000));
            assert!(f.crossing(10000));
            assert_eq!(f.seek.take(), Some(11000));
            assert!(f.repeat.is_none());
        }
        player.set_timer(1, 30, false, 0).unwrap();
        player.set_repeat(200, 15000, 0).unwrap();
        assert_eq!(player.timer().mode, 1);
        player.control(3, 13000).unwrap();
        assert_eq!(player.repeat_info().current, 1);
        player.set_timer(2, 1, false, 0).unwrap();
        assert_eq!(player.repeat_info().current, 0);
        let mut f = player.control.flow.lock().unwrap();
        assert!(!f.crossing(13001));
        assert!(f.crossing(18000));
        assert!(f.paused);
        assert_eq!(f.position, 20000);
    }

    #[test]
    fn selected_track_repeat_respects_bounds_and_explicit_seeks() {
        let player = Player {
            control: Default::default(),
            task: None,
            duration: 30000,
            probe: true,
        };
        let mut f = flow();
        f.selection = Some((15000, 30000));
        f.position = 16000;
        *player.control.flow.lock().unwrap() = f;
        assert_eq!(player.repeat_info().chapter_start, 15000);
        assert!(player.set_repeat(14000, 19000, 3).is_err());
        assert!(player.set_repeat(15000, 16999, 3).is_err());
        assert!(player.set_repeat(15000, 17000, 1).is_err());
        player.set_repeat(15000, 17000, 0).unwrap();
        for _ in 0..4 {
            let mut f = player.control.flow.lock().unwrap();
            assert_eq!(f.seek.take(), Some(15000));
            assert!(f.crossing(17000));
        }
        assert_eq!(player.repeat_info().current, 5);
        player.control(3, 17000).unwrap();
        assert_eq!(player.repeat_info().current, 0);
        assert_eq!(player.selected(), Some((15000, 30000)));
    }

    #[test]
    fn queue_timer_uses_track_boundaries_and_seeking_out_restores_book_chapters() {
        let player = Player {
            control: Default::default(),
            task: None,
            duration: 30000,
            probe: true,
        };
        let f = flow();
        let rule = f.schedule.rule;
        *player.control.flow.lock().unwrap() = f;
        assert!(player.select_track((15000, 30000), Timer::stop_at(30000, 5), rule));
        let mut f = player.control.flow.lock().unwrap();
        assert_eq!(f.seek.take(), Some(16000));
        assert!(!f.crossing(18000));
        assert!(f.crossing(28000));
        assert_eq!(f.seek, Some(30000));
        assert!(f.paused);
        f.manual(6500);
        assert!(f.selection.is_none());
        assert_eq!(f.schedule.chapter(6500), Some((0, 10000)));
        assert!(f.crossing(8000));
        assert_eq!(f.seek, Some(11000));
    }

    #[test]
    fn rewind_applies_to_bookmarks_and_long_pauses_but_not_explicit_seeks() {
        let mut f = flow();
        f.rewind = 3;
        assert_eq!(f.locate(17500, true), 14500);
        f.seek.take();
        assert_eq!(f.locate(17500, false), 17500);
        f.paused = true;
        f.paused_at = Some(Instant::now() - Duration::from_secs(31));
        f.resume();
        assert_eq!(f.seek.take(), Some(14500));
        f.paused = true;
        f.paused_at = Some(Instant::now() - Duration::from_secs(34));
        f.manual(4500);
        f.resume();
        assert_eq!(f.seek.take(), Some(4500));
    }
    #[test]
    fn invalid_configuration_preserves_previous_deadline_and_cancel_drops_it() {
        let now = Instant::now();
        let mut s = flow().schedule;
        s.configure(0, now, 1, 21599, true, 5).unwrap();
        s.configure(0, now, 3, 300, false, 0).unwrap();
        for (mode, value, fade) in [
            (1, 0, 0),
            (1, 21601, 0),
            (2, 0, 0),
            (2, 1000, 0),
            (4, 1, 0),
            (1, 10, 121),
        ] {
            assert!(s.configure(0, now, mode, value, false, fade).is_err());
        }
        let t = s.info(0, now);
        assert_eq!((t.seconds, t.finish_chapter, t.fade_seconds), (21600, 1, 5));
        s.configure(0, now, 0, 0, false, 0).unwrap();
        assert_eq!(s.info(0, now).mode, 0);
    }
}
