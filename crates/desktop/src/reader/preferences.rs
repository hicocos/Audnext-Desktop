//! Per-device playback preferences. Bedtime coordinates are private: a timer
//! that is cancelled, replaced or manually stopped never creates a record.
use super::{
    library::clock,
    panels::{Command as Cmd, Entry, Panel},
    *,
};
use audnext_site::media::PlaybackMode;
use serde::{Deserialize, Serialize};

const JUMPS: [u32; 5] = [5, 10, 15, 30, 60];
const REWINDS: [u32; 6] = [0, 3, 5, 10, 15, 30];
const STORAGE_KEY: &str = "listening.prefs";
const STALE: &str = "睡前位置已变更，请重新打开";

#[derive(Clone, Serialize, Deserialize)]
struct Bedtime {
    id: Uuid,
    item: Uuid,
    version: Uuid,
    title: String,
    start: i64,
    end: Option<i64>,
    created: i64,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub jump: u32,
    pub rewind: u32,
    pub continuous: bool,
    pub auto_finish: bool,
    pub fallback: bool,
    pub prefer_local: bool,
    pub mode: PlaybackMode,
    enabled: bool,
    last: Option<Bedtime>,
    #[serde(skip)]
    pending: Option<Bedtime>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            jump: 15,
            rewind: 0,
            continuous: true,
            auto_finish: true,
            fallback: false,
            prefer_local: false,
            mode: PlaybackMode::Auto,
            enabled: true,
            last: None,
            pending: None,
        }
    }
}
impl Preferences {
    pub(super) fn load(raw: &str) -> Self {
        let mut v: Self = serde_json::from_str(raw).unwrap_or_default();
        if !JUMPS.contains(&v.jump) {
            v.jump = 15;
        }
        if !REWINDS.contains(&v.rewind) {
            v.rewind = 0;
        }
        if !v.enabled {
            v.last = None;
        }
        v
    }
    pub(super) fn cancel_pending(&mut self) {
        self.pending = None;
    }
    fn encode(&self) -> Result<String> {
        serde_json::to_string(self).map_err(|_| STORAGE)
    }
}
impl Bedtime {
    fn target(&self, minutes: i64) -> Option<i64> {
        if minutes == 0 {
            return Some(self.start);
        }
        if ![5, 10, 15, 30].contains(&minutes) {
            return None;
        }
        self.end?
            .checked_sub(minutes * 60000)
            .filter(|v| *v > self.start)
    }
    fn entry(&self) -> Entry {
        let stamp = time::OffsetDateTime::from_unix_timestamp(self.created)
            .ok()
            .and_then(|t| t.checked_to_offset(time::UtcOffset::from_hms(8, 0, 0).ok()?))
            .map_or(String::new(), |t| {
                format!("{} {:02}:{:02} 北京时间", t.date(), t.hour(), t.minute())
            });
        let mut info = format!("{stamp}  ·  从 {} 开始", clock(self.start));
        if let Some(end) = self.end {
            info.push_str(&format!("  ·  在 {} 暂停", clock(end)));
        }
        let mut actions = vec![Cmd::new("从定时起点听", "bedtime.play").key(self.id)];
        for minutes in [5, 10, 15, 30] {
            if self.target(minutes).is_some() {
                actions.push(
                    Cmd::new(&format!("停止前 {minutes} 分钟"), "bedtime.play")
                        .key(self.id)
                        .arg(minutes),
                );
            }
        }
        actions.push(
            Cmd::new("清除记录", "bedtime.clear")
                .key(self.id)
                .confirm("仅清除本机的睡前回听记录？站点收听进度不变。"),
        );
        Entry {
            title: format!("睡前回听  ·  {}", self.title),
            info,
            actions,
            ..Default::default()
        }
    }
}

impl Reader {
    pub fn jump_seconds(&self) -> u32 {
        self.prefs.jump
    }
    pub(super) fn start_bedtime(&mut self, mode: i32) {
        if mode == 0 {
            self.prefs.pending = None;
        } else if matches!(mode, 1 | 2) && self.prefs.enabled {
            self.prefs.pending = self.playing.as_ref().and_then(|v| {
                let start = self.player.as_ref()?.status().ok()?.position;
                let book = &v.album;
                if !(0..book.duration_ms?).contains(&start) {
                    return None;
                }
                Some(Bedtime {
                    id: Uuid::new_v4(),
                    item: book.item_id,
                    version: book.media_version_id?,
                    title: book.title.chars().take(256).collect(),
                    start,
                    end: None,
                    created: time::OffsetDateTime::now_utc().unix_timestamp(),
                })
            });
        }
    }

