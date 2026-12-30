use super::*;
use audnext_site::presence::{Platform, Presence};
use std::time::Instant;

#[derive(Default)]
pub(super) struct Reporter {
    last: Option<(Presence, Instant)>,
    pending: Option<(Arc<PageRequest>, tokio::task::JoinHandle<Result<()>>)>,
}

impl Reporter {
    fn due(&self, state: Presence, now: Instant) -> bool {
        match self.last {
            None => state.interval().is_some(),
            Some((previous, when)) => {
                previous != state
                    || state
                        .interval()
                        .is_some_and(|period| now.duration_since(when) >= period)
            }
        }
    }
}

impl Reader {
    // Called only on the reader queue. Do not acquire the account mutex or
    // wait for the network on the transport or UI thread.
    pub fn poll_presence(&mut self, platform: Platform, visible: bool) {
        let Some(account) = &self.session else { return };
        if self.offline
            || self
                .presence
                .pending
                .as_ref()
                .is_some_and(|(_, task)| !task.is_finished())
        {
            return;
        }
        let Ok(session) = account.try_lock() else {
            return;
        };
        if !session.is_active() || !session.rules().presence_state || session.network_state() < 0 {
            self.presence.last = None;
            return;
        }
        drop(session);
        let playing = self
            .player
            .as_ref()
            .is_some_and(|p| p.status().is_ok_and(|s| s.state == 2));
        let signal = Presence {
            platform,
            visible,
            playing,
        };
        let now = Instant::now();
        if !self.presence.due(signal, now) {
            return;
        }
        let account = account.clone();
        let cancel = Arc::new(PageRequest::default());
        let request = cancel.clone();
        let task = self.rt.spawn(async move {
            let check = || request.check();
            MediaReader::interruptible(&account, &check)
                .presence(signal)
                .await
        });
        self.presence.last = Some((signal, now));
        self.presence.pending = Some((cancel, task));
    }

    pub(super) fn stop_presence(&mut self) {
        if let Some((cancel, task)) = self.presence.pending.take() {
            cancel.cancel();
            // Allow any in-progress cookie rotation to complete before logout
            // needs exclusive ownership of the account.
            let _ = self.rt.block_on(task);
        }
        self.presence.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skip_duplicate_polls_but_never_suppress_a_pause() {
        let now = Instant::now();
        let mut reporter = Reporter::default();
        let idle = Presence {
            platform: Platform::Windows,
            visible: false,
            playing: false,
        };
        let playing = Presence {
            playing: true,
            ..idle
        };
        assert!(!reporter.due(idle, now));
        assert!(reporter.due(playing, now));
        reporter.last = Some((playing, now));
        assert!(!reporter.due(playing, now + Duration::from_secs(29)));
        assert!(reporter.due(playing, now + Duration::from_secs(30)));
        assert!(reporter.due(idle, now));
        reporter.last = Some((idle, now));
        assert!(!reporter.due(idle, now + Duration::from_secs(120)));
    }
}
