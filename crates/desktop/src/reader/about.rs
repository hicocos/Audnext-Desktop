use super::{
    panels::{Command as Cmd, Entry, Panel},
    *,
};
const VERSION: &str = env!("CARGO_PKG_VERSION");
fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}
impl Reader {
    fn check_version(&self) -> Result<String> {
        if self.offline {
            return Err("离线模式下无法检查更新");
        }
        self.prefer("update.last", &now().to_string())?;
        let latest = self
            .rt
            .block_on(audnext_site::releases::newer(VERSION))?
            .unwrap_or_default();
        self.prefer("update.available", &latest)?;
        Ok(latest)
    }
    pub(super) fn update_reminder(&self) -> String {
        if self.preference("update.auto").unwrap_or_default() != "1" || self.offline {
            return String::new();
        }
        let last = self
            .preference("update.last")
            .unwrap_or_default()
            .parse::<i64>()
            .unwrap_or_default();
        if now() - last >= 6 * 3600 {
            let _ = self.check_version();
        }
        let version = self.preference("update.available").unwrap_or_default();
        let later = self.preference("update.later").unwrap_or_default();
        if later
            .split_once('/')
            .is_some_and(|(v, until)| v == version && until.parse::<i64>().unwrap_or(0) > now())
        {
            String::new()
        } else {
            version
        }
    }
    pub(super) fn about(&self, op: &str, key: &str, arg: i64) -> Result<Panel> {
        let mut note = "Windows 与 macOS 开发版 · 仅检查公开仓库的桌面正式版".to_string();
        match op {
            "about.auto" => self.prefer("update.auto", if arg == 1 { "1" } else { "0" })?,
            "about.later" => {
                self.prefer("update.later", &format!("{key}/{}", now() + 86400))?;
                note = "此版本将在 24 小时后再次提醒".into();
            }
            "about.check" => {
                let v = self.check_version()?;
                note = if v.is_empty() {
                    "目前没有更新的桌面正式版".into()
                } else {
                    format!("发现新版本 {v}")
                };
            }
            "about.open" => {
                return Ok(Panel {
                    navigate: "releases".into(),
                    ..Default::default()
                });
            }
            _ => {}
        }
        let mut p = Panel {
            title: format!("关于 Audnext Desktop  {VERSION}"),
            note,
            ..Default::default()
        };
        if !self.offline {
            let auto = self.preference("update.auto")? == "1";
            p.actions.push(Cmd::new("检查更新", "about.check"));
            p.actions.push(
                Cmd::new(
                    if auto {
                        "关闭自动检查"
                    } else {
                        "开启自动检查"
                    },
                    "about.auto",
                )
                .arg(i64::from(!auto)),
            );
            p.actions.push(Cmd::new("正式发布页", "about.open"));
            let next = self.preference("update.available")?;
            if op != "about.later" && !next.is_empty() {
                p.actions
                    .push(Cmd::new("稍后提醒", "about.later").key(next));
            }
            p.rows.push(Entry{title:"版本提醒".into(),info:"开启后，每 6 小时最多自动检查一次。稍后提醒只影响当前版本。检查不含账号或书库信息。".into(),..Default::default()});
        }
        p.rows.push(Entry {
            title: "更新日志".into(),
            detail: include_str!("../../../../CHANGELOG.md")
                .lines()
                .skip(2)
                .map(|l| l.trim_start_matches('#').trim())
                .collect::<Vec<_>>()
                .join("\n"),
            ..Default::default()
        });
        Ok(p)
    }
}
