//! The desktop's cover density, time display and caption size stay on this
//! device. Theme and reading scale can be exchanged explicitly with /me.
use super::{
    panels::{Command as Cmd, Entry, Panel},
    *,
};
use crate::material::{self, CLASSIC, OPAQUE, STILL};
use audnext_site::account::{Appearance, Theme};
use serde::{Deserialize, Serialize};

const KEY: &str = "interface.appearance";
const TIMER_KEY: &str = "player.timer_options";
#[repr(C)]
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct TimerOptions {
    pub minutes: u32,
    pub chapters: u32,
    pub night: u32,
}
impl Default for TimerOptions {
    fn default() -> Self {
        Self {
            minutes: 30,
            chapters: 4,
            night: 0,
        }
    }
}
impl TimerOptions {
    fn valid(&self) -> bool {
        (1..=360).contains(&self.minutes) && (1..=999).contains(&self.chapters) && self.night <= 1
    }
}
const INVALID: &str = "外观选项已改变，请重新打开设置";
const THEMES: [&str; 3] = ["跟随系统", "浅色", "深色"];
const COVERS: [(u32, &str); 3] = [(100, "紧凑"), (124, "标准"), (156, "大封面")];

#[repr(C)]
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Display {
    pub theme: u32,
    pub percent: u32,
    pub cover: u32,
    pub clock: u32,
    pub caption: u32,
}
impl Default for Display {
    fn default() -> Self {
        Self {
            theme: 0,
            percent: 100,
            cover: 124,
            clock: 0,
            caption: 1,
        }
    }
}
impl Display {
    fn valid(&self) -> bool {
        self.theme < 3
            && (80..=150).contains(&self.percent)
            && COVERS.iter().any(|&(n, _)| n == self.cover)
            && self.clock < 3
            && self.caption < 4
    }
    fn cloud(self) -> Appearance {
        Appearance {
            theme: match self.theme {
                1 => Theme::Light,
                2 => Theme::Dark,
                _ => Theme::System,
            },
            font_size: self.percent,
        }
    }
    pub(super) fn summary(&self) -> String {
        format!("{}  ·  文字 {}%", THEMES[self.theme as usize], self.percent)
    }
}
fn choice(label: &str, action: &str, arg: u32, current: u32) -> Cmd {
    let text = if current == arg {
        format!("✓ {label}")
    } else {
        label.to_owned()
    };
    Cmd::new(&text, action).arg(i64::from(arg))
}
impl Reader {
    pub fn display(&self) -> Display {
        if self.active() {
            self.display
        } else {
            Display::default()
        }
    }
    pub fn timer_options(&self) -> TimerOptions {
        if self.active() {
            self.timer_options
        } else {
            TimerOptions::default()
        }
    }
    pub(super) fn remember_timer_options(&mut self, value: TimerOptions) -> Result<()> {
        if !value.valid() {
            return Err(INVALID);
        }
        self.prefer(
            TIMER_KEY,
            &serde_json::to_string(&value).map_err(|_| STORAGE)?,
        )?;
        self.timer_options = value;
        Ok(())
    }
    pub(super) fn load_display(&mut self) {
        self.timer_options = self
            .preference(TIMER_KEY)
            .ok()
            .and_then(|s| serde_json::from_str::<TimerOptions>(&s).ok())
            .filter(TimerOptions::valid)
            .unwrap_or_default();
        self.display = self
            .preference(KEY)
            .ok()
            .and_then(|s| serde_json::from_str::<Display>(&s).ok())
            .filter(Display::valid)
            .unwrap_or_default();
    }
    fn store_display(&mut self, v: Display) -> Result<()> {
        if !v.valid() {
            return Err(INVALID);
        }
        self.prefer(KEY, &serde_json::to_string(&v).map_err(|_| STORAGE)?)?;
        self.display = v;
        Ok(())
    }
    /// A direct density choice also activates the grid in the current
    /// catalog view. Save both preference rows in one SQLite statement.
    pub(super) fn choose_grid(&mut self, key: &str, cover: u32) -> Result<()> {
        let display = Display {
            cover,
            ..self.display
        };
        if !display.valid() {
            return Err(INVALID);
        }
        let json = serde_json::to_string(&display).map_err(|_| STORAGE)?;
        self.sync
            .as_ref()
            .ok_or(SIGN_IN)?
            .database()
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO desktop_preferences(name,value) VALUES (?1,?2),(?3,'1')
             ON CONFLICT(name) DO UPDATE SET value=excluded.value",
                [KEY, &json, key],
            )
            .map_err(|_| STORAGE)?;
        self.display = display;
        Ok(())
    }
    pub fn remember_display(&mut self, kind: i32, value: u32) -> Result<()> {
        self.discard_expired();
        if !self.active() {
            return Err(SIGN_IN);
        }
        let mut v = self.display;
        match kind {
            3..=5 => return self.remember_mini(kind, value),
            0 => v.clock = value,
            1 => v.caption = value,
            2 => {
                return self.remember_timer_options(TimerOptions {
                    night: value,
                    ..self.timer_options
                });
            }
            _ => return Err(INVALID),
        }
        self.store_display(v)
    }
    pub(super) fn appearance_panel(&mut self, op: &str, key: &str, arg: i64) -> Result<Panel> {
        let mut v = self.display;
        let n = u32::try_from(arg).map_err(|_| INVALID)?;
        let mut message = String::new();
        match op {
            "appearance" => (),
            "appearance.material" if n <= 1 => {
                material::set(CLASSIC, n)?;
            }
            "appearance.transparency" if n <= 1 => {
                material::set(OPAQUE, n * OPAQUE)?;
            }
            "appearance.motion" if n <= 1 => {
                material::set(STILL, n * STILL)?;
            }
            "appearance.background" if n <= 1 => material::set_background(n == 1)?,
            "appearance.theme" => v.theme = n,
            "appearance.night" => self.remember_display(2, n)?,
            "appearance.font" => v.percent = n,
            "appearance.cover" => v.cover = n,
            "appearance.reset" => {
                v = Display {
                    clock: v.clock,
                    caption: v.caption,
                    ..Display::default()
                }
            }
            "appearance.load" if !self.offline => {
                let saved = self.online(async |s| s.appearance(None).await)?;
                v.theme = match saved.theme {
                    Theme::Light => 1,
                    Theme::Dark => 2,
                    Theme::System => 0,
                };
                v.percent = saved.font_size;
                message = "已应用账号的明暗模式和字号。".into();
            }
            "appearance.save" if !self.offline && key == v.summary() => {
                self.online(async |s| s.appearance(Some(v.cloud())).await)?;
                message = "已保存到账号。其他设备可从账号读取。".into();
            }
            _ => return Err(INVALID),
        }
        if matches!(
            op,
            "appearance.theme"
                | "appearance.font"
                | "appearance.cover"
                | "appearance.load"
                | "appearance.reset"
        ) {
            self.store_display(v)?;
        }
        let mut size = vec![];
        if v.percent > 80 {
            size.push(
                Cmd::new("减小 5%", "appearance.font").arg(i64::from((v.percent - 5).max(80))),
            );
        }
        for percent in [80, 100, 120, 150] {
            size.push(choice(
                &format!("{percent}%"),
                "appearance.font",
                percent,
                v.percent,
            ));
        }
        if v.percent < 150 {
            size.push(
                Cmd::new("增大 5%", "appearance.font").arg(i64::from((v.percent + 5).min(150))),
            );
        }
        let flags = material::flags();
        let mut material = vec![
            choice("液态玻璃", "appearance.material", 0, flags & CLASSIC),
            choice("经典", "appearance.material", 1, flags & CLASSIC),
        ];
        for (bit, name, op) in [
            (OPAQUE, "降低透明度", "appearance.transparency"),
            (STILL, "减弱动效", "appearance.motion"),
        ] {
            if flags & CLASSIC == 0 {
                let enabled = flags & bit != 0;
                let label = if enabled {
                    format!("✓ {name}")
                } else {
                    name.to_owned()
                };
                material.push(Cmd::new(&label, op).arg(i64::from(!enabled)));
            }
        }
        let mut panel = Panel {
            title: "外观与阅读".into(),
            note: if message.is_empty() {
                format!("{}  ·  界面材质仅保存在本机", v.summary())
            } else {
                message
            },
            rows: vec![
                Entry {
                    flags: 70,
                    title: "界面材质".into(),
                    info: "这台电脑的登录页和所有账号共用。系统辅助功能优先。".into(),
                    actions: material,
                    ..Default::default()
                },
                Entry {
                    title: "明暗模式".into(),
                    flags: Entry::SEGMENTS,
                    actions: THEMES
                        .iter()
                        .enumerate()
                        .map(|(i, t)| choice(t, "appearance.theme", i as u32, v.theme))
                        .collect(),
                    ..Default::default()
                },
                Entry::toggle(
                    "关闭窗口后在后台运行",
                    if cfg!(target_os = "macos") {
                        "这台电脑上的所有账号共用。点关闭按钮会隐藏窗口，收听和下载继续。从菜单栏或程序坞恢复，按 ⌘Q 完全退出。"
                    } else {
                        "这台电脑上的所有账号共用。点关闭按钮会隐藏窗口，收听和下载继续。从系统托盘恢复，按 Ctrl+Q 完全退出。"
                    },
                    "appearance.background",
                    material::background(),
                ),
                Entry::toggle(
                    "夜间播放器",
                    "专辑、字幕和迷你播放器单独使用深色。书架和站点设置保持不变。",
                    "appearance.night",
                    self.timer_options.night != 0,
                ),
                Entry {
                    title: "阅读字号".into(),
                    flags: Entry::READING_SCALE,
                    at: i64::from(v.percent),
                    detail: "晨光穿过树林，远处传来一声汽笛。".into(),
                    info: "调整书架、专辑目录、简介和面板正文。字幕字号在跟读页单独设置。".into(),
                    actions: size,
                    ..Default::default()
                },
                Entry {
                    title: "封面网格".into(),
                    flags: Entry::SEGMENTS,
                    info: "只调整网格中每本书的大小。列表和网格可在书架切换。".into(),
                    actions: COVERS
                        .iter()
                        .map(|&(n, t)| choice(t, "appearance.cover", n, v.cover))
                        .collect(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        if !self.offline {
            panel.rows.push(Entry {
                title: "与账号同步".into(),
                info: "仅同步明暗模式和字号。界面材质、动效、封面大小和字幕字号只在本机记忆。"
                    .into(),
                actions: vec![
                    Cmd::new("从账号读取", "appearance.load")
                        .confirm("用账号里保存的明暗模式和字号替换本机设置？"),
                    Cmd::new("保存到账号", "appearance.save")
                        .key(v.summary())
                        .confirm(&format!(
                            "把「{}」保存到站点账号？网页和安卓端也能读取这些设置。",
                            v.summary()
                        )),
                ],
                ..Default::default()
            });
        }
        panel.actions.push(Cmd::new("迷你播放器", "mini"));
        panel.actions.push(
            Cmd::new("还原本机外观", "appearance.reset")
                .confirm("恢复跟随系统、100% 字号和标准封面？界面材质和账号上的设置会保留。"),
        );
        Ok(panel)
    }
}
