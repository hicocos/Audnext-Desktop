use super::{
    inbox::when,
    panels::{Command as Cmd, Entry, Panel},
    sequence::{Order, Origin, Target},
    *,
};
use audnext_site::{
    library::Favorite,
    media::{Layout, Point, Track},
    sync,
};
pub(super) const STALE: &str = "专辑或音轨已变化，请刷新后重试";
pub(super) fn id(value: &str) -> Result<Uuid> {
    value
        .parse()
        .ok()
        .filter(|v: &Uuid| !v.is_nil())
        .ok_or(INVALID_PAGE)
}
pub(super) fn clock(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}
pub(super) fn duration(ms: i64) -> String {
    let s = ms / 1000;
    if s < 60 {
        format!("{s} 秒")
    } else if s < 3600 {
        format!("{} 分 {} 秒", s / 60, s % 60)
    } else {
        format!("{} 小时 {} 分", s / 3600, s / 60 % 60)
    }
}
pub(super) fn point(layout: &Layout, at: i64) -> Result<Point> {
    let p = album::timeline(layout)?.position(at);
    Ok(Point {
        media_version_id: layout.media_version_id,
        track_id: Uuid::from_u128(p.track_id),
        book_ms: p.book_ms,
        track_ms: p.track_ms,
    })
}
pub(super) fn track_label(t: &Track) -> String {
    t.label
        .clone()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| format!("音频 · {}", clock(t.offset_ms)))
}
pub(super) fn from_favorite(f: &Favorite) -> Option<Target> {
    (f.playable && f.item.media_version_id == Some(f.media_version_id)).then(|| Target {
        item: f.item.item_id,
        title: f.item.title.clone(),
        version: Some(f.media_version_id),
        track: Some(f.track.clone()),
    })
}
impl Reader {
    fn current_track(&self) -> Option<(Uuid, Uuid, Uuid)> {
        if !self.supports_tracks || self.offline {
            return None;
        }
        let s = self.player.as_ref()?.status().ok()?;
        if !(1..=3).contains(&s.state) || (s.state == 1 && s.audible == 0) {
            return None;
        }
        let at = self
            .player
            .as_ref()?
            .selected()
            .map_or(s.position, |(_, end)| s.position.min(end - 1));
        let album = &self.playing.as_ref()?.album;
        let layout = album.timeline.as_ref()?;
        let idx = layout
            .tracks
            .partition_point(|t| t.offset_ms <= at)
            .checked_sub(1)?;
        Some((
            album.item_id,
            layout.media_version_id,
            layout.tracks[idx].track_id,
        ))
    }
    pub fn heart(&self) -> crate::progress::hearts::Heart {
        if let Some((item, version, track)) = self.current_track()
            && let Some(sync) = self.sync.as_ref()
        {
            sync.track_status(item, version, track)
        } else {
            Default::default()
        }
    }
    pub fn like_track(&mut self, token: u64, save: bool) -> Result<()> {
        let (item, version, track) = self.current_track().ok_or(STALE)?;
        let heart = self.heart();
        if token == 0 || token != heart.token {
            return Err(STALE);
        }
        if heart.state < 0 {
            let data = self.online(async |s| s.favorite_tracks(item).await)?;
            if data.media_version_id != Some(version) {
                return Err(STALE);
            }
            self.sync
                .as_ref()
                .ok_or(SIGN_IN)?
                .set_tracks(item, version, data.track_ids);
        }
        let current = self.heart();
        if current.token != token {
            return Err(STALE);
        }
        if current.state != i32::from(save) {
            self.online(async |s| s.favorite_track(item, track, save).await)?;
            self.sync
                .as_ref()
                .ok_or(SIGN_IN)?
                .set_like(item, track, save);
        }
        Ok(())
    }
    pub(super) fn local_editions(&self) -> Result<std::collections::HashMap<Uuid, Uuid>> {
        self.downloads
            .as_ref()
            .map(|m| m.catalog.editions())
            .unwrap_or_else(|| Ok(Default::default()))
    }
    pub(super) fn album_context(&self) -> Result<(Uuid, Uuid)> {
        let e = self.edition.as_ref().ok_or(STALE)?;
        Ok((e.item, e.layout.media_version_id))
    }
    pub(super) fn current_at(&mut self) -> Result<i64> {
        if !self.current_selected() {
            return Err("请先播放当前专辑");
        }
        let status = self.status()?;
        if !(1..=3).contains(&status.state) {
            return Err("请先播放当前专辑");
        }
        // A timed stop can point exactly at the next file. Commands such as
        // liking and adding a track must still apply to the one just heard.
        Ok(self
            .player
            .as_ref()
            .and_then(Player::selected)
            .map_or(status.position, |(_, end)| status.position.min(end - 1)))
    }
    pub(super) fn verify_album(&self, key: &str) -> Result<Uuid> {
        let (item, version) = self.album_context()?;
        if key != format!("{item}/{version}") {
            return Err(STALE);
        }
        Ok(item)
    }
    pub(super) fn library_panel(
        &mut self,
        op: &str,
        key: &str,
        value: &str,
        arg: i64,
    ) -> Result<Panel> {
        self.discard_expired();
        if !self.active() {
            return Err(SIGN_IN);
        }
        match op {
            "media.privacy" => {
                self.prefer("media_public", if arg == 1 { "1" } else { "0" })?;
                self.media_public = arg == 1;
                self.reader_tools()
            }
            "sound" | "sound.select" | "sound.fast" => self.sound_tools(op, key, arg),
            op if op.starts_with("discover") => self.discover(op, key, value, arg),
            op if op.starts_with("about") => self.about(op, key, arg),
            op if op.starts_with("search.") => self.search_panel(op, key, arg),
            "home.preview" => Ok(self.home_preview()),
            op if op.starts_with("home.") => self.home_shortcuts(op, key, arg),
            "library" | "library.select" => self.scope_panel(op, key),
            "output" | "output.change" => self.outputs(op, key),
            v if v == "export" || v.starts_with("export.") => self.export_panel(v, key, value),
            "layout" => self.set_layout(key, arg),
            "tools" => self.reader_tools(),
            "mini" | "mini.pin" | "mini.line" | "mini.light" | "mini.night" => {
                self.mini_panel(op, arg)
            }
            "tools.now" => self.open_now_tool(key, arg),
            v if v.starts_with("sync.") => self.sync_center(v, key, value, arg),
            v if v == "appearance" || v.starts_with("appearance.") => {
                self.appearance_panel(v, key, arg)
            }
            v if v.starts_with("batch.") => self.download_batch(v, key, arg),
            v if v == "transfers" || v.starts_with("transfers.") => {
                self.transfers(v, key, value, arg)
            }
            "storage" | "storage.clear" | "storage.artwork" => self.storage_panel(op, arg),
            v if v == "points" || v.starts_with("points.") => self.points_panel(v, key, value),
            v if v.starts_with("avatar.") => self.avatar_panel(v, key, value, arg),
            "feedback" | "feedback.album" | "feedback.send" | "feedback.hide" => {
                self.feedback_panel(op, key, value, arg)
            }
            v if v == "account" || v.starts_with("account.") => {
                self.account_panel(v, key, value, arg)
            }
            "subtitles" | "subtitles.clear" | "subtitles.remove" => {
                self.subtitle_settings(op, key, arg)
            }
            "cue.tools" | "cue.repeat" | "cue.export" => self.cue_actions(op, key, arg),
            op if op == "playback" || op.starts_with("playback.") || op.starts_with("bedtime.") => {
                self.playback_preferences(op, key, arg)
            }
            op if op == "lists" || op.starts_with("list.") => {
                self.collection_panel(op, key, value, arg)
            }
            "album.description" => {
                let selected = self.selected.as_ref().ok_or(STALE)?;
                let (book, _) = album::detail(selected.album.clone(), true);
                let mut note = Vec::new();
                if book.duration > 0 {
                    note.push(format!("全书 {}", clock(book.duration)));
                }
                if !book.tracks.is_empty() {
                    note.push(format!("共 {} 章", book.tracks.len()));
                }
                Ok(Panel {
                    title: "专辑简介".into(),
                    note: note.join("  ·  "),
                    rows: vec![Entry {
                        title: book.title,
                        info: book.credits,
                        detail: if book.description.is_empty() {
                            "暂无简介".into()
                        } else {
                            book.description
                        },
                        ..Default::default()
                    }],
                    ..Default::default()
                })
            }
            "album.tools" | "album.save" | "album.done" | "track.save" => {
                self.album_tools(op, key, arg)
            }
            op if op == "notebook" || op.starts_with("notebook.") => {
                self.notebook_panel(op, key, value, arg)
            }
            "instant.add" => self.instant_bookmark(key, arg),
            op if op == "marks" || op.starts_with("marks.") => self.marks(op, key, value, arg),
            "chapter.tools" | "chapter.play" | "chapter.loop" => self.chapter_tools(op, key, arg),
            "history" => self.history(key),
            "recent" => self.recent_panel(key, arg),
            "records.review" | "records.remove" | "records.confirm" => self.edit_records(op, key),
            "listen" | "local.days" | "goal" | "goal.set" => self.journal(op, key, arg),
            "exact" => {
                self.verify_album(key)?;
                let end = self.edition.as_ref().ok_or(STALE)?.layout.duration_ms;
                if !(0..end).contains(&arg) {
                    return Err(STALE);
                }
                if self.current_selected() && self.status().is_ok_and(|s| matches!(s.state, 1..=3))
                {
                    self.control(3, arg)?;
                } else {
                    self.start(arg, false)?;
                }
                Ok(Panel {
                    navigate: "playing".into(),
                    ..Panel::default()
                })
            }
            "tracks" | "tracks.albums" | "tracks.album" | "tracks.remove" => {
                self.tracks(op, key, value)
            }
            "share" => {
                let item = self.verify_album(key)?;
                let origin = self.online(async |s| Ok(s.identity().0.to_string()))?;
                let mut url = format!("{origin}/app/#/reader/book/{item}");
                if arg >= 0 {
                    let version = self.album_context()?.1;
                    url.push_str(&format!("?at_ms={arg}&version={version}"));
                }
                Ok(Panel {
                    navigate: "copy".into(),
                    note: url,
                    ..Panel::default()
                })
            }
            _ => Err("该功能暂不可用"),
        }
    }
    fn sound_tools(&mut self, op: &str, key: &str, arg: i64) -> Result<Panel> {
        use crate::audio::sound::PRESETS;
        if op == "sound.select" {
            let choice = PRESETS
                .iter()
                .position(|v| v.0 == key)
                .ok_or(INVALID_PAGE)?;
            self.prefer("sound", key)?;
            self.sound.choice = choice;
        } else if op == "sound.fast" {
            self.prefer("fast", if arg == 1 { "1" } else { "0" })?;
            self.sound.fast = arg == 1;
        }
        if let Some(player) = &self.player {
            player.set_sound(self.sound);
        }
        let mut p = Panel {
            // The history key must not change when a preset is selected.
            title: "音效与快节奏".into(),
            flags: 69,
            note: "点选或用方向键试听，按账号保存在本机。".into(),
            actions: vec![
                Cmd::new(
                    if self.sound.fast {
                        "✓ 快节奏已开启"
                    } else {
                        "开启快节奏"
                    },
                    "sound.fast",
                )
                .arg(i64::from(!self.sound.fast)),
                Cmd::new("恢复原声", "sound.select").key(PRESETS[0].0),
            ],
            ..Default::default()
        };
        for (i, &(id, label, tip)) in PRESETS.iter().enumerate() {
            let selected = self.sound.choice == i;
            let mut pick = Cmd::new(label, "sound.select").key(id);
            pick.tone = if selected { "selected" } else { "" };
            pick.hint = tip.into();
            p.rows.push(Entry {
                title: label.into(),
                info: tip.into(),
                flags: i32::from(selected),
                actions: vec![pick],
                ..Default::default()
            });
        }
        Ok(p)
    }
    fn reader_tools(&mut self) -> Result<Panel> {
        // Both front ends search these groups locally. The keys are plain
        // search terms, never account identifiers or command payloads.
        let group = |flags, title: &str, keywords: &str, actions: Vec<Cmd>| Entry {
            flags,
            title: title.into(),
            key: keywords.into(),
            actions,
            ..Default::default()
        };
        let mut p = Panel {
            title: "我的收听".into(),
            flags: 61,
            ..Default::default()
        };
        self.queue_shortcut(&mut p);
        self.bedtime_shortcut(&mut p);
        let next = self.update_reminder();
        if !next.is_empty() {
            p.rows.insert(
                0,
                Entry {
                    title: format!("有新版本 {next}"),
                    actions: vec![
                        Cmd::new("正式发布页", "about.open"),
                        Cmd::new("稍后提醒", "about.later").key(next),
                    ],
                    ..Default::default()
                },
            );
        }
        if let Some(now) = self.now_tools() {
            p.rows.insert(0, now);
        }
        p.rows.push(group(
            61,
            "播放与声音",
            "睡前 快退 快进 回退 静音 音量 耳机 扬声器 蓝牙 连播 HLS 转码 原音 完听 播放方式",
            vec![
                Cmd::new("播放设置", "playback"),
                Cmd::new("音效与快节奏", "sound"),
                Cmd::new("音频输出", "output"),
                Cmd::new("本机字幕", "subtitles"),
            ],
        ));
        let mut library = vec![
            Cmd::new("全部书签", "notebook"),
            Cmd::new("管理书单", "lists"),
        ];
        if !self.offline {
            if self.supports_tracks {
                library.push(Cmd::new("收藏音频", "tracks"));
                library.push(Cmd::new("按专辑看收藏", "tracks.albums"));
            }
            library.push(Cmd::new("发现好书", "discover"));
        }
        p.rows.push(group(
            62,
            "书签与书单",
            "笔记 导出 搜索 章节 单集 音轨 音频收藏 书架",
            library,
        ));
        let mut sync = vec![
            Cmd::new("进度同步", "sync.center"),
            Cmd::new("下载管理", "transfers"),
            Cmd::new("存储管理", "storage"),
        ];
        if !self.offline {
            sync.push(Cmd::new("导出个人记录", "export"));
        }
        p.rows.push(group(
            63,
            "同步与下载",
            "进度冲突 续播位置 离线 缓存 封面 清理 空间 许可 网络 流量 批量 计费",
            sync,
        ));
        let mut history = vec![Cmd::new("本机足迹", "local.days").arg(30)];
        if !self.offline {
            history.extend([
                Cmd::new("最近收听", "recent"),
                Cmd::new("已听完", "recent").arg(1),
                Cmd::new("今天", "listen").arg(1),
                Cmd::new("近 7 天", "listen").arg(7),
                Cmd::new("近 30 天", "listen").arg(30),
            ]);
        }
        p.rows.push(group(
            64,
            "收听记录",
            "历史 在听 完听 统计 每日目标 记录 日历 同期对比 收听时长",
            history,
        ));
        if !self.offline {
            p.rows.push(group(
                65,
                "账号与消息",
                "头像 密码 邮箱 Telegram 绑定 安全 通知 签到 奖励 活动 续期 兑换码 会员 反馈 求书",
                vec![
                    Cmd::new("账号中心", "account"),
                    Cmd::new("积分与会员", "points"),
                    Cmd::new("管理设备", "account.devices"),
                    Cmd::new("站内消息", "inbox"),
                    Cmd::new("站点公告", "inbox.announcement"),
                    Cmd::new("意见反馈", "feedback"),
                ],
            ));
        }
        let mut style = vec![
            Cmd::new("外观与阅读", "appearance"),
            Cmd::new("迷你播放器设置", "mini"),
        ];
        if !self.offline {
            style.push(Cmd::new("首页快捷入口", "home.edit"))
        }
        style.push(
            Cmd::new(
                if self.media_public {
                    "隐藏收听信息"
                } else {
                    "显示书名和封面"
                },
                "media.privacy",
            )
            .arg(i64::from(!self.media_public)),
        );
        let mut display = group(
            66,
            "外观与隐私",
            "主题 材质 液态玻璃 经典 透明度 动效 深色 浅色 夜间 字体 字号 系统媒体 锁屏 显示 封面 网格 首页 快捷方式",
            style,
        );
        display.info = if self.media_public {
            "系统媒体面板会显示正在收听的专辑、章节和封面。"
        } else {
            "系统媒体面板仅显示应用名，媒体键仍可用。"
        }
        .into();
        p.rows.push(display);
        p.rows.push(group(
            67,
            "帮助与版本",
            "快捷键 使用说明 日志 发布 新版",
            vec![
                Cmd::new("使用帮助", "about.help"),
                Cmd::new("关于与更新", "about"),
            ],
        ));
        let has_player = p.rows.iter().any(|group| group.flags == 68);
        for group in &mut p.rows {
            for cmd in &mut group.actions {
                cmd.enter = matches!(
                    cmd.action.as_str(),
                    "playback"
                        | "sound"
                        | "output"
                        | "subtitles"
                        | "notebook"
                        | "lists"
                        | "tracks"
                        | "tracks.albums"
                        | "discover"
                        | "sync.center"
                        | "transfers"
                        | "storage"
                        | "local.days"
                        | "recent"
                        | "listen"
                        | "account"
                        | "points"
                        | "account.devices"
                        | "inbox"
                        | "appearance"
                        | "mini"
                        | "home.edit"
                        | "about.help"
                        | "about"
                        | "tools.now"
                ) && cmd.confirm.is_empty()
                    && cmd.prompt.is_empty();
                let (icon, hint) = match cmd.action.as_str() {
                    "playback" => ("headphones", "快进与快退、恢复播放和自动连播"),
                    "sound" => ("equalizer", "选择音效预设，调整人声与节奏"),
                    "output" => ("volume", "扬声器、耳机和其他播放设备"),
                    "subtitles" => ("book-open", "管理保存在这台电脑上的字幕"),
                    "notebook" => ("bookmark", "搜索书签、编辑备注和导出笔记"),
                    "lists" => ("playlist", "创建、整理或播放书单"),
                    "tracks" => ("audio-lines", "按收藏时间找回喜欢的单集"),
                    "tracks.albums" => ("library", "按所属专辑浏览收藏的音频"),
                    "discover" => ("compass", "看看还有哪些书值得听"),
                    "sync.center" => ("rotate-cw", "核对收听进度，处理不同设备的位置冲突"),
                    "transfers" => ("download", "暂停、继续、重试和更新离线许可"),
                    "storage" => ("hard-drive", "查看空间占用，整理封面缓存"),
                    "export" => ("notebook", "将个人记录保存为本地文件"),
                    "local.days" => ("history", "在这台电脑上的收听记录"),
                    "recent" if cmd.arg == 1 => ("book-open", "查看已经听完的专辑"),
                    "recent" => ("headphones", "从站点收听记录中找回上一本"),
                    "listen" => ("clock", "查看这个时段的收听统计"),
                    "account" => ("user-round", "个人资料、头像与安全设置"),
                    "points" => ("star", "查看当前积分和会员权益"),
                    "account.devices" => ("sliders", "查看登录设备与占用名额"),
                    "inbox" => ("bell", "查看站内消息和未读提醒"),
                    "inbox.announcement" => ("compass", "查看站点最近的公告"),
                    "feedback" => ("square-pen", "向当前站点提交反馈"),
                    "appearance" => ("sun", "液态玻璃、动效、明暗与字号"),
                    "mini" => ("picture-in-picture", "小窗布局、置顶和声音光效"),
                    "home.edit" => ("home", "选择常用入口并调整排列顺序"),
                    "media.privacy" => ("audio-lines", "切换系统媒体面板中显示的内容"),
                    "about.help" => ("book-open", "查看操作指南与快捷键"),
                    "about" => ("settings", "当前版本、更新记录和发布页"),
                    _ => continue,
                };
                cmd.icon = icon;
                cmd.badge = Some(match icon {
                    "equalizer" | "library" | "compass" | "notebook" => 1,
                    "volume" | "download" | "bell" | "playlist" => 2,
                    "book-open" | "bookmark" | "sun" | "star" => 3,
                    "heart" | "history" | "clock" => 4,
                    "home" | "square-pen" | "user-round" => 5,
                    "hard-drive" | "settings" | "sliders" => 6,
                    _ => 0,
                });
                cmd.hint = match cmd.action.as_str() {
                    "playback" => format!(
                        "快进快退 {} 秒  ·  {}  ·  {}",
                        self.prefs.jump,
                        if self.prefs.rewind == 0 {
                            "续听不回退".into()
                        } else {
                            format!("续听回退 {} 秒", self.prefs.rewind)
                        },
                        if self.prefs.continuous {
                            "自动连播"
                        } else {
                            "连播已关"
                        },
                    ),
                    "sound" => format!(
                        "{}  ·  {}",
                        crate::audio::sound::PRESETS[self.sound.choice].1,
                        if self.sound.fast {
                            "快节奏已开"
                        } else {
                            "快节奏已关"
                        }
                    ),
                    "mini" => self.mini_summary(),
                    "appearance" => format!(
                        "{}  ·  {}",
                        self.display.summary(),
                        if self.timer_options.night != 0 {
                            "夜间播放器已开"
                        } else {
                            "夜间播放器已关"
                        }
                    ),
                    _ => hint.into(),
                };
                cmd.keywords = match cmd.action.as_str() {
                    "playback" => {
                        "跳转 间隔 睡前 回听 快退 快进 回退 连播 HLS 转码 原音 完听 播放方式 断网 本机下载"
                    }
                    "sound" => "声音 人声 均衡 静音 加速 低音 预设 降噪 混响",
                    "output" => "音量 扬声器 耳机 蓝牙 静音 输出设备 音频设备",
                    "sync.center" => "同步 进度冲突 续播位置 同步中心 多设备 上传",
                    "notebook" => "书签 笔记 导出 搜索 章节 跳转",
                    "lists" => "书单 播放列表 自建书单",
                    "tracks" | "tracks.albums" => "收藏音频 音频收藏 单集 音轨",
                    "account" => "账号 头像 密码 邮箱 Telegram 绑定 安全",
                    "inbox" => "通知 收件箱 消息 提醒",
                    "feedback" => "反馈 求书 建议",
                    "points" => "签到 奖励 活动 续期 兑换码 会员",
                    "listen" => "统计 每日目标 同期对比 收听时长",
                    "local.days" => "历史 日历 本地收听",
                    "recent" if cmd.arg == 1 => "历史 完听 已听完",
                    "recent" => "历史 记录 在听",
                    "subtitles" => "字幕 跟读 SRT LRC VTT",
                    "transfers" => "下载 计费 批量 离线许可 网络 流量",
                    "storage" => "空间 离线 封面 缓存 清理",
                    "appearance" => {
                        "主题 材质 液态 玻璃 经典 透明度 动效 动画 深色 浅色 夜间 字体 字号 网格"
                    }
                    "mini" => "小窗 迷你 置顶 折叠 悬浮 后台 单行 夜间 声音光效 音量条",
                    "home.edit" => "快捷方式 排列",
                    "media.privacy" => "隐私 锁屏 收听信息",
                    "about.help" if has_player => "快捷键 帮助 使用说明 操作指南",
                    "about.help" => "快捷键 倍速 变速 速度 片头片尾 跳过片头 跳过片尾 定时",
                    "about" => "更新 正式版 日志 升级",
                    _ => "",
                };
            }
        }
        Ok(p)
    }

