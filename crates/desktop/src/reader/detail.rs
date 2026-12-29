//! Overlap independent album reads. Commit only verified, current results.
use super::pending::Pending;
use super::*;
use audnext_site::{media::Artwork, skip::Rule};
use std::time::Instant;

type Picture = (artwork::CoverRequest, Result<Artwork>);

#[derive(Default)]
pub(super) struct Extras {
    id: Uuid,
    version: Option<Uuid>,
    cover: Option<Cover>,
    picture: Option<Pending<Picture>>,
    rule: Option<Pending<Rule>>,
}
impl Extras {
    pub fn forget_art(&mut self, id: Uuid) {
        if self.id == id {
            self.picture = None;
        }
    }
}

impl Reader {
    fn start_picture(
        &self,
        session: &Arc<Mutex<Session>>,
        id: Uuid,
        cover: &Cover,
    ) -> Pending<Picture> {
        let request = self.cover_request(id, cover, 480);
        let account = session.clone();
        Pending::start(&self.rt, |cancel| async move {
            let live = || cancel.check();
            let result = request
                .fetch(&MediaReader::interruptible(&account, &live))
                .await;
            Ok((request, result))
        })
    }

    pub(super) fn poll_extras(&mut self) {
        if self.extras.picture.is_none() && self.extras.rule.is_none() {
            return;
        }
        let id = self.extras.id;
        let version = self.extras.version;
        if !self.active()
            || !self.playing.as_ref().is_some_and(|p| {
                p.online_detail && p.album.item_id == id && p.album.media_version_id == version
            })
        {
            self.extras = Extras::default();
            return;
        }
        let now = Some(Instant::now());
        if let Some(Ok(rule)) = Pending::collect(&mut self.extras.rule, now)
            && let Ok(store) = self.skip_store()
            && store.accept(id, rule).is_ok()
        {
            // set_rule only schedules future boundaries. Never seek over
            // speech that started while the remote rule was in flight.
            let _ = self.apply_playing_rule(id, &store);
        }
        if let Some(Ok((request, response))) = Pending::collect(&mut self.extras.picture, now)
            && self
                .playing
                .as_ref()
                .is_some_and(|p| p.album.cover == self.extras.cover)
            && let Ok(png) = self.finish_cover(request, response)
        {
            for book in [&mut self.playing, &mut self.selected]
                .into_iter()
                .flatten()
            {
                if book.online_detail
                    && book.album.item_id == id
                    && book.album.media_version_id == version
                    && book.album.cover == self.extras.cover
                {
                    book.cover = Some(png.clone());
                }
            }
            self.jacket_revision = self.jacket_revision.wrapping_add(1).max(1);
        }
    }

    pub(super) fn online_album(&mut self, id: Uuid) -> Result<(Detail, Option<Vec<u8>>)> {
        self.load_album(id, None)
    }

