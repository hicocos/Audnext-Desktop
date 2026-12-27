//! Settings shortcuts are scoped to the transport, which can be playing
//! a different title from the one open in the album window.
use super::{
    panels::{Command, Entry, Panel},
    *,
};

const CHANGED: &str = "播放内容已变化，请重新打开“我的收听”";

impl Reader {
    fn now_token(&self) -> Option<u64> {
        let token = self.rate(true).token;
        let status = self.player.as_ref()?.status().ok()?;
        (token != 0 && matches!(status.state, 1..=3)).then_some(token)
    }

    pub(super) fn now_tools(&self) -> Option<Entry> {
        let token = self.now_token()?;
        let playing = &self.playing.as_ref()?.album;
        let rate = self.rate(true);
        let (sound, rule) = self.listening_tools();
        let timer = self.sleep();
        let mut entries = Vec::new();
        let mut add = |id, label: &str, icon, tint, hint, words| {
            // Keep the 64-bit identity in a string. Native JSON numbers
            // can lose the low bits of a transport token.
            let mut key = Command::new(label, "tools.now").key(token).arg(id);
            key.icon = icon;
            key.badge = Some(tint);
            key.hint = hint;
            key.keywords = words;
            entries.push(key);
        };
        let speed = format!("{:.2}", f64::from(rate.percent) / 100.);
        let speed = speed.trim_end_matches('0').trim_end_matches('.');
        let scope = if rate.independent != 0 {
            "本书独立"
        } else {
            "账号默认"
        };
        add(
            1,
            "倍速播放",
            "audio-lines",
            0,
            format!("{speed}×  ·  {scope}"),
            "速度 变速 调速 快放 慢放 独立倍速",
        );
        let skip = match (rule.intro_seconds, rule.outro_seconds) {
            (0, 0) => "本书未设置".into(),
            (a, b) => format!("头 {a} 秒 · 尾 {b} 秒"),
        };
        add(
            2,
            "片头片尾",
            "skip-forward",
            2,
            skip,
            "跳过片头 跳过片尾 开头 结尾 片头尾 跳过时长",
        );
        let name = crate::audio::sound::PRESETS[sound.choice].1;
        add(
            5,
            "音效",
            "equalizer",
            1,
            if sound.fast {
                format!("{name} · 快节奏")
            } else {
                name.into()
            },
            "音色 人声 预设 原声 均衡 试听 快节奏",
        );
        let hint = match timer.mode {
            1 if timer.finish_chapter != 0 => "到时播完当前章",
            1 => "倒计时中，可延长",
            2 => "按章节定时",
            3 => "定时已结束",
            _ => "按时间或章节暂停",
        };
        add(
            3,
            "定时关闭",
            "timer",
            4,
            hint.into(),
            "睡前 睡眠 定时器 倒计时 停止 淡出",
        );
        let volume = self.volume();
        let output = if volume.disconnected != 0 {
            "设备已断开".into()
        } else if volume.muted != 0 || volume.percent == 0 {
            "已静音".into()
        } else {
            format!("{}%", volume.percent)
        };
        add(
            6,
            "应用音量",
            "volume",
            5,
            output,
            "静音 调音量 声音大小 音量滑杆",
        );
        add(
            4,
            "迷你播放器",
            "picture-in-picture",
            1,
            self.mini_layout().into(),
            "悬浮窗 紧凑模式 后台播放 迷你窗口",
        );
        Some(Entry {
            title: "当前播放".into(),
            info: format!("正在收听《{}》", playing.title),
            flags: 68,
            actions: entries,
            ..Default::default()
        })
    }

    pub(super) fn open_now_tool(&self, key: &str, arg: i64) -> Result<Panel> {
        let token = self.now_token().ok_or(CHANGED)?;
        if token.to_string() != key || !(1..=6).contains(&arg) {
            return Err(CHANGED);
        }
        Ok(Panel {
            navigate: "player.tool".into(),
            next: key.to_owned(),
            value: arg,
            ..Default::default()
        })
    }
}
