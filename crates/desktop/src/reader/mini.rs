//! Small window preferences belong to the current site and profile. The
//! device's material, cloud appearance and playback state are independent.
use super::{
    panels::{Command, Entry, Panel},
    *,
};

const KEY: &str = "interface.mini";
const LINE: u32 = 1;
const PIN: u32 = 2;
const LIGHT: u32 = 4;
pub(super) const DEFAULT: u32 = PIN | LIGHT;
const INVALID: &str = "迷你播放器选项已变化，请重新打开设置";

fn decode(text: &str) -> u32 {
    text.parse::<u32>()
        .ok()
        .filter(|value| value & !(LINE | PIN | LIGHT) == 0)
        .unwrap_or(DEFAULT)
}

impl Reader {
    pub(super) fn load_mini(&mut self) {
        self.mini = decode(&self.preference(KEY).unwrap_or_default());
    }

    pub fn mini_options(&self) -> u32 {
        if self.active() { self.mini } else { DEFAULT }
    }

    pub(super) fn remember_mini(&mut self, kind: i32, value: u32) -> Result<()> {
        let bit = match kind {
            3 => LINE,
            4 => PIN,
            5 => LIGHT,
            _ => return Err(INVALID),
        };
        let flags = match value {
            0 => self.mini & !bit,
            1 => self.mini | bit,
            _ => return Err(INVALID),
        };
        if flags != self.mini {
            self.prefer(KEY, &flags.to_string())?;
            self.mini = flags;
        }
        Ok(())
    }

    pub(super) fn mini_layout(&self) -> &'static str {
        match (self.mini & LINE != 0, self.mini & PIN != 0) {
            (false, false) => "展开",
            (true, false) => "单行",
            (false, true) => "展开 · 窗口置顶",
            (true, true) => "单行 · 窗口置顶",
        }
    }

    pub(super) fn mini_summary(&self) -> String {
        let layout = if self.mini & LINE != 0 {
            "单行"
        } else {
            "展开"
        };
        let pin = if self.mini & PIN != 0 {
            "窗口置顶"
        } else {
            "普通窗口"
        };
        let glow = if self.mini & LIGHT != 0 {
            "声音光效已开"
        } else {
            "声音光效已关"
        };
        format!("{layout}  ·  {pin}  ·  {glow}")
    }

    pub(super) fn mini_panel(&mut self, action: &str, arg: i64) -> Result<Panel> {
        let value = u32::try_from(arg).map_err(|_| INVALID)?;
        match action {
            "mini" => (),
            "mini.line" => self.remember_display(3, value)?,
            "mini.pin" => self.remember_display(4, value)?,
            "mini.light" => self.remember_display(5, value)?,
            "mini.night" => self.remember_display(2, value)?,
            _ => return Err(INVALID),
        }
        let folded = self.mini & LINE != 0;
        let layout = |name: &str, line: bool| {
            let mut key = Command::new(name, "mini.line").arg(i64::from(line));
            if folded == line {
                key.tone = "selected";
            }
            key
        };
        Ok(Panel {
            title: "迷你播放器".into(),
            note: "按账号保存在本机。小窗里切换布局和置顶也会记住。".into(),
            rows: vec![
                Entry {
                    flags: 74,
                    at: i64::from(self.timer_options.night),
                    title: "窗口布局".into(),
                    info: "单行模式下，点调节图标可直接设置倍速、片头片尾、音效、定时和音量。"
                        .into(),
                    actions: vec![layout("展开", false), layout("单行", true)],
                    ..Default::default()
                },
                Entry::toggle(
                    "窗口置顶",
                    "让迷你播放器保持在其他普通窗口上方。",
                    "mini.pin",
                    self.mini & PIN != 0,
                ),
                Entry::toggle(
                    "声音光效",
                    "封面微光与音量条跟随实际声音变化。静音、暂停或减弱动效时停止。",
                    "mini.light",
                    self.mini & LIGHT != 0,
                ),
                Entry::toggle(
                    "夜间播放器",
                    "迷你播放器、专辑和字幕共用深色外观，书架不变。",
                    "mini.night",
                    self.timer_options.night != 0,
                ),
            ],
            ..Default::default()
        })
    }
}

#[test]
fn missing_or_unknown_mini_settings_use_the_existing_window_defaults() {
    for text in ["", "99", "8", "-1", "true", "2.1"] {
        assert_eq!(decode(text), 6);
    }
    for value in 0..8 {
        assert_eq!(decode(&value.to_string()), value);
    }
}
