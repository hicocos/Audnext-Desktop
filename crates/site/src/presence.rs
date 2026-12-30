//! Best-effort live activity. Nothing here is part of a progress batch.
use crate::{Result, media::MediaReader};
use reqwest::{Method, StatusCode};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    MacOS,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Presence {
    pub platform: Platform,
    pub visible: bool,
    pub playing: bool,
}

impl Presence {
    pub fn interval(self) -> Option<Duration> {
        if self.playing {
            Some(Duration::from_secs(30))
        } else if self.visible {
            Some(Duration::from_secs(60))
        } else {
            None
        }
    }

    fn query(self) -> [(&'static str, &'static str); 2] {
        let platform = match self.platform {
            Platform::Windows => "windows",
            Platform::MacOS => "macos",
        };
        let state = match (self.visible, self.playing) {
            (true, true) => "playing",
            (true, false) => "foreground",
            (false, true) => "background_playing",
            (false, false) => "idle",
        };
        [("client", platform), ("state", state)]
    }
}

impl MediaReader<'_> {
    pub async fn presence(&self, signal: Presence) -> Result<()> {
        self.shared_request(
            Method::PUT,
            "me/presence",
            StatusCode::NO_CONTENT,
            false,
            |r| r.query(&signal.query()).timeout(Duration::from_secs(5)),
        )
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_and_platform_are_independent() {
        for (platform, name) in [(Platform::MacOS, "macos"), (Platform::Windows, "windows")] {
            for (visible, playing, state, seconds) in [
                (true, false, "foreground", Some(60)),
                (true, true, "playing", Some(30)),
                (false, true, "background_playing", Some(30)),
                (false, false, "idle", None),
            ] {
                let status = Presence {
                    platform,
                    visible,
                    playing,
                };
                assert_eq!(status.query(), [("client", name), ("state", state)]);
                assert_eq!(status.interval().map(|d| d.as_secs()), seconds);
            }
        }
    }
}
