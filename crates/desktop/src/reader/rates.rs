//! Independent rates are local to a book, not a particular audio revision.
//! Native controls have separate targets for the detail and transport views.
use super::*;
use crate::audio::tempo::valid;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};

const KEY: &str = "playback.rates";
const INVALID: &str = "倍速须为 0.5 至 3 倍，每档 0.05 倍";
const STALE: &str = "播放的书目已变化，请重新打开倍速设置";

pub(super) struct Rates {
    standard: u32,
    titles: BTreeMap<Uuid, u32>,
    owner: Uuid,
}

impl Default for Rates {
    fn default() -> Self {
        Self {
            standard: 100,
            titles: BTreeMap::new(),
            owner: Uuid::new_v4(),
        }
    }
}
impl Rates {
    pub(super) fn speed(&self, item: Uuid) -> u32 {
        self.titles.get(&item).copied().unwrap_or(self.standard)
    }
    fn for_book(&self, item: Option<Uuid>) -> Rate {
        let mut value = Rate {
            token: 0,
            percent: self.standard,
            standard: self.standard,
            independent: 0,
        };
        if let Some(id) = item {
            let mut h = DefaultHasher::new();
            (self.owner, id).hash(&mut h);
            value.token = h.finish().max(1);
            value.percent = self.speed(id);
            value.independent = i32::from(self.titles.contains_key(&id));
        }
        value
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub(crate) struct Rate {
    pub token: u64,
    pub percent: u32,
    pub standard: u32,
    pub independent: i32,
}

impl Reader {
    pub(super) fn load_rates(&mut self) {
        let mut rates = Rates::default();
        if let Some(s) = &self.sync {
            rates.standard = s.speed();
        }
        if let Ok(value) = self.preference(KEY)
            && let Ok(mut titles) = serde_json::from_str::<BTreeMap<Uuid, u32>>(&value)
        {
            titles.retain(|id, v| !id.is_nil() && valid(*v));
            rates.titles = titles;
        }
        self.rates = rates;
    }
    fn rate_target(&self, transport: bool) -> Option<Uuid> {
        let book = if transport {
            self.playing.as_ref()
        } else {
            self.selected.as_ref()
        };
        book.map(|b| b.album.item_id)
    }
    pub fn rate(&self, transport: bool) -> Rate {
        self.rates.for_book(self.rate_target(transport))
    }
    pub fn apply_rate(
        &mut self,
        transport: bool,
        token: u64,
        percent: u32,
        mode: i32,
    ) -> Result<()> {
        self.discard_expired();
        let item = self.rate_target(transport).ok_or(STALE)?;
        let current = self.rate(transport);
        if token == 0 || token != current.token {
            return Err(STALE);
        }
        if !valid(percent) {
            return Err(INVALID);
        }
        match mode {
            0 if current.independent == 0 => self.change_standard(percent)?,
            1 | 2 => {
                let mut titles = self.rates.titles.clone();
                if mode == 1 {
                    titles.insert(item, percent);
                } else {
                    titles.remove(&item);
                }
                self.prefer(KEY, &serde_json::to_string(&titles).map_err(|_| STORAGE)?)?;
                self.rates.titles = titles;
            }
            _ => return Err(STALE),
        }
        self.refresh_playing_rate();
        Ok(())
    }
    fn change_standard(&mut self, percent: u32) -> Result<()> {
        self.sync.as_ref().ok_or(SIGN_IN)?.set_speed(percent)?;
        self.rates.standard = percent;
        Ok(())
    }
    fn refresh_playing_rate(&self) {
        if let Some(player) = &self.player {
            player.set_speed(self.rate(true).percent);
        }
    }
    // Existing callers set the active rate without changing its scope.
    pub fn set_speed(&mut self, percent: u32) -> Result<()> {
        if !valid(percent) {
            return Err(INVALID);
        }
        let transport = self.playing.is_some();
        let current = self.rate(transport);
        if current.token != 0 {
            return self.apply_rate(transport, current.token, percent, current.independent);
        }
        self.change_standard(percent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rate_snapshot_identifies_the_book_and_login() {
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let mut rates = Rates::default();
        rates.titles.insert(a, 135);
        rates.standard = 110;
        assert_eq!(rates.for_book(Some(a)).percent, 135);
        assert_eq!(rates.for_book(Some(b)).percent, 110);
        assert_ne!(rates.for_book(Some(a)).token, rates.for_book(Some(b)).token);
        assert_ne!(
            rates.for_book(Some(a)).token,
            Rates::default().for_book(Some(a)).token
        );
        assert_eq!(rates.for_book(None).token, 0);
    }
}
