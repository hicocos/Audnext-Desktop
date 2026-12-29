//! A queue is an account-scoped snapshot. Before switching we verify that
//! each entry is still a member and its source and timeline still match.
use super::{
    library::{from_favorite, track_label},
    panels::{Command as Cmd, Entry, Panel},
    *,
};
use audnext_site::{collections::Member, media::Track};
use std::collections::{HashMap, HashSet};

const EMPTY: &str = "没有更多可播放的内容";
const CHANGED: &str = "音频已移除或版本已变化，请刷新后重试";
const PAGE: usize = 24;

#[derive(Clone)]
pub(super) struct Target {
    pub item: Uuid,
    pub title: String,
    pub version: Option<Uuid>,
    pub track: Option<Track>,
}
impl Target {
    fn member(&self) -> Member {
        Member {
            item_id: self.item,
            track_id: self.track.as_ref().map(|t| t.track_id),
        }
    }
}
#[derive(Clone, Copy)]
pub(super) enum Origin {
    Favorites(Option<Uuid>),
    List(Uuid),
}
#[derive(Clone)]
pub(super) struct Order {
    pub targets: Vec<Target>,
    pub origin: Origin,
    pub previous: bool,
    pub next: Option<String>,
    pub visited: HashSet<String>,
}

impl Order {
    fn start(&self, requested: i64) -> Result<(usize, i8)> {
        // Only "play all" may skip a favorite that disappeared since the
        // list was displayed. Selecting a specific row must stay exact.
        let favorites = matches!(self.origin, Origin::Favorites(_));
        let all = favorites && requested == -1;
        let first = if all {
            0
        } else {
            usize::try_from(requested).map_err(|_| INVALID_PAGE)?
        };
        self.targets.get(first).ok_or(INVALID_PAGE)?;
        Ok((first, i8::from(!favorites || all)))
    }
}
#[derive(Clone)]
struct Run {
    order: Arc<Order>,
    ticket: Uuid,
    index: usize,
    // Index of the last selected track to play. The last entry arms a real
    // output-clock timer. Earlier entries don't stop at their own boundary.
    stop: Option<usize>,
}
impl Run {
    fn last_track(&self) -> usize {
        if self.order.next.is_some() {
            return usize::MAX;
        }
        let group = &self.order.targets[self.index..];
        self.index
            + group
                .iter()
                .take_while(|t| t.track.is_some())
                .count()
                .saturating_sub(1)
    }
    fn track(&self) -> bool {
        self.order.targets[self.index].track.is_some()
    }
    fn step(&mut self, index: usize) {
        if self
            .stop
            .is_some_and(|stop| index > stop || self.order.targets[index].track.is_none())
        {
            self.stop = None;
        }
        self.index = index;
    }
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Queue {
    pub number: u32,
    pub total: u32,
    pub track: i32,
    pub can_extend: i32,
}
#[derive(Default)]
pub(super) struct Sequence {
    draft: Option<(Uuid, Order)>,
    run: Option<Run>,
    switched: bool,
    checked_series: bool,
}
impl Sequence {
    pub(super) fn prepare(&mut self, order: Order) -> Uuid {
        let ticket = Uuid::new_v4();
        self.draft = Some((ticket, order));
        ticket
    }
    pub(super) fn clear(&mut self) {
        self.run = None;
        self.switched = false;
        self.checked_series = false;
    }
    pub(super) fn cancel_stop(&mut self) {
        if let Some(run) = &mut self.run {
            run.stop = None;
        }
    }
}

impl Reader {
    pub fn queue_has_more(&self) -> bool {
        self.sequence
            .run
            .as_ref()
            .is_some_and(|run| run.order.next.is_some())
    }