    fn tracks(&mut self, op: &str, key: &str, cursor: &str) -> Result<Panel> {
        let mut p = Panel {
            title: "收藏音频".into(),
            actions: vec![
                Cmd::new("全部音频", "tracks"),
                Cmd::new("按专辑", "tracks.albums"),
            ],
            ..Panel::default()
        };
        if op == "tracks.albums" {
            let groups = self.online(async |s| s.favorite_albums(key).await)?;
            for g in groups.items {
                p.rows.push(Entry {
                    title: g.item.title,
                    info: format!("收藏了 {} 条音频", g.track_count),
                    actions: vec![Cmd::new("查看单集", "tracks.album").key(g.item.item_id)],
                    ..Entry::default()
                })
            }
            if let Some(next) = groups.next_cursor {
                p.actions.push(Cmd::new("下一页", op).key(next));
            }
        } else {
            let mut filter = None;
            if op == "tracks.remove" {
                let (i, t) = key.split_once('/').ok_or(INVALID_PAGE)?;
                self.online(async |s| s.favorite_track(id(i)?, id(t)?, false).await)?;
                self.sync
                    .as_ref()
                    .ok_or(SIGN_IN)?
                    .set_like(id(i)?, id(t)?, false);
                p.note = "已取消音频收藏".into();
            } else if op == "tracks.album" {
                filter = Some(id(key)?);
            }
            let page = self.online(async |s| s.favorites(filter, cursor).await)?;
            let order = Order {
                targets: page.items.iter().filter_map(from_favorite).collect(),
                origin: Origin::Favorites(filter),
                paged: page.next_cursor.is_some() || !cursor.is_empty(),
            };
            let valid = !order.targets.is_empty();
            let ticket = self.sequence.prepare(order);
            if valid {
                p.actions
                    .push(Cmd::new("全部连播", "order.start").key(ticket));
            }
            if let Some(next) = page.next_cursor {
                let mut c = Cmd::new(
                    "下一页",
                    if filter.is_some() {
                        "tracks.album"
                    } else {
                        "tracks"
                    },
                );
                c.value = next;
                if let Some(i) = filter {
                    c.key = i.to_string()
                }
                p.actions.push(c);
            }
            let mut at = 0;
            for f in page.items {
                let mut actions = vec![];
                let available = from_favorite(&f).is_some();
                if available {
                    actions.push(Cmd::new("从这里连播", "order.start").key(ticket).arg(at));
                    at += 1;
                }
                actions.push(
                    Cmd::new("取消收藏", "tracks.remove")
                        .key(format!("{}/{}", f.item.item_id, f.track.track_id))
                        .confirm("从音频收藏中移除这一集？整本专辑的收藏不受影响。"),
                );
                p.rows.push(Entry {
                    title: track_label(&f.track),
                    info: format!(
                        "{}  ·  {}  ·  {}",
                        f.item.title,
                        duration(f.track.duration_ms),
                        if available {
                            when(&f.added_at)
                        } else {
                            "已失效".into()
                        }
                    ),
                    actions,
                    ..Entry::default()
                });
            }
        }
        if p.rows.is_empty() && p.note.is_empty() {
            p.note = "还没有收藏的单集。可在播放时收藏当前音频。".into();
        }
        Ok(p)
    }

