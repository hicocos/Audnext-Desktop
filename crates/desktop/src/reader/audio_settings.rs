use super::{
    panels::{Command as Cmd, Entry, Panel},
    *,
};
use crate::audio::{
    output::{self, Volume},
    repeat::Repeat,
};

impl Reader {
    // The transport follows the playing book, even while another album is
    // open. Read the applied rule without polling status or querying SQLite.
    pub fn listening_tools(&self) -> (crate::audio::sound::Sound, audnext_site::skip::Rule) {
        (
            self.sound,
            self.player
                .as_ref()
                .map(Player::playing_rule)
                .unwrap_or_default(),
        )
    }

    pub fn volume(&self) -> Volume {
        Volume {
            disconnected: i32::from(self.player.as_ref().is_some_and(Player::disconnected)),
            ..self.mixer
        }
    }
    pub fn set_volume(&mut self, percent: u32, muted: bool) -> Result<()> {
        if percent > 100 {
            return Err("音量须为 0 至 100");
        }
        self.prefer("volume", &format!("{percent}:{}", i32::from(muted)))?;
        self.mixer = Volume {
            percent,
            muted: muted.into(),
            disconnected: 0,
        };
        if let Some(p) = &self.player {
            p.volume(self.mixer);
        }
        Ok(())
    }
    pub fn repeat(&self) -> Repeat {
        self.player
            .as_ref()
            .map(Player::repeat_info)
            .unwrap_or_default()
    }
    pub fn set_repeat(&mut self, start: i64, end: i64, count: u32) -> Result<()> {
        self.player
            .as_ref()
            .ok_or("请先播放专辑")?
            .set_repeat(start, end, count)?;
        if start >= 0 {
            self.sequence.cancel_stop();
        }
        Ok(())
    }
    pub(super) fn outputs(&mut self, op: &str, key: &str) -> Result<Panel> {
        let devices = output::endpoints()?;
        let mut p = Panel {
            title: "音频输出".into(),
            note: "切换时保留位置和定时。本次登录有效，下次启动使用系统默认设备。".into(),
            actions: vec![Cmd::new("刷新设备", "output")],
            ..Default::default()
        };
        if op == "output.change" {
            if !key.is_empty() && !devices.iter().any(|v| v.id == key) {
                return Err("设备已断开，请刷新后重新选择");
            }
            if let Some(player) = &self.player
                && player.status().is_ok_and(|s| matches!(s.state, 1..=3))
            {
                player.change_device(key)?;
            }
            self.output = key.into();
            p.note = "已切换输出设备。原先暂停的书目需手动继续。".into();
        }
        let lost = self.volume().disconnected == 1;
        if lost {
            p.note = "输出设备已断开，播放已暂停。选择可用设备后再点继续。".into();
        }
        for device in std::iter::once(output::Endpoint {
            id: String::new(),
            name: "系统默认输出".into(),
        })
        .chain(devices)
        {
            let active = !lost && device.id == self.output;
            p.rows.push(Entry {
                title: device.name,
                flags: i32::from(active),
                actions: vec![
                    Cmd::new(
                        if active {
                            "✓ 当前输出 · 重新连接"
                        } else {
                            "使用这个设备"
                        },
                        "output.change",
                    )
                    .key(device.id),
                ],
                ..Default::default()
            });
        }
        Ok(p)
    }
}
