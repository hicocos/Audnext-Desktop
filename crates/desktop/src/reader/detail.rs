//! Overlap independent album reads. Commit only verified, current results.
use super::*;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

const USE_VISIBLE: &str = "沿用当前书架封面";

impl Reader {
    pub(super) fn online_album(&mut self, id: Uuid) -> Result<(Detail, Option<Vec<u8>>)> {
        self.load_album(id, false)
    }

    pub(super) fn load_album(
        &mut self,
        id: Uuid,
        quick: bool,
    ) -> Result<(Detail, Option<Vec<u8>>)> {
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
        let anticipated = hint.as_ref().map(|c| self.cover_request(id, c, 480));
        let visible = quick
            && hint
                .as_ref()
                .is_some_and(|c| self.thumbnails.displayed(id, c).is_some());
        let read_rule =
            self.web_playback && self.pages.playable.contains(&id) && store.can_read(id);
        let (result, early_art, early_rule) = self.rt.block_on(async {
            let confirmed_at = OnceLock::new();
            let cancel_art = AtomicBool::new(false);
            let cancel_rule = AtomicBool::new(false);
            let check = |flag: &AtomicBool| {
                if flag.load(Ordering::Relaxed) { Err(INVALID_PAGE) } else { Ok(()) }
            };
            // Only the two optional GETs are interruptible. A credential
            // refresh always runs to completion, including on permission loss.
            tokio::join!(biased;
                async {
                    let result = MediaReader::new(session).album(id).await;
                    if !result.as_ref().is_ok_and(|a| {
                        a.cover == hint && a.media_version_id == hint.as_ref().map(|c| c.media_version_id)
                    }) {
                        cancel_art.store(true, Ordering::Relaxed);
                    }
                    if !result.as_ref().is_ok_and(|a| a.permissions.play && a.timeline.is_some()) {
                        cancel_rule.store(true, Ordering::Relaxed);
                    }
                    let album = result?;
                    if visible && album.permissions.play && album.timeline.is_some() {
                        let _ = confirmed_at.set(Instant::now());
                    }
                    let s = session.lock().await;
                    let download = s.download_allowed(&album);
                    Result::Ok((album, s.web_playback(), download))
                },
                async {
                    let request = anticipated.as_ref()?;
                    // For quick play only, allow the larger image two more
                    // 40 ms cancellation ticks after the detail is confirmed.
                    let live = || {
                        check(&cancel_art)?;
                        if confirmed_at.get().is_some_and(|at| at.elapsed() >= Duration::from_millis(80)) {
                            return Err(USE_VISIBLE);
                        }
                        Ok(())
                    };
                    Some(request.fetch(&MediaReader::interruptible(session, &live)).await)
                },
                async {
                    if !read_rule { return None; }
                    let live = || check(&cancel_rule);
                    Some(MediaReader::interruptible(session, &live).skip_rule(id).await)
                }
            )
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
            // Also cancel stale thumbnails still in flight for this card.
            self.thumbnails.forget(id);
        }
        let (request, ready) = if confirmed == hint.as_ref() {
            (anticipated, early_art)
        } else {
            // A replacement version or cover must use its own ETag and URL.
            (confirmed.map(|c| self.cover_request(id, c, 480)), None)
        };
        let session = self.session.as_ref().ok_or(SIGN_IN)?;
        let (artwork, ()) = self.rt.block_on(async {
            tokio::join!(biased;
                async {
                    let request = request?;
                    let result = match ready {
                        Some(result) => result,
                        None => request.fetch(&MediaReader::new(session)).await,
                    };
                    Some((request, result))
                },
                async {
                    if edition.is_some() && early_rule.is_none() {
                        // A pending edit is sent only after access is confirmed.
                        let mut s = session.lock().await;
                        let _ = store.reconcile(&mut s, id, true).await;
                    }
                }
            )
        });
        self.discard_expired();
        if !self.active() {
            return Err(SIGN_IN);
        }
        let cover = if let Some((request, response)) = artwork {
            match response {
                // Only the matching on-screen rendering qualifies. A real
                // refusal or replacement never takes this path. Do not save
                // the small picture under the large one's cache key.
                Err(USE_VISIBLE) => confirmed
                    .and_then(|c| self.thumbnails.displayed(id, c))
                    .map(<[u8]>::to_vec),
                other => self.finish_cover(request, other).ok(),
            }
        } else {
            self.remove_artwork(id);
            None
        };
        if edition.is_some() {
            if let Some(Ok(rule)) = early_rule {
                let _ = store.accept(id, rule);
            }
            self.apply_playing_rule(id, &store)?;
        }
        if let Some(now) = self.playing.as_mut()
            && now.online_detail
            && now.album.item_id == id
            && now.album.media_version_id == album.media_version_id
            && now.album.cover != album.cover
        {
            now.album.cover.clone_from(&album.cover);
            now.cover.clone_from(&cover);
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