    fn album_tools(&mut self, op: &str, key: &str, arg: i64) -> Result<Panel> {
        let (item, version) = self.album_context()?;
        let token = format!("{item}/{version}");
        let saved_at = self.current_at().ok();
        let mut p = Panel {
            title: "专辑与收听".into(),
            actions: vec![
                Cmd::new("播放设置", "playback"),
                Cmd::new("音效与快节奏", "sound"),
                Cmd::new("音频输出", "output"),
            ],
            ..Panel::default()
        };
        self.queue_shortcut(&mut p);
        if self.offline {
            p.note = "离线书签和笔记会保存在本机，登录原账号后自动补传。".into();
            p.actions.push(Cmd::new("书签与笔记", "marks"));
            return Ok(p);
        }
        p.actions
            .push(Cmd::new("本书反馈", "feedback.album").key(&token));
        let active_track = saved_at.and_then(|at| {
            self.edition
                .as_ref()?
                .layout
                .tracks
                .iter()
                .find(|t| at >= t.offset_ms && at < t.offset_ms + t.duration_ms)
                .cloned()
        });
        match op {
            "album.save" => {
                self.verify_album(key)?;
                self.online(async |s| s.set_favorite(item, arg == 1).await)?;
                self.browse.clear_pages();
                p.note = if arg == 1 {
                    "专辑已加入收藏"
                } else {
                    "已取消专辑收藏"
                }
                .into();
            }
            "album.done" => {
                let (album, done) = key.split_once(':').ok_or(STALE)?;
                self.verify_album(album)?;
                if !matches!(done, "1" | "0") {
                    return Err(STALE);
                }
                let db = self.sync.as_ref().ok_or(SIGN_IN)?.database();
                self.online(async |s| {
                    s.completion(item, Some((arg, done == "1"))).await?;
                    db.lock()
                        .unwrap()
                        .execute(
                            "DELETE FROM pending_finishes WHERE item=?",
                            [item.to_string()],
                        )
                        .map_err(|_| STORAGE)?;
                    Ok(())
                })
                .map_err(revision)?;
                if done == "0"
                    && self
                        .playing
                        .as_ref()
                        .is_some_and(|p| p.album.item_id == item)
                    && let Some(player) = &self.player
                {
                    player.set_auto_finish(false);
                }
                self.browse.clear_pages();
                p.note = "完听状态已更新".into();
            }
            "track.save" => {
                let (album, t) = key.split_once(':').ok_or(STALE)?;
                self.verify_album(album)?;
                let track = id(t)?;
                if active_track.as_ref().is_none_or(|t| t.track_id != track) {
                    return Err(STALE);
                }
                self.online(async |s| s.favorite_track(item, track, arg == 1).await)?;
                p.note = if arg == 1 {
                    "已收藏当前音频"
                } else {
                    "已取消音频收藏"
                }
                .into();
            }
            _ => {}
        }
        let (favorite, done, tracks, pick_tracks) = self.online(async |s| {
            let album = s.album(item).await?;
            if album.media_version_id != Some(version) || !album.permissions.play {
                return Err(STALE);
            }
            let done = s.completion(item, None).await.ok();
            let tracks = if active_track.is_some() && s.rules().track_favorites {
                s.favorite_tracks(item).await.ok()
            } else {
                None
            };
            Ok((album.favorite, done, tracks, s.rules().collection_tracks))
        })?;
        if let Some(t) = active_track {
            let mut row = Entry {
                title: track_label(&t),
                info: format!("正在收听  ·  {}", clock(saved_at.unwrap_or_default())),
                ..Entry::default()
            };
            if let Some(tracks) = tracks.filter(|v| v.media_version_id == Some(version)) {
                let saved = tracks.track_ids.contains(&t.track_id);
                self.sync
                    .as_ref()
                    .ok_or(SIGN_IN)?
                    .set_tracks(item, version, tracks.track_ids);
                row.actions.push(
                    Cmd::new(
                        if saved {
                            "♥ 已收藏音频"
                        } else {
                            "♡ 收藏音频"
                        },
                        "track.save",
                    )
                    .key(format!("{token}:{}", t.track_id))
                    .arg(i64::from(!saved)),
                );
            }
            if pick_tracks {
                row.actions.push(
                    Cmd::new("本集加入书单", "list.prepare").key(format!("{token}:{}", t.track_id)),
                );
            }
            let at = saved_at.unwrap_or_default();
            row.actions.push(
                Cmd::new("添加书签", "marks.add")
                    .key(&token)
                    .arg(at)
                    .prompt("记录当前位置，可填写备注", ""),
            );
            row.actions
                .push(Cmd::new("复制进度链接", "share").key(&token).arg(at));
            p.rows.push(row);
        }
        let mut actions = vec![
            Cmd::new("书签", "marks"),
            Cmd::new("收听明细", "history"),
            Cmd::new("复制书籍链接", "share").key(&token).arg(-1),
        ];
        actions.push(Cmd::new("整本加入书单", "list.prepare").key(&token));
        if pick_tracks {
            actions.push(Cmd::new("选集加入书单", "list.pick").key(&token));
        }
        if let Some(saved) = favorite {
            actions.push(
                Cmd::new(
                    if saved {
                        "取消专辑收藏"
                    } else {
                        "收藏整本专辑"
                    },
                    "album.save",
                )
                .key(&token)
                .arg(i64::from(!saved)),
            );
        }
        if let Some(done) = done {
            actions.push(
                Cmd::new(
                    if done.completed {
                        "取消已听完"
                    } else {
                        "标记已听完"
                    },
                    "album.done",
                )
                .key(format!("{token}:{}", i32::from(!done.completed)))
                .arg(done.revision),
            );
        }
        let album = &self.selected.as_ref().ok_or(STALE)?.album;
        for (name, kind, people) in [
            ("同系列", "series", &album.series),
            ("作者", "authors", &album.authors),
            ("演播", "narrators", &album.narrators),
        ] {
            for person in people.iter().filter(|p| p.id.is_some()).take(4) {
                let label = format!(
                    "{name} · {}",
                    person.name.chars().take(16).collect::<String>()
                );
                actions.push(
                    Cmd::new(&label, "discover.related")
                        .key(format!("{kind}/{}", person.id.unwrap_or_default())),
                );
            }
        }
        p.rows.push(Entry {
            title: self.selected.as_ref().ok_or(STALE)?.album.title.clone(),
            actions,
            ..Entry::default()
        });
        Ok(p)
    }