    pub(super) fn load_album(
        &mut self,
        id: Uuid,
        quick: Option<&mut Extras>,
    ) -> Result<(Detail, Option<Vec<u8>>)> {
        if self.extras.id == id {
            self.extras = Extras::default();
        }
        let session = self.session.as_ref().ok_or(SIGN_IN)?;
        let store = self.skip_store()?;
        // A card is only a hint. The detail GET is still mandatory, and
        // neither the artwork nor an optional read can grant playback.
        let hint = self
            .pages
            .items
            .iter()
            .find_map(|(item, thumbnail)| match thumbnail {
                Some(Thumbnail::Jacket(cover)) if *item == id => Some(cover.clone()),
                _ => None,
            });
        let mut picture = hint
            .as_ref()
            .map(|cover| self.start_picture(session, id, cover));
        let mut rule = (self.web_playback
            && self.pages.playable.contains(&id)
            && store.can_read(id))
        .then(|| {
            let account = session.clone();
            Pending::start(&self.rt, |cancel| async move {
                let live = || cancel.check();
                MediaReader::interruptible(&account, &live)
                    .skip_rule(id)
                    .await
            })
        });
        let result = self.rt.block_on(async {
            let album = MediaReader::new(session).album(id).await?;
            let s = session.lock().await;
            let download = s.download_allowed(&album);
            Result::Ok((album, s.web_playback(), download))
        });
        if (result
            .as_ref()
            .is_err_and(|e| audnext_site::download::denied(e))
            || result
                .as_ref()
                .is_ok_and(|(a, _, _)| !a.permissions.download || !a.permissions.play))
            && let Some(d) = &self.downloads
        {
            let _ = d
                .catalog
                .step(id, downloads::READY, downloads::DENIED, "请联网重新验证");
        }
        if let Some(now) = &self.playing
            && now.album.item_id == id
            && match &result {
                Ok((album, allowed, download)) => {
                    !allowed || !album.permissions.play || (now.local && !download)
                }
                Err(e) => audnext_site::download::denied(e),
            }
        {
            let _ = self.stop();
        }
        self.discard_expired();
        if let Err(error) = &result
            && audnext_site::download::denied(error)
        {
            self.remove_artwork(id);
            self.invalidate_denied(error);
        }
        let (album, allowed, download) = result?;
        let (detail, edition) = album::detail(album.clone(), allowed);
        let confirmed = album
            .cover
            .as_ref()
            .filter(|c| Some(c.media_version_id) == album.media_version_id);
        if confirmed != hint.as_ref() {
            self.thumbnails.forget(id);
            let session = self.session.as_ref().ok_or(SIGN_IN)?;
            picture = confirmed.map(|cover| self.start_picture(session, id, cover));
        }
        // A single grace period for both optional GETs, including the first
        // click before any thumbnail is displayed. Keep the same GETs alive.
        let deadline = (quick.is_some() && edition.is_some())
            .then(|| Instant::now() + Duration::from_millis(80));
        if edition.is_none() {
            rule = None;
        } else if rule.is_none() {
            if quick.is_some() {
                // A pending edit already supplies the authoritative local rule.
                if let Some(service) = &self.sync {
                    let _ = service.action(0, 0);
                }
            } else {
                let session = self.session.as_ref().ok_or(SIGN_IN)?;
                self.rt.block_on(async {
                    let mut s = session.lock().await;
                    let _ = store.reconcile(&mut s, id, true).await;
                });
            }
        }
        let cover = match Pending::collect(&mut picture, deadline) {
            Some(Ok((request, response))) => self.finish_cover(request, response).ok(),
            None if picture.is_some() => confirmed
                .and_then(|c| self.thumbnails.displayed(id, c))
                .map(<[u8]>::to_vec),
            _ => {
                self.remove_artwork(id);
                None
            }
        };
        if let Some(Ok(received)) = Pending::collect(&mut rule, deadline) {
            let _ = store.accept(id, received);
        }
        self.discard_expired();
        if !self.active() {
            return Err(SIGN_IN);
        }
        if edition.is_some() {
            self.apply_playing_rule(id, &store)?;
        }
        if let Some(extras) = quick {
            *extras = Extras {
                id,
                version: album.media_version_id,
                cover: confirmed.cloned(),
                picture,
                rule,
            };
        }
        if let Some(now) = self.playing.as_mut()
            && now.online_detail
            && now.album.item_id == id
            && now.album.media_version_id == album.media_version_id
            && now.album.cover != album.cover
        {
            now.album.cover.clone_from(&album.cover);
            now.cover.clone_from(&cover);
            self.jacket_revision = self.jacket_revision.wrapping_add(1).max(1);
        }
        let mut selected = Selected {
            album,
            cover: cover.clone(),
            allowed: download && edition.is_some(),
            online_detail: true,
            local: false,
        };
        // A fresh detail should follow an already active player, even if the
        // default source has since changed. Manual choices only affect this view.
        let active = self.playing.as_ref().filter(|now| {
            now.album.item_id == id
                && now.album.media_version_id == selected.album.media_version_id
                && self
                    .player
                    .as_ref()
                    .is_some_and(|v| v.status().is_ok_and(|s| (1..=3).contains(&s.state)))
        });
        let prefer_local =
            active.map_or(self.prefs.prefer_local, |p| p.local || self.substituted());
        selected.local = prefer_local
            && selected.allowed
            && self.downloads.as_ref().is_some_and(|d| {
                d.status(Some(&selected))
                    .is_ok_and(|v| v.status.allowed != 0 && v.status.state == downloads::READY)
            });
        self.selected = Some(selected);
        self.edition = edition;
        self.label_bookmarks();
        Ok((detail, cover))
    }
}