    pub(super) fn record_bedtime(&mut self) {
        if self.prefs.pending.is_none() || self.sleep().mode != 3 {
            return;
        }
        let Some(mut point) = self.prefs.pending.take() else {
            return;
        };
        let (Some(now), Some(state)) = (
            &self.playing,
            self.player.as_ref().and_then(|p| p.status().ok()),
        ) else {
            return;
        };
        if point.item == now.album.item_id && Some(point.version) == now.album.media_version_id {
            if state.position == point.start {
                return;
            }
            if state.position > point.start {
                point.end = Some(state.position);
            }
        }
        self.prefs.last = Some(point);
        if let Ok(json) = self.prefs.encode() {
            let _ = self.prefer(STORAGE_KEY, &json);
        }
    }

    pub(super) fn bedtime_shortcut(&self, p: &mut Panel) {
        if let Some(record) = &self.prefs.last {
            p.rows.insert(0, record.entry());
        }
    }

    fn back_to_bedtime(&mut self, slot: &Bedtime, minutes: i64) -> Result<Panel> {
        let at = slot.target(minutes).ok_or(STALE)?;
        self.play_saved(slot.item, slot.version, at, None)
    }
    pub(super) fn play_saved(
        &mut self,
        item: Uuid,
        version: Uuid,
        at: i64,
        expected: Option<audnext_site::media::Point>,
    ) -> Result<Panel> {
        let previous = (self.selected.take(), self.edition.take());
        let open = (|| {
            if self.offline {
                self.local_album(item)?;
            } else {
                self.online_album(item)?;
            }
            let edition = self.edition.as_ref().ok_or("请确认本书仍可播放")?;
            if edition.layout.media_version_id != version
                || expected.is_some_and(|p| library::point(&edition.layout, at).ok() != Some(p))
                || !(0..edition.layout.duration_ms).contains(&at)
            {
                return Err("音频版本已变化，请打开现有版本收听");
            }
            if self.current_selected() && self.status().is_ok_and(|s| matches!(s.state, 1..=3)) {
                self.control(3, at)?;
                self.control(2, 0)?;
            } else {
                let probe = self.player.as_ref().is_some_and(Player::probing);
                self.start(at, probe)?;
            }
            Ok(Panel {
                navigate: "playing".into(),
                ..Default::default()
            })
        })();
        if open.is_err() && self.active() {
            (self.selected, self.edition) = previous;
        }
        open
    }
    pub(super) fn playback_preferences(&mut self, op: &str, key: &str, arg: i64) -> Result<Panel> {
        self.record_bedtime();
        let mut v = self.prefs.clone();
        let value = u32::try_from(arg).map_err(|_| INVALID_PAGE)?;
        match op {
            "playback" => (),
            "playback.jump" if JUMPS.contains(&value) => v.jump = value,
            "playback.rewind" if REWINDS.contains(&value) => v.rewind = value,
            "playback.next" if value < 2 => v.continuous = value != 0,
            "playback.complete" if value < 2 => v.auto_finish = value != 0,
            "playback.mode" if value < 3 => {
                v.mode = match value {
                    1 => PlaybackMode::DirectOnly,
                    2 => PlaybackMode::Hls,
                    _ => PlaybackMode::Auto,
                }
            }
            "playback.local" if value < 2 => v.prefer_local = value != 0,
            "playback.fallback" if value < 2 => v.fallback = value != 0,
            "bedtime.enable" if value < 2 => {
                v.enabled = value != 0;
                if !v.enabled {
                    v.last = None;
                    v.pending = None;
                }
            }
            "bedtime.play" | "bedtime.clear" => {
                let slot = v
                    .last
                    .as_ref()
                    .filter(|p| p.id.to_string() == key)
                    .ok_or(STALE)?;
                if op == "bedtime.play" {
                    return self.back_to_bedtime(slot, arg);
                }
                v.last = None;
            }
            _ => return Err(INVALID_PAGE),
        }
        if op != "playback" {
            self.prefer(STORAGE_KEY, &v.encode()?)?;
            self.prefs = v.clone();
            if let Some(player) = &self.player {
                player.rewind(v.rewind);
                if op == "playback.complete" {
                    player.set_auto_finish(v.auto_finish);
                }
            }
        }

        let presets = |values: &[u32], current: u32, op: &str| {
            values
                .iter()
                .map(|&n| {
                    let name = if n == 0 {
                        "关闭".into()
                    } else {
                        format!("{n} 秒")
                    };
                    let label = if n == current {
                        format!("✓ {name}")
                    } else {
                        name
                    };
                    Cmd::new(&label, op).arg(i64::from(n))
                })
                .collect::<Vec<_>>()
        };
        let next = if v.continuous {
            "关闭自动连播"
        } else {
            "开启自动连播"
        };
        let remember = if v.enabled {
            Cmd::new("关闭并清除记录", "bedtime.enable")
                .confirm("关闭睡前回听并清除此账号在本机的回听记录？")
        } else {
            Cmd::new("记住睡前位置", "bedtime.enable").arg(1)
        };
        let mut p = Panel {
            title: "播放设置".into(),
            note: "按账号保存在本机。".into(),
            actions: vec![
                Cmd::new("音效与快节奏", "sound"),
                Cmd::new("音频输出", "output"),
                Cmd::new("本机字幕", "subtitles"),
            ],
            rows: vec![
                Entry {
                    title: "快进与快退".into(),
                    info: "播放器、迷你窗口与媒体键共用此间隔。".into(),
                    actions: presets(&JUMPS, v.jump, "playback.jump"),
                    ..Default::default()
                },
                Entry {
                    title: "恢复播放时回退".into(),
                    info: "从上次进度续听或手动暂停满 30 秒后生效。精确跳转与按章定时不回退。"
                        .into(),
                    actions: presets(&REWINDS, v.rewind, "playback.rewind"),
                    ..Default::default()
                },
                Entry {
                    title: "书单、收藏与同系列自动连播".into(),
                    info: "书单与收藏按队列播放。独立收听整本专辑时，按站点的系列推荐接着播，离线只播放唯一可用的相邻下一卷。关闭后仍会连续播放本书各章。".into(),
                    actions: vec![Cmd::new(next, "playback.next").arg(i64::from(!v.continuous))],
                    ..Default::default()
                },
                Entry {
                    title:if v.auto_finish{"整本播完自动标记已听完"}else{"仅手动标记已听完"}.into(),
                    info:"自然播完且站点确认进度到达结尾后生效。单独播放一集、定时暂停或手动停止不会标记。".into(),
                    actions:vec![Cmd::new(if v.auto_finish{"关闭自动标记"}else{"开启自动标记"},"playback.complete").arg(i64::from(!v.auto_finish))],
                    ..Default::default()
                },
                Entry{
                    title: "在线播放方式".into(),
                    info: match v.mode {
                        PlaybackMode::Auto => "逐轨选择原音、重封装或转码，原音解码失败时尝试转码。",
                        PlaybackMode::DirectOnly => "仅当整本书都能直接播放时起播。遇到不支持的格式会停止。",
                        PlaybackMode::Hls => "由站点转换成 HLS 分段播放。准备可能需要几秒钟。",
                    }.to_string() + " 下次开始播放时生效。",
                    actions: [
                        (PlaybackMode::Auto, "自动"),
                        (PlaybackMode::DirectOnly, "仅原音直放"),
                        (PlaybackMode::Hls, "优先转码"),
                    ].into_iter().enumerate().map(|(i,(mode,text))| {
                        let label = if mode == v.mode {format!("✓ {text}")} else {text.to_owned()};
                        Cmd::new(&label, "playback.mode").arg(i as i64)
                    }).collect(),
                    ..Default::default()
                },
                Entry {
                    title: if v.prefer_local { "优先本机下载" } else { "优先在线播放" }.into(),
                    info: "重新打开专辑或自动切集时生效。本机副本须版本一致且许可有效，也可在专辑页单独选择。".into(),
                    actions: vec![Cmd::new(if v.prefer_local { "改为优先在线" } else { "改为优先本机" }, "playback.local")
                        .arg(i64::from(!v.prefer_local))],
                    ..Default::default()
                },
                Entry {
                    title: "播放开始时断网".into(),
                    info: "在线会话因网络故障无法建立时，可自动使用同版本且许可有效的本机副本。证书、权限和名额错误不会触发切换。".into(),
                    actions:vec![Cmd::new(if v.fallback{"关闭自动换源"}else{"开启自动换源"},"playback.fallback").arg(i64::from(!v.fallback))],
                    ..Default::default()
                },
                Entry {
                    title: "记住睡前位置".into(),
                    info: "只保留最近一次定时暂停的起点，不创建站点书签。".into(),
                    actions: vec![remember],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        self.bedtime_shortcut(&mut p);
        Ok(p)
    }
}
