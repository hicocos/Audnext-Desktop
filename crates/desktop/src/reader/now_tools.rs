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
        let rule = self.listening_tools().1;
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
            (0, 0) => "设置本书每章要跳过的时长".into(),
            (a, b) => format!("片头 {a} 秒  ·  片尾 {b} 秒"),
        };
        add(
            2,
            "片头片尾",
            "skip-forward",
            2,
            skip,
            "跳过片头 跳过片尾 开头 结尾 片头尾 跳过时长",
        );
        let hint = match timer.mode {
            1 if timer.finish_chapter != 0 => "倒计时中，到时播完当前章节",
            1 => "倒计时中，可延长或取消",
            2 => "已按章节定时，可调整或取消",
            3 => "定时已结束，可重新设置",
            _ => "按时间或章节暂停，可在结束前淡出",
        };
        add(
            3,
            "定时关闭",
            "timer",
            4,
            hint.into(),
            "睡前 睡眠 定时器 倒计时 停止 淡出",
        );
        add(
            4,
            "迷你播放器",
            "picture-in-picture",
            1,
            "切换到可置顶、可收为单行的小窗".into(),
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
        if token.to_string() != key || !(1..=4).contains(&arg) {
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
