//! Consecutive playback is explicit. A favorite or a collection track is a
//! bounded part of the book; its progress always uses the original timeline.
use super::{panels::Panel, *};
use audnext_site::media::Track;
use std::collections::VecDeque;

#[derive(Clone)]
pub(super) struct Target {
    pub item: Uuid,
    pub version: Option<Uuid>,
    pub track: Option<Track>,
}
#[derive(Default, Clone)]
pub(super) struct Order {
    pub targets: VecDeque<Target>,
    pub cursor: Option<(Option<Uuid>, String)>,
}
#[derive(Default)]
pub(super) struct Sequence {
    draft: Option<(Uuid, Order)>,
    current: Order,
}
impl Sequence {
    pub(super) fn prepare(&mut self, order: Order) -> Uuid {
        let ticket = Uuid::new_v4();
        self.draft = Some((ticket, order));
        ticket
    }
    pub(super) fn clear(&mut self) {
        self.current = Order::default();
    }
}

impl Reader {
    pub(super) fn start_order(&mut self, key: &str, index: i64) -> Result<Panel> {
        let (ticket, order) = self.sequence.draft.as_ref().ok_or(INVALID_PAGE)?;
        if ticket.to_string() != key {
            return Err(INVALID_PAGE);
        }
        let mut order = order.clone();
        let first = usize::try_from(index).map_err(|_| INVALID_PAGE)?;
        if first >= order.targets.len() {
            return Err(INVALID_PAGE);
        }
        order.targets.drain(..first);
        self.play_order(order, true)?;
        Ok(Panel {
            navigate: "playing".into(),
            ..Default::default()
        })
    }
    fn play_order(&mut self, mut order: Order, select: bool) -> Result<()> {
        let previous = (self.selected.take(), self.edition.take());
        let result = (|| {
            loop {
                let Some(target) = order.targets.pop_front() else {
                    let Some((album, cursor)) = order.cursor.take() else {
                        return Err("没有更多可播放的内容");
                    };
                    let page = self.online(async |s| s.favorites(album, &cursor).await)?;
                    order.cursor = page.next_cursor.map(|v| (album, v));
                    order.targets.extend(
                        page.items
                            .into_iter()
                            .filter(|f| {
                                f.playable && f.item.media_version_id == Some(f.media_version_id)
                            })
                            .map(|f| Target {
                                item: f.item.item_id,
                                version: Some(f.media_version_id),
                                track: Some(f.track),
                            }),
                    );
                    continue;
                };
                self.edition = None;
                self.selected = None;
                if self.offline {
                    let ready = self.downloads.as_ref().is_some_and(|d| {
                        d.catalog
                            .get(target.item)
                            .is_ok_and(|(s, _)| s.state == downloads::READY)
                    });
                    if !ready || self.local_album(target.item).is_err() {
                        continue;
                    }
                } else if let Err(e) = self.online_album(target.item) {
                    if audnext_site::download::denied(e) && self.active() {
                        continue;
                    }
                    return Err(e);
                }
                let Some(edition) = &self.edition else {
                    continue;
                };
                let layout = &edition.layout;
                if target.version.is_some_and(|v| v != layout.media_version_id) {
                    continue;
                }
                let (at, selection) = if let Some(t) = target.track {
                    if !layout.tracks.iter().any(|v| {
                        v.track_id == t.track_id
                            && v.offset_ms == t.offset_ms
                            && v.duration_ms == t.duration_ms
                    }) {
                        continue;
                    }
                    let end = t.offset_ms + t.duration_ms;
                    let dest = crate::audio::assist::chapter_target(
                        layout,
                        self.skip_info()?.rule(),
                        t.offset_ms,
                    );
                    if dest >= end {
                        continue;
                    }
                    (dest, Some((t.offset_ms, end)))
                } else {
                    (-1, None)
                };
                self.start_selection(at, false, selection)?;
                self.sequence.current = order;
                return Ok(());
            }
        })();
        if (!select || result.is_err()) && self.active() {
            (self.selected, self.edition) = previous;
        }
        result
    }

    pub fn advance(&mut self) -> Result<bool> {
        if !self.player.as_ref().is_some_and(Player::may_advance) {
            return Ok(false);
        }
        let order = std::mem::take(&mut self.sequence.current);
        if order.targets.is_empty() && order.cursor.is_none() {
            return Ok(false);
        }
        match self.play_order(order, self.current_selected()) {
            Ok(()) => Ok(true),
            Err("没有更多可播放的内容") => Ok(false),
            Err(e) => Err(e),
        }
    }
    pub fn playing_album(&self) -> Result<(Detail, Option<Vec<u8>>)> {
        let now = self.playing.as_ref().ok_or("当前没有播放任务")?;
        Ok((album::detail(now.album.clone(), true).0, now.cover.clone()))
    }
}
