//! Whole-book coordinates and conditional target selection. IDs are parsed UUIDs.
use std::collections::HashSet;

#[derive(Clone, Copy)]
pub struct Track {
    pub id: u128,
    pub offset_ms: i64,
    pub duration_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub media_version_id: u128,
    pub track_id: u128,
    pub book_ms: i64,
    pub track_ms: i64,
}

pub struct Timeline {
    version: u128,
    duration_ms: i64,
    tracks: Vec<Track>,
}

impl Timeline {
    pub fn new(version: u128, duration_ms: i64, tracks: Vec<Track>) -> Option<Self> {
        let mut ids = HashSet::with_capacity(tracks.len());
        let mut end = 0;
        for t in &tracks {
            if !ids.insert(t.id) || t.offset_ms != end || t.duration_ms <= 0 {
                return None;
            }
            end = t.offset_ms.checked_add(t.duration_ms)?;
        }
        (end > 0 && end == duration_ms).then_some(Self {
            version,
            duration_ms,
            tracks,
        })
    }

    fn track(&self, at: i64) -> Track {
        let next = self.tracks.partition_point(|t| t.offset_ms <= at);
        self.tracks[next - 1]
    }

    /// Normal seek requests send only this position, including on older servers.
    pub fn position(&self, book_ms: i64) -> Position {
        let book_ms = book_ms.clamp(0, self.duration_ms);
        let track = self.track(book_ms);
        Position {
            media_version_id: self.version,
            track_id: track.id,
            book_ms,
            track_ms: book_ms - track.offset_ms,
        }
    }

    /// Validate a ready response including its server-selected position.
    pub fn window(&self, target: Target, at: Position, resource: Resource) -> Option<Window> {
        if self.position(at.book_ms) != at {
            return None;
        }
        match resource.source {
            Source::Manifest(None) => {}
            Source::Track(id) | Source::Artifact(id) | Source::Manifest(Some(id))
                if id == at.track_id => {}
            _ => return None,
        }
        let track = self.track(at.book_ms);
        let track_end = track.offset_ms + track.duration_ms;
        let start = resource.time_origin_ms;
        let end = resource.window_end_ms.unwrap_or(track_end);
        (start >= track.offset_ms && end <= track_end && (start..end).contains(&at.book_ms))
            .then_some(Window {
                target,
                at,
                start,
                end,
            })
    }
}

#[derive(Clone, Copy)]
pub enum Source {
    Track(u128),
    Artifact(u128),
    Manifest(Option<u128>),
}

#[derive(Clone, Copy)]
pub struct Resource {
    pub source: Source,
    pub time_origin_ms: i64,
    pub window_end_ms: Option<i64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub session_id: u128,
    pub target_id: u128,
    pub track_selection: bool,
    /// Increment locally on every foreground seek, even when reusing a target.
    pub generation: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Window {
    target: Target,
    at: Position,
    start: i64,
    end: i64,
}

#[derive(Clone, Copy)]
pub struct Buffer {
    pub dynamic: bool,
    pub loading: bool,
    /// Media milliseconds buffered from this resource's time origin.
    pub buffered_ms: i64,
}

impl Window {
    pub fn seek_offset_ms(&self) -> i64 {
        self.at.book_ms - self.start
    }

    /// Selection invalidates older HLS URLs. Wait for the final segment and
    /// at most 12 seconds of real playback time remaining.
    pub fn prefetch(
        &self,
        timeline: &Timeline,
        book_ms: i64,
        speed: f32,
        buffer: Buffer,
    ) -> Option<Prefetch> {
        if !self.target.track_selection
            || self.at.media_version_id != timeline.version
            || self.end >= timeline.duration_ms
            || !(self.start..self.end).contains(&book_ms)
            || buffer.dynamic
            || buffer.loading
            || buffer.buffered_ms < self.end - self.start
            || !speed.is_finite()
            || self.end - book_ms > (12_000.0 * speed) as i64
        {
            return None;
        }
        Some(Prefetch {
            from: *self,
            position: timeline.position(self.end),
        })
    }
}

/// Queuing never advances the playback clock. Discard the plan on HTTP 409.
pub struct Prefetch {
    from: Window,
    pub position: Position,
}

impl Prefetch {
    pub fn if_target_id(&self) -> u128 {
        self.from.target.target_id
    }