    pub fn queue(&self) -> Queue {
        let Some(run) = &self.sequence.run else {
            return Queue::default();
        };
        Queue {
            number: (run.index + 1) as u32,
            total: run.order.targets.len() as u32,
            track: run.track().into(),
            can_extend: run
                .stop
                .is_some_and(|i| {
                    run.order.next.is_some()
                        || run
                            .order
                            .targets
                            .get(i + 1)
                            .is_some_and(|t| t.track.is_some())
                })
                .into(),
        }
    }
    pub(super) fn queue_shortcut(&self, p: &mut Panel) {
        if self.sequence.run.is_some() {
            p.actions.insert(0, Cmd::new("播放队列", "order.current"));
        }
    }
    pub(super) fn queue_panel(&mut self, op: &str, key: &str, arg: i64) -> Result<Panel> {
        self.discard_expired();
        let mut run = self
            .sequence
            .run
            .as_ref()
            .ok_or("当前没有连播队列")?
            .clone();
        if op != "order.current" && run.ticket.to_string() != key {
            return Err("播放队列已变化，请重新打开");
        }
        let mut index = if op == "order.page" && arg == -1 && run.order.previous {
            let count = self.previous_favorites(&mut run)?;
            self.sequence.run = Some(run.clone());
            count.saturating_sub(PAGE)
        } else {
            usize::try_from(arg).map_err(|_| INVALID_PAGE)?
        };
        if op == "order.page" && index == run.order.targets.len() && run.order.next.is_some() {
            self.more_favorites(&mut run)?;
            if index == run.order.targets.len() {
                // All remaining rows were unavailable or duplicates.
                index = index.saturating_sub(1) / PAGE * PAGE;
            }
            self.sequence.run = Some(run.clone());
        }
        let order = &run.order;
        let len = order.targets.len();
        if op == "order.select" {
            if index >= len {
                return Err(INVALID_PAGE);
            }
            self.play_order(run, index, 0, true)?;
            return Ok(Panel {
                navigate: "playing".into(),
                ..Default::default()
            });
        }
        let start = if op == "order.current" {
            run.index / PAGE * PAGE
        } else {
            index
        };
        if start >= len {
            return Err(INVALID_PAGE);
        }
        let mut p = Panel {
            title: "播放队列".into(),
            note: format!(
                "{}  ·  第 {} / {}{} 项  ·  切换时会跳过失效内容",
                match order.origin {
                    Origin::Favorites(_) => "收藏音频",
                    Origin::List(_) => "书单连播",
                },
                run.index + 1,
                len,
                if order.next.is_some() { "+" } else { "" }
            ),
            actions: vec![Cmd::new("定位当前", "order.current")],
            ..Default::default()
        };
        if start > 0 {
            p.actions.push(
                Cmd::new("上一页", "order.page")
                    .key(run.ticket)
                    .arg(start.saturating_sub(PAGE) as i64),
            );
        }
        if start == 0 && order.previous {
            p.actions.push(
                Cmd::new("载入之前的收藏", "order.page")
                    .key(run.ticket)
                    .arg(-1),
            );
        }
        if start + PAGE < len {
            p.actions.push(
                Cmd::new("下一页", "order.page")
                    .key(run.ticket)
                    .arg((start + PAGE) as i64),
            );
        }
        if start + PAGE >= len && order.next.is_some() {
            p.actions.push(
                Cmd::new("继续加载", "order.page")
                    .key(run.ticket)
                    .arg(len as i64),
            );
        }
        for (i, target) in order.targets.iter().enumerate().skip(start).take(PAGE) {
            let info = target
                .track
                .as_ref()
                .map_or_else(|| "整本专辑".to_owned(), track_label);
            p.rows.push(Entry {
                title: format!(
                    "{}   {}",
                    if i == run.index {
                        "▶".into()
                    } else {
                        (i + 1).to_string()
                    },
                    target.title
                ),
                info: if Some(i) == run.stop {
                    format!("{info}  ·  播完暂停")
                } else {
                    info
                },
                actions: vec![
                    Cmd::new(
                        if i == run.index && target.track.is_some() {
                            "从头播放"
                        } else {
                            "从这里连播"
                        },
                        "order.select",
                    )
                    .key(run.ticket)
                    .arg(i as i64),
                ],
                ..Default::default()
            });
        }
        Ok(p)
    }

    // A failed page must leave the previous run and cursor retryable. Only
    // re-open the prefix when the reader actually goes back past this page.
    fn more_favorites(&mut self, run: &mut Run) -> Result<()> {
        let Origin::Favorites(album) = run.order.origin else {
            return Err(EMPTY);
        };
        let order = Arc::make_mut(&mut run.order);
        let mut seen: HashSet<_> = order.targets.iter().map(Target::member).collect();
        let count = order.targets.len();
        while order.targets.len() == count {
            let Some(cursor) = order.next.take() else {
                break;
            };
            if !order.visited.insert(cursor.clone()) {
                return Err(CHANGED);
            }
            let page = self.online(async |s| s.favorites(album, &cursor).await)?;
            if page
                .next_cursor
                .as_ref()
                .is_some_and(|next| order.visited.contains(next))
            {
                return Err(CHANGED);
            }
            order.targets.extend(
                page.items
                    .iter()
                    .filter_map(from_favorite)
                    .filter(|t| seen.insert(t.member())),
            );
            order.next = page.next_cursor;
        }
        if order.next.is_none() {
            run.stop = run
                .stop
                .map(|i| i.min(order.targets.len().saturating_sub(1)));
        }
        Ok(())
    }

