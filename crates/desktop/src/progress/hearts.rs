//! Track likes are independent of the user's album shelf. Never publish an
//! in-flight reply into a different book, version or reader.
use super::*;
use std::collections::HashSet;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Heart {
    pub token: u64,
    pub state: i32, // -2 unsupported, -1 unknown, 0 not saved, 1 saved
}
impl Default for Heart {
    fn default() -> Self {
        Self {
            token: 0,
            state: -2,
        }
    }
}

#[derive(Default)]
struct Data {
    current: Option<(Uuid, Uuid, Uuid)>,
    tracks: Option<HashSet<Uuid>>,
}
#[derive(Default, Clone)]
pub(super) struct Hearts(Arc<Mutex<Data>>);
impl Service {
    pub fn follow_tracks(&self, item: Uuid, version: Uuid) {
        let id = Uuid::new_v4();
        *self.hearts.0.lock().unwrap() = Data {
            current: Some((item, version, id)),
            tracks: None,
        };
        let _ = self.log.tx.send(Signal::Tracks(item, version, id));
    }
    pub fn track_status(&self, item: Uuid, version: Uuid, track: Uuid) -> Heart {
        let data = self.hearts.0.lock().unwrap();
        if let Some((book, media, nonce)) = data.current
            && book == item
            && media == version
        {
            Heart {
                token: token(&nonce.to_string(), &track.to_string()),
                state: data
                    .tracks
                    .as_ref()
                    .map_or(-1, |v| v.contains(&track).into()),
            }
        } else {
            Heart::default()
        }
    }
    pub fn set_like(&self, item: Uuid, track: Uuid, save: bool) {
        let mut data = self.hearts.0.lock().unwrap();
        if data.current.is_some_and(|v| v.0 == item)
            && let Some(tracks) = &mut data.tracks
        {
            if save {
                tracks.insert(track);
            } else {
                tracks.remove(&track);
            }
        }
    }
    pub fn set_tracks(&self, item: Uuid, version: Uuid, tracks: Vec<Uuid>) {
        let mut data = self.hearts.0.lock().unwrap();
        if data.current.is_some_and(|v| v.0 == item && v.1 == version) {
            data.tracks = Some(tracks.into_iter().collect());
        }
    }
}
impl Worker {
    pub(super) fn fetch_tracks(&self, item: Uuid, version: Uuid, nonce: Uuid) {
        let expected = Some((item, version, nonce));
        if self.hearts.0.lock().unwrap().current != expected {
            return;
        }
        let _ = self.call(async |s| {
            let result = s.favorite_tracks(item).await?;
            let mut shared = self.hearts.0.lock().unwrap();
            if shared.current == expected && result.media_version_id == Some(version) {
                shared.tracks = Some(result.track_ids.into_iter().collect());
            }
            Ok(())
        });
    }
}