    /// A stale or overlapping window must not enter the queue.
    pub fn accept(self, current: &Window, next: Window) -> Option<Window> {
        (self.from == *current
            && next.target.session_id == current.target.session_id
            && next.target.generation == current.target.generation
            && next.at == self.position
            && next.start == current.end)
            .then_some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Track = Track {
        id: 1,
        offset_ms: 0,
        duration_ms: 60_000,
    };
    const B: Track = Track {
        id: 2,
        offset_ms: 60_000,
        duration_ms: 90_000,
    };
    const CURRENT: Target = Target {
        session_id: 5,
        target_id: 9,
        track_selection: true,
        generation: 1,
    };
    const FULL: Buffer = Buffer {
        dynamic: false,
        loading: false,
        buffered_ms: 30_000,
    };

    fn book() -> Timeline {
        Timeline::new(7, 150_000, vec![A, B]).unwrap()
    }

    fn ready(t: &Timeline, at: i64, start: i64, end: i64, source: Source) -> Option<Window> {
        t.window(
            CURRENT,
            t.position(at),
            Resource {
                source,
                time_origin_ms: start,
                window_end_ms: Some(end),
            },
        )
    }

    #[test]
    fn validates_tracks_and_maps_whole_book_milliseconds() {
        let t = book();
        assert_eq!(t.position(-1).book_ms, 0);
        assert_eq!(t.position(59_999).track_id, 1);
        assert_eq!(t.position(60_000).track_id, 2);
        assert_eq!(t.position(60_000).track_ms, 0);
        assert_eq!(t.position(150_001).track_ms, 90_000);
        assert!(Timeline::new(7, 0, vec![]).is_none());
        for b in [
            Track { id: 1, ..B },
            Track {
                offset_ms: 59_999,
                ..B
            },
            Track {
                duration_ms: i64::MAX,
                ..B
            },
        ] {
            assert!(Timeline::new(7, 150_000, vec![A, b]).is_none());
        }
    }

    #[test]
    fn bounds_seek_and_rejects_wrong_resources() {
        let t = book();
        let mp4 = Source::Artifact(2);
        let w = ready(&t, 75_000, 60_000, 150_000, mp4).unwrap();
        assert_eq!(w.seek_offset_ms(), 15_000);
        assert!(
            w.prefetch(
                &t,
                149_000,
                1.0,
                Buffer {
                    buffered_ms: 90_000,
                    ..FULL
                }
            )
            .is_none()
        );
        assert!(ready(&t, 75_000, 60_000, 150_000, Source::Track(1)).is_none());
        for (start, end) in [(59_999, 150_000), (60_000, 75_000), (60_000, 150_001)] {
            assert!(ready(&t, 75_000, start, end, mp4).is_none());
        }
    }

    #[test]
    fn complete_hls_and_server_capability_are_required_for_selection() {
        let t = book();
        let mut w = ready(&t, 0, 0, 30_000, Source::Manifest(None)).unwrap();
        for incomplete in [
            Buffer {
                loading: true,
                ..FULL
            },
            Buffer {
                dynamic: true,
                ..FULL
            },
            Buffer {
                buffered_ms: 29_999,
                ..FULL
            },
        ] {
            assert!(w.prefetch(&t, 29_000, 1.0, incomplete).is_none());
        }
        assert!(w.prefetch(&t, 12_000, 1.0, FULL).is_none());
        let plan = w.prefetch(&t, 12_000, 2.0, FULL).unwrap();
        assert_eq!(plan.position, t.position(30_000));
        assert_eq!(plan.if_target_id(), 9);
        let overlap = ready(&t, 30_000, 0, 60_000, Source::Track(1)).unwrap();
        assert!(plan.accept(&w, overlap).is_none());
        w.target.track_selection = false;
        assert!(w.prefetch(&t, 29_000, 1.0, FULL).is_none());
    }

    #[test]
    fn queued_direct_track_must_still_be_current_and_does_not_advance_progress() {
        let t = book();
        let w = ready(&t, 30_000, 30_000, 60_000, Source::Manifest(Some(1))).unwrap();
        let plan = || w.prefetch(&t, 59_000, 1.0, FULL).unwrap();
        let next = t
            .window(
                Target {
                    target_id: 10,
                    ..CURRENT
                },
                plan().position,
                Resource {
                    source: Source::Track(2),
                    time_origin_ms: 60_000,
                    window_end_ms: None,
                },
            )
            .unwrap();
        assert!(plan().accept(&w, next).is_some());
        assert_eq!(w.at, t.position(30_000));
        for changed in [
            Target {
                target_id: 15,
                ..CURRENT
            },
            Target {
                generation: 2,
                ..CURRENT
            },
        ] {
            assert!(
                plan()
                    .accept(
                        &Window {
                            target: changed,
                            ..w
                        },
                        next
                    )
                    .is_none()
            );
        }
    }
}