    fn previous_favorites(&mut self, run: &mut Run) -> Result<usize> {
        let Origin::Favorites(album) = run.order.origin else {
            return Err(EMPTY);
        };
        let order = Arc::make_mut(&mut run.order);
        let boundary = order.targets.first().ok_or(EMPTY)?.member();
        let mut seen: HashSet<_> = order.targets.iter().map(Target::member).collect();
        let mut before = Vec::new();
        let mut visited = HashSet::new();
        let mut cursor = String::new();
        'pages: loop {
            if !visited.insert(cursor.clone()) {
                return Err(CHANGED);
            }
            let page = self.online(async |s| s.favorites(album, &cursor).await)?;
            for t in page.items.iter().filter_map(from_favorite) {
                if t.member() == boundary {
                    break 'pages;
                }
                if seen.insert(t.member()) {
                    before.push(t);
                }
            }
            cursor = page.next_cursor.ok_or(CHANGED)?;
        }
        let count = before.len();
        before.append(&mut order.targets);
        order.targets = before;
        order.previous = false;
        run.ticket = Uuid::new_v4();
        run.index += count;
        run.stop = run.stop.map(|i| i + count);
        Ok(count)
    }

    pub(super) fn start_order(&mut self, key: &str, index: i64) -> Result<Panel> {
        self.discard_expired();
        let (ticket, order) = self.sequence.draft.as_ref().ok_or(INVALID_PAGE)?;
        if ticket.to_string() != key {
            return Err(INVALID_PAGE);
        }
        let order = order.clone();
        let (first, direction) = order.start(index)?;
        let run = Run {
            order: Arc::new(order),
            ticket: Uuid::new_v4(),
            index: first,
            stop: None,
        };
        self.play_order(run, first, direction, true)?;
        Ok(Panel {
            navigate: "playing".into(),
            ..Default::default()
        })
    }
    fn play_order(
        &mut self,
        mut run: Run,
        mut index: usize,
        direction: i8,
        select: bool,
    ) -> Result<()> {
        if index > run.order.targets.len() {
            return Err(EMPTY);
        }
        let entries = match run.order.origin {
            Origin::List(id) => Some(
                self.get_collection(id)?
                    .items
                    .into_iter()
                    .filter_map(|e| e.playing())
                    .collect::<HashSet<_>>(),
            ),
            Origin::Favorites(_) => None,
        };
        let mut saved: HashMap<Uuid, Option<audnext_site::library::Favorites>> = HashMap::new();
        let previous = (self.selected.take(), self.edition.take());
        let result = (|| {
            loop {
                if direction > 0 && index == run.order.targets.len() && run.order.next.is_some() {
                    self.more_favorites(&mut run)?;
                }
                let Some(target) = run.order.targets.get(index) else {
                    break;
                };
                let member = if let Some(entries) = &entries {
                    entries.contains(&target.member())
                } else {
                    if let std::collections::hash_map::Entry::Vacant(slot) =
                        saved.entry(target.item)
                    {
                        let current = match self
                            .online(async |s| s.favorite_tracks(target.item).await)
                        {
                            Ok(v) => Some(v),
                            Err(e) if self.active() && audnext_site::download::denied(e) => None,
                            Err(e) => return Err(e),
                        };
                        slot.insert(current);
                    }
                    saved[&target.item].as_ref().is_some_and(|data| {
                        data.media_version_id == target.version
                            && target
                                .track
                                .as_ref()
                                .is_some_and(|t| data.track_ids.contains(&t.track_id))
                    })
                };
                if member && self.try_target(target, run.stop == Some(index))? {
                    run.step(index);
                    self.sequence.run = Some(run);
                    return Ok(());
                }
                if direction == 0 {
                    return Err(CHANGED);
                }
                let Some(next) = index.checked_add_signed(direction as isize) else {
                    break;
                };
                // If the target of a timer vanished, finish before playing
                // a later track instead of silently dropping the timer.
                if direction > 0 && run.stop == Some(index) {
                    break;
                }
                index = next;
            }
            Err(EMPTY)
        })();
        if (!select || result.is_err()) && self.active() {
            (self.selected, self.edition) = previous;
        }
        result
    }
    fn try_target(&mut self, target: &Target, timed: bool) -> Result<bool> {
        self.edition = None;
        self.selected = None;
        if self.offline {
            let ready = self.downloads.as_ref().is_some_and(|d| {
                d.catalog
                    .get(target.item)
                    .is_ok_and(|(s, _)| s.state == downloads::READY)
            });
            if !ready || self.local_album(target.item).is_err() {
                return Ok(false);
            }
        } else if let Err(e) = self.online_album(target.item) {
            if audnext_site::download::denied(e) && self.active() {
                return Ok(false);
            }
            return Err(e);
        }
        let Some(edition) = &self.edition else {
            return Ok(false);
        };
        let layout = &edition.layout;
        if target.version.is_some_and(|v| v != layout.media_version_id) {
            return Ok(false);
        }
        let mut clock = self.player.as_ref().map(Player::clock).unwrap_or_default();
        let (at, selection) = if let Some(t) = &target.track {
            if !layout.tracks.iter().any(|v| {
                v.track_id == t.track_id
                    && v.offset_ms == t.offset_ms
                    && v.duration_ms == t.duration_ms
            }) {
                return Ok(false);
            }
            let bounds = (t.offset_ms, t.offset_ms + t.duration_ms);
            let rule = self.skip_info()?.rule();
            if timed {
                clock = crate::audio::assist::Timer::stop_at(bounds.1, self.timer_defaults.1);
            }
            if self.current_selected()
                && let Some(player) = &self.player
                && player.select_track(bounds, clock, rule)
            {
                return Ok(true);
            }
            (
                crate::audio::assist::track_target(bounds, rule),
                Some(bounds),
            )
        } else {
            (-1, None)
        };
        // A diagnostic player must not suddenly open a hardware endpoint or
        // start reporting personal listening time on the next queue entry.
        let probe = self.player.as_ref().is_some_and(Player::probing);
        self.start_selection(at, probe, selection, Some(clock))?;
        Ok(true)
    }
    pub(super) fn step_track(&mut self, next: bool) -> Result<bool> {
        let Some(mut run) = self.sequence.run.as_ref().filter(|r| r.track()).cloned() else {
            return Ok(false);
        };
        if self.player.as_ref().is_some_and(|p| p.timer().mode == 3) {
            run.stop = None;
        }
        if !next && run.index == 0 && run.order.previous {
            self.previous_favorites(&mut run)?;
        }
        let index = if next {
            run.index + 1
        } else {
            run.index.saturating_sub(1)
        };
        match self.play_order(
            run,
            index,
            if next { 1 } else { -1 },
            self.current_selected(),
        ) {
            Ok(()) => self.sequence.switched = true,
            Err(EMPTY) => (),
            Err(e) => return Err(e),
        }
        Ok(true)
    }
    fn advance_series(&mut self) -> Result<bool> {
        if std::mem::replace(&mut self.sequence.checked_series, true)
            || self.player.as_ref().is_some_and(|p| p.selected().is_some())
        {
            return Ok(false);
        }
        let Some(book) = self.playing.as_ref().map(|s| &s.album) else {
            return Ok(false);
        };
        let Some(library) = book.library_id.filter(|v| !v.is_nil()) else {
            return Ok(false);
        };
        let Some((series, volume)) = book.series.iter().find_map(|s| {
            s.id.zip(s.volume)
                .filter(|(id, n)| !id.is_nil() && (1..1_000_000).contains(n))
        }) else {
            return Ok(false);
        };
        let item = book.item_id;
        let next = if self.offline {
            self.downloads
                .as_ref()
                .ok_or(SIGN_IN)?
                .catalog
                .next_volume(library, series, volume, item)?
        } else {
            // Give the final receipt and completion a chance to update the
            // library's continuation list. Never guess from titles or names.
            self.sync.as_ref().ok_or(SIGN_IN)?.flush();
            match self.online(async |s| s.next_volume(library, series, volume, item).await) {
                Ok(next) => next,
                Err(_) if self.active() => None,
                Err(e) => return Err(e),
            }
        };
        let Some((id, next_volume)) = next else {
            return Ok(false);
        };
        let follow = self.current_selected();
        let previous = (self.selected.take(), self.edition.take());
        let switch = (|| {
            if self.offline {
                self.local_album(id)?;
                if self
                    .downloads
                    .as_ref()
                    .ok_or(SIGN_IN)?
                    .catalog
                    .get(id)?
                    .0
                    .state
                    != downloads::READY
                {
                    return Ok(false);
                }
            } else {
                self.online_album(id)?;
            }
            let Some(candidate) = self.selected.as_ref() else {
                return Ok(false);
            };
            if candidate.album.library_id != Some(library)
                || candidate.album.item_id != id
                || self.edition.is_none()
                || !candidate
                    .album
                    .series
                    .iter()
                    .any(|s| s.id == Some(series) && s.volume == Some(next_volume))
            {
                return Ok(false);
            }
            let clock = self.player.as_ref().map(Player::clock).unwrap_or_default();
            let probe = self.player.as_ref().is_some_and(Player::probing);
            self.start_selection(-1, probe, None, Some(clock))?;
            Ok(true)
        })();
        if (!follow || switch != Ok(true)) && self.active() {
            (self.selected, self.edition) = previous;
        }
        switch
    }
    pub fn advance(&mut self) -> Result<bool> {
        if std::mem::take(&mut self.sequence.switched) {
            return Ok(true);
        }
        if !self.prefs.continuous || !self.player.as_ref().is_some_and(Player::may_advance) {
            return Ok(false);
        }
        let Some(run) = self.sequence.run.clone() else {
            return self.advance_series();
        };
        let next = run.index + 1;
        if next >= run.order.targets.len() && run.order.next.is_none() {
            return Ok(false);
        }
        match self.play_order(run, next, 1, self.current_selected()) {
            Ok(()) => Ok(true),
            Err(EMPTY) => Ok(false),
            Err(e) => Err(e),
        }
    }
    pub fn playing_album(&self) -> Result<(Detail, Option<Vec<u8>>)> {
        let now = self.playing.as_ref().ok_or("当前没有播放任务")?;
        Ok((album::detail(now.album.clone(), true).0, now.cover.clone()))
    }