    fn chapter_tools(&mut self, op: &str, key: &str, at: i64) -> Result<Panel> {
        self.verify_album(key)?;
        let layout = &self.edition.as_ref().ok_or(STALE)?.layout;
        let (index, (title, start, end)) = album::chapters(layout)
            .into_iter()
            .enumerate()
            .find(|(_, (_, start, _))| *start == at)
            .ok_or(STALE)?;
        if op == "chapter.loop" || op == "chapter.play" {
            if op == "chapter.loop" {
                if !self.current_selected() {
                    return Err(STALE);
                }
                self.set_repeat(start, end, 0)?;
            } else {
                self.chapter(start, false)?;
            }
            return Ok(Panel {
                navigate: "playing".into(),
                ..Default::default()
            });
        }
        let mut commands = vec![Cmd::new("从本章开始", "chapter.play").key(key).arg(start)];
        let repeat = self.repeat();
        if self.current_selected()
            && repeat.lower <= start
            && repeat.upper >= end
            && end - start >= 2000
        {
            commands.push(Cmd::new("循环本章", "chapter.loop").key(key).arg(start));
        }
        commands.push(
            Cmd::new("在章首加书签", "marks.add")
                .key(key)
                .arg(start)
                .prompt(&format!("在 {} 处添加备注，可留空", clock(start)), ""),
        );
        if !self.offline {
            commands.push(Cmd::new("复制章节链接", "share").key(key).arg(start));
        }
        Ok(Panel {
            title: format!("第 {} 章", index + 1),
            note: if self.sleep().mode == 2 {
                "循环本章会结束按章定时。".into()
            } else {
                String::new()
            },
            rows: vec![Entry {
                title,
                info: format!(
                    "{} – {}  ·  {}",
                    clock(start),
                    clock(end),
                    duration(end - start)
                ),
                actions: commands,
                ..Default::default()
            }],
            ..Default::default()
        })
    }
    fn history(&mut self, cursor: &str) -> Result<Panel> {
        let (item, version) = self.album_context()?;
        let list = self.online(async |s| s.history(item, cursor).await)?;
        let name = self.selected.as_ref().ok_or(STALE)?.album.title.clone();
        let mut records = records::Records::new(
            audnext_site::records::Scope::History(item),
            Some(version),
            name,
        );
        let mut p = Panel {
            title: "本书收听明细".into(),
            note: "同步到站点的实际听时，不含跳过的部分。".into(),
            actions: vec![Cmd::new("最新记录", "history")],
            ..Panel::default()
        };
        if let Some(next) = list.next_cursor {
            p.actions.push(Cmd::new("更早记录", "history").key(next));
        }
        for r in list.items {
            let pos = r.interval_start;
            let mut actions = vec![];
            if pos.media_version_id == version && pos.book_ms >= 0 {
                actions.push(
                    Cmd::new("回听", "exact")
                        .key(format!("{item}/{version}"))
                        .arg(pos.book_ms),
                );
            }
            if let Some(event) = r.event_id.filter(|id| !id.is_nil()) {
                actions.push(records.remove(
                    event,
                    0,
                    "移除此条",
                    &format!(
                        "移除 {} 的 {} 至 {} 这条收听明细？续播位置和统计会保留。",
                        when(&r.committed_at),
                        clock(pos.book_ms),
                        clock(r.position.book_ms)
                    ),
                ));
            }
            p.rows.push(Entry {
                title: format!("{} → {}", clock(pos.book_ms), clock(r.position.book_ms)),
                info: format!(
                    "{}  ·  收听 {}",
                    when(&r.committed_at),
                    duration(r.listened_ms)
                ),
                actions,
                ..Entry::default()
            })
        }
        if p.rows.is_empty() {
            p.note = "还没有已同步的收听记录".into()
        } else {
            p.actions.push(records.review());
        }
        self.records = Some(records);
        Ok(p)
    }
}
pub(super) fn revision(e: &'static str) -> &'static str {
    if e == sync::CHANGED {
        "其他设备已修改此内容，请刷新后再编辑"
    } else {
        e
    }
}
