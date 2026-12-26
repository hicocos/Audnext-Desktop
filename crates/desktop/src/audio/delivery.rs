//! Source changes are tagged by book time. Prefetch can be several seconds
//! ahead of what is audible and must not change the UI or the progress log.
use super::{Flow, Player};
use std::collections::VecDeque;

#[derive(Clone, Copy, Default, Eq, PartialEq, Debug)]
#[repr(i32)]
pub(crate) enum Route {
    #[default]
    Waiting = 0,
    Original = 1,
    Remux = 2,
    Hls = 3,
    Local = 4,
    Recovery = 5,
}

#[derive(Default, Clone, Copy)]
#[repr(C)]
pub(crate) struct Delivery {
    pub route: Route,
    pub buffered_ms: i32,
}

#[derive(Default)]
pub(super) struct Buffer {
    spans: VecDeque<(i64, Route)>,
    pub until: i64,
}

impl Flow {
    pub(super) fn enter(&mut self, at: i64, route: Route) {
        let spans = &mut self.buffer.spans;
        while spans.get(1).is_some_and(|&(from, _)| from <= self.position) {
            spans.pop_front();
        }
        while spans.back().is_some_and(|&(from, _)| from >= at) {
            spans.pop_back();
        }
        if spans.back().is_none_or(|&(_, last)| last != route) {
            spans.push_back((at, route));
        }
    }

    fn delivery(&self) -> Delivery {
        let route = self
            .buffer
            .spans
            .iter()
            .rev()
            .find(|(at, _)| *at <= self.position)
            .map_or(Route::Waiting, |&(_, route)| route);
        Delivery {
            route,
            buffered_ms: self
                .buffer
                .until
                .saturating_sub(self.position)
                .clamp(0, i32::MAX.into()) as i32,
        }
    }
}

impl Player {
    pub fn delivery(&self) -> Delivery {
        self.control.flow.lock().unwrap().delivery()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn future_targets_do_not_change_the_audible_source() {
        let mut flow = Flow::default();
        flow.enter(0, Route::Original);
        flow.buffer.until = 2000;
        flow.position = 1250;
        flow.enter(2000, Route::Hls);
        flow.enter(3500, Route::Original);
        assert_eq!(flow.delivery().route, Route::Original);
        assert_eq!(flow.delivery().buffered_ms, 750);
        flow.position = 2000;
        assert_eq!(flow.delivery().route, Route::Hls);
        flow.enter(3500, Route::Recovery);
        flow.position = 3550;
        assert_eq!(flow.delivery().route, Route::Recovery);
        flow.clear_pcm();
        assert_eq!(flow.delivery().route, Route::Waiting);
        assert_eq!(flow.delivery().buffered_ms, 0);
    }
}