    pub(super) fn queue_sleep(&self, timer: &mut crate::audio::assist::Sleep) {
        if timer.mode != 0 {
            return;
        }
        if let Some(run) = &self.sequence.run
            && let Some(stop) = run.stop
            && stop > run.index
        {
            timer.mode = 2;
            timer.end_ms = -1;
            timer.chapters = (stop - run.index + 1) as u32;
            timer.fade_seconds = self.timer_defaults.1;
        }
    }

    pub(super) fn schedule_queue(&mut self, mode: i32, value: u32, fade: u32) -> Result<bool> {
        let Some(run) = self.sequence.run.as_mut().filter(|r| r.track()) else {
            return Ok(false);
        };
        let stop = match mode {
            2 if (1..=999).contains(&value) => {
                (run.index + value as usize - 1).min(run.last_track())
            }
            4 => {
                let active = run.stop.ok_or("当前未按集数定时")?;
                if active >= run.last_track() {
                    return Err("已是最后一集");
                }
                active + 1
            }
            _ => return Ok(false),
        };
        let player = self.player.as_ref().ok_or("请先播放专辑")?;
        if stop == run.index {
            player.set_timer(2, 1, false, fade)?;
        } else {
            player.set_timer(0, 0, false, fade)?;
            player.set_repeat(-1, -1, 0)?;
        }
        run.stop = Some(stop);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn favorites() -> Order {
        Order {
            origin: Origin::Favorites(None),
            previous: false,
            next: Some("later".into()),
            visited: HashSet::new(),
            targets: (0..2)
                .map(|i| Target {
                    item: Uuid::new_v4(),
                    title: "Testing".into(),
                    version: Some(Uuid::new_v4()),
                    track: Some(Track {
                        track_id: Uuid::new_v4(),
                        offset_ms: i * 1000,
                        duration_ms: 1000,
                        label: None,
                    }),
                })
                .collect(),
        }
    }

    #[test]
    fn explicit_favorites_do_not_advance_if_the_selection_is_stale() {
        let mut order = favorites();
        assert_eq!(order.start(-1), Ok((0, 1)));
        assert_eq!(order.start(0), Ok((0, 0)));
        assert_eq!(order.start(1), Ok((1, 0)));
        assert!(order.start(2).is_err());
        order.origin = Origin::List(Uuid::new_v4());
        assert!(order.start(-1).is_err());
        assert_eq!(order.start(0), Ok((0, 1)));
    }

    #[test]
    fn a_sleep_timer_can_extend_across_a_favorites_page_boundary() {
        let mut run = Run {
            order: Arc::new(favorites()),
            ticket: Uuid::new_v4(),
            index: 1,
            stop: Some(2),
        };
        assert!(run.last_track() > run.index);
        Arc::make_mut(&mut run.order).next = None;
        assert_eq!(run.last_track(), run.index);
        let order = Arc::make_mut(&mut run.order);
        order.targets.extend(favorites().targets);
        run.step(2);
        assert_eq!(run.stop, Some(2));
        run.step(3);
        assert_eq!(run.stop, None);
    }
}
