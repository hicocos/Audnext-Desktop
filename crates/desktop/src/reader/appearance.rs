//! The desktop's cover density, time display and caption size stay on this
//! device. Theme and reading scale can be exchanged explicitly with /me.
use super::{
    panels::{Command as Cmd, Entry, Panel},
    *,
};
use audnext_site::account::{Appearance, Theme};
use serde::{Deserialize, Serialize};

const KEY: &str = "interface.appearance";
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
    fn summary(&self) -> String {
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
    pub(super) fn load_display(&mut self) {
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
    pub fn remember_display(&mut self, kind: i32, value: u32) -> Result<()> {
        self.discard_expired();
        if !self.active() {
            return Err(SIGN_IN);
        }
        let mut v = self.display;
        match kind {
            0 => v.clock = value,
            1 => v.caption = value,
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
            "appearance.theme" => v.theme = n,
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
        if !matches!(op, "appearance" | "appearance.save") {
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
        let mut panel = Panel {
            title: "外观与阅读".into(),
            note: if message.is_empty() {
                format!("{}  ·  按账号保存在本机", v.summary())
            } else {
                message
            },
            rows: vec![
                Entry {
                    title: "明暗模式".into(),
                    actions: THEMES
                        .iter()
                        .enumerate()
                        .map(|(i, t)| choice(t, "appearance.theme", i as u32, v.theme))
                        .collect(),
                    ..Default::default()
                },
                Entry {
                    title: format!("阅读字号  ·  {}%", v.percent),
                    detail: "晨光穿过树林，远处传来一声汽笛。".into(),
                    info: "调整书架、专辑目录、简介和面板正文。字幕字号在跟读页单独设置。".into(),
                    actions: size,
                    ..Default::default()
                },
                Entry {
                    title: "封面网格".into(),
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
                info: "仅同步明暗模式和字号，封面大小、时间显示和字幕字号只在本机记忆。".into(),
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
        panel.actions.push(
            Cmd::new("还原本机外观", "appearance.reset")
                .confirm("恢复跟随系统、100% 字号和标准封面？账号上的设置会保留。"),
        );
        Ok(panel)
    }
}
