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
use serde_json::Value;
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
fn duration(ms: i64) -> String {
    let s = ms / 1000;
    if s < 60 {
        format!("{s} 秒")
    } else if s < 3600 {
        format!("{} 分 {} 秒", s / 60, s % 60)
    } else {
        format!("{} 小时 {} 分", s / 3600, s / 60 % 60)
    }
}
fn point(layout: &Layout, at: i64) -> Result<Point> {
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
            "library" | "library.select" => self.scope_panel(op, key),
            "output" | "output.change" => self.outputs(op, key),
            "layout" => self.set_layout(key, arg),
            "tools" => self.reader_tools(),
            v if v == "transfers" || v.starts_with("transfers.") => self.transfers(v, key, arg),
            "storage" | "storage.clear" | "storage.artwork" => self.storage_panel(op, arg),
            v if v == "points" || v.starts_with("points.") => self.points_panel(v, key, value),
            v if v.starts_with("avatar.") => self.avatar_panel(v, key, value, arg),
            "feedback" | "feedback.album" | "feedback.send" | "feedback.hide" => {
                self.feedback_panel(op, key, value, arg)
            }
            v if v == "account" || v.starts_with("account.") => {
                self.account_panel(v, key, value, arg)
            }
            "subtitles" | "subtitles.clear" => self.subtitle_settings(op),
            "cue.tools" | "cue.repeat" => self.cue_actions(op, key, arg),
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
            "marks" | "marks.search" | "marks.page" | "marks.add" | "marks.edit"
            | "marks.delete" => self.marks(op, key, value, arg),
            "chapter.tools" | "chapter.play" | "chapter.loop" => self.chapter_tools(op, key, arg),
            "history" => self.history(key),
            "listen" => self.footprint(arg),
            "local.days" => self.local_days(arg),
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
            title: format!("音效  ·  {}", PRESETS[self.sound.choice].1),
            note: "立即生效，按账号记住本机选择。快节奏会缩短较长的静音，保留人声两侧的停顿。"
                .into(),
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
            ],
            ..Default::default()
        };
        for (i, &(id, label, tip)) in PRESETS.iter().enumerate() {
            p.rows.push(Entry {
                title: label.into(),
                info: tip.into(),
                flags: i32::from(self.sound.choice == i),
                actions: vec![
                    Cmd::new(
                        if self.sound.choice == i {
                            "✓ 使用中"
                        } else {
                            "使用"
                        },
                        "sound.select",
                    )
                    .key(id),
                ],
                ..Default::default()
            });
        }
        Ok(p)
    }
    fn reader_tools(&mut self) -> Result<Panel> {
        let mut p = Panel {
            title: "我的收听".into(),
            actions: vec![
                Cmd::new("播放设置", "playback"),
                Cmd::new("音效与快节奏", "sound"),
                Cmd::new("音频输出", "output"),
            ],
            ..Panel::default()
        };
        self.queue_shortcut(&mut p);
        self.bedtime_shortcut(&mut p);
        p.actions.push(Cmd::new("本机字幕", "subtitles"));
        p.rows.push(Entry {
            title: "系统播放器".into(),
            info: if self.media_public {
                "系统媒体面板会显示当前专辑、章节和封面。"
            } else {
                "系统媒体面板仅显示应用名。播放键和切章键仍可使用。"
            }
            .into(),
            actions: vec![
                Cmd::new(
                    if self.media_public {
                        "隐藏收听信息"
                    } else {
                        "显示书名和封面"
                    },
                    "media.privacy",
                )
                .arg(i64::from(!self.media_public)),
            ],
            ..Entry::default()
        });
        p.rows.push(Entry {
            title: "我的书单".into(),
            info: if self.offline {
                "查看已缓存书单中的本机下载"
            } else {
                "选择整本或单集，按书单顺序连续播放"
            }
            .into(),
            actions: vec![Cmd::new("管理书单", "lists")],
            ..Entry::default()
        });
        p.actions.push(Cmd::new("本机足迹", "local.days").arg(30));
        p.actions.push(Cmd::new("存储管理", "storage"));
        p.actions.push(Cmd::new("关于与更新", "about"));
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
        if !self.offline {
            p.actions.insert(0, Cmd::new("账号中心", "account"));
            p.actions.push(Cmd::new("发现好书", "discover"));
            let supported = self.online(async |s| Ok(s.rules().track_favorites))?;
            if supported {
                p.rows.push(Entry {
                    title: "收藏音频".into(),
                    info: "只播放加入收藏的单集，可按专辑查看。".into(),
                    actions: vec![
                        Cmd::new("全部音频", "tracks"),
                        Cmd::new("按专辑", "tracks.albums"),
                    ],
                    ..Entry::default()
                });
            }
            p.rows.push(Entry {
                title: "收听足迹".into(),
                info: "查看已同步的收听时长、书目和每日记录。".into(),
                actions: vec![
                    Cmd::new("今天", "listen").arg(1),
                    Cmd::new("近 7 天", "listen").arg(7),
                    Cmd::new("近 30 天", "listen").arg(30),
                ],
                ..Entry::default()
            });
            p.rows.push(Entry {
                title: "消息中心".into(),
                actions: vec![
                    Cmd::new("站内消息", "inbox"),
                    Cmd::new("站点公告", "inbox.announcement"),
                ],
                ..Entry::default()
            });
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
            p.note = "当前为离线模式，联网后可使用同步书签和音频收藏。".into();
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
                self.online(async |s| s.completion(item, Some((arg, done == "1"))).await)
                    .map_err(revision)?;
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
        if !self.offline {
            commands.push(
                Cmd::new("在章首加书签", "marks.add")
                    .key(key)
                    .arg(start)
                    .prompt(&format!("在 {} 处添加备注，可留空", clock(start)), ""),
            );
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
    fn marks(&mut self, op: &str, key: &str, value: &str, arg: i64) -> Result<Panel> {
        let (item, version) = self.album_context()?;
        let token = format!("{item}/{version}");
        let mut p = Panel {
            title: "本书书签".into(),
            actions: vec![Cmd::new("刷新", "marks")],
            ..Panel::default()
        };
        if op == "marks.add" {
            self.verify_album(key)?;
            let layout = &self.edition.as_ref().ok_or(STALE)?.layout;
            if !(0..layout.duration_ms).contains(&arg) {
                return Err(STALE);
            }
            let point = point(layout, arg)?;
            self.online(async |s| s.add_mark(item, point, value.trim()).await)?;
            p.note = format!("书签已保存至 {}", clock(arg));
        } else if op == "marks.edit" || op == "marks.delete" {
            let (album, mark) = key.split_once(':').ok_or(STALE)?;
            self.verify_album(album)?;
            self.online(async |s| {
                s.edit_mark(
                    item,
                    id(mark)?,
                    arg,
                    (op == "marks.edit").then_some(value.trim()),
                )
                .await
            })
            .map_err(revision)?;
            p.note = "书签已更新".into();
        }
        if let Ok(at) = self.current_at() {
            p.actions.push(
                Cmd::new("添加书签", "marks.add")
                    .key(&token)
                    .arg(at)
                    .prompt(&format!("在 {} 处添加备注，可留空", clock(at)), ""),
            );
        }
        let query = if matches!(op, "marks.search" | "marks.page") {
            value.trim()
        } else {
            ""
        };
        if query.chars().count() > 120 {
            return Err("搜索内容最多 120 个字符");
        }
        let mut cursor = String::new();
        if op == "marks.search" {
            self.verify_album(key)?;
        }
        if op == "marks.page" {
            let (album, next) = key.split_once(':').ok_or(STALE)?;
            self.verify_album(album)?;
            cursor = next.into();
        }
        let layout = &self.edition.as_ref().ok_or(STALE)?.layout;
        let chapters = album::chapters(layout);
        let timeline = album::timeline(layout)?;
        let duration = layout.duration_ms;
        p.actions.push(
            Cmd::new("搜索笔记", "marks.search")
                .key(&token)
                .prompt("章节名、序号或书签备注", query),
        );
        if !query.is_empty() {
            p.note = format!("搜索「{query}」");
        }
        let words = query.to_lowercase();
        let mut seen = std::collections::HashSet::new();
        loop {
            if !seen.insert(cursor.clone()) || seen.len() > 256 {
                return Err("书签分页已变化，请刷新");
            }
            let marks = self.online(async |s| s.bookmarks(item, &cursor).await)?;
            for m in marks.items {
                let target = format!("{token}:{}", m.bookmark_id);
                let at = m.position.book_ms;
                let mut actions = vec![];
                let sample = timeline.position(at);
                let available = (0..duration).contains(&at)
                    && m.position.media_version_id == version
                    && sample.track_id == m.position.track_id.as_u128()
                    && sample.track_ms == m.position.track_ms;
                let chapter = chapters
                    .partition_point(|c| c.1 <= at)
                    .checked_sub(1)
                    .filter(|&i| available && at < chapters[i].2);
                if !words.is_empty()
                    && !m.note.to_lowercase().contains(&words)
                    && !chapter.is_some_and(|i| album::matches(i + 1, &chapters[i].0, query))
                {
                    continue;
                }
                if available {
                    actions.push(Cmd::new("定位到这里", "exact").key(&token).arg(at));
                }
                actions.push(
                    Cmd::new("编辑备注", "marks.edit")
                        .key(&target)
                        .arg(m.revision)
                        .prompt("最多 2048 个字符", &m.note),
                );
                actions.push(
                    Cmd::new("删除", "marks.delete")
                        .key(target)
                        .arg(m.revision)
                        .confirm("从当前账号永久删除这条书签？"),
                );
                p.rows.push(Entry {
                    title: chapter.map_or_else(
                        || clock(at),
                        |i| format!("{}  ·  {}", clock(at), chapters[i].0),
                    ),
                    info: when(&m.updated_at)
                        + if available {
                            ""
                        } else {
                            " · 媒体版本已变更"
                        },
                    detail: m.note,
                    actions,
                    ..Entry::default()
                })
            }
            let Some(next) = marks.next_cursor else { break };
            if !p.rows.is_empty() || words.is_empty() {
                let mut more = Cmd::new("下一页", "marks.page").key(format!("{token}:{next}"));
                more.value = query.into();
                p.actions.push(more);
                break;
            }
            cursor = next;
        }
        if p.rows.is_empty() {
            if p.note.is_empty() {
                p.note = "本书暂无书签".into();
            } else if !words.is_empty() {
                p.note.push_str("  ·  没有匹配的书签");
            }
        }
        Ok(p)
    }

    fn history(&mut self, cursor: &str) -> Result<Panel> {
        let (item, version) = self.album_context()?;
        let list = self.online(async |s| s.history(item, cursor).await)?;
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
        }
        Ok(p)
    }

    fn local_days(&self, arg: i64) -> Result<Panel> {
        let days = if matches!(arg, 1 | 7 | 30) { arg } else { 30 };
        let t = self.sync.as_ref().ok_or(SIGN_IN)?.local_listening(days)?;
        let mut p = Panel {
            title: "本机收听足迹".into(),
            note: "仅统计本机实际播放的时长，按北京时间分日，保留最近 30 天。".into(),
            actions: vec![
                Cmd::new("今天", "local.days").arg(1),
                Cmd::new("近 7 天", "local.days").arg(7),
                Cmd::new("近 30 天", "local.days").arg(30),
            ],
            ..Default::default()
        };
        if !self.offline {
            p.actions.push(Cmd::new("查看同步足迹", "listen").arg(days));
        }
        p.rows.push(Entry {
            title: format!("累计收听 {}", duration(t.total)),
            info: format!("{} 天收听了 {} 本", t.days.len(), t.count),
            ..Default::default()
        });
        let max = t
            .days
            .iter()
            .map(|(_, ms, _)| *ms)
            .max()
            .unwrap_or(1)
            .max(1);
        for (date, ms, n) in t.days {
            p.rows.push(Entry {
                title: format!("{date}     {}", duration(ms)),
                info: format!("{}   {} 本", "▰".repeat((ms * 18 / max).max(1) as usize), n),
                ..Default::default()
            })
        }
        Ok(p)
    }
    fn footprint(&mut self, arg: i64) -> Result<Panel> {
        let days = if matches!(arg, 1 | 7 | 30) {
            arg as u32
        } else {
            7
        };
        let r = self.online(async |s| s.listening(days, "Asia/Shanghai").await)?;
        let n = |v: &Value, field: &str| v[field].as_i64().unwrap_or_default();
        let mut p = Panel {
            title: "收听足迹".into(),
            note: format!("{} 起的 {} 天  ·  北京时间", r.start_date, days),
            actions: vec![
                Cmd::new("今天", "listen").arg(1),
                Cmd::new("近 7 天", "listen").arg(7),
                Cmd::new("近 30 天", "listen").arg(30),
            ],
            ..Panel::default()
        };
        p.rows.push(Entry {
            title: format!("累计收听 {}", duration(n(&r.totals, "listened_ms"))),
            info: format!("共 {} 本", n(&r.totals, "books")),
            ..Entry::default()
        });
        p.actions
            .push(Cmd::new("查看本机足迹", "local.days").arg(days.into()));
        for (i, book) in r.top.iter().take(8).enumerate() {
            p.rows.push(Entry {
                title: format!("{}   {}", i + 1, book["title"].as_str().unwrap_or("未命名")),
                info: duration(n(book, "listened_ms")),
                ..Entry::default()
            });
        }
        for day in r.series.iter().rev() {
            p.rows.push(Entry {
                title: day["label"].as_str().unwrap_or("").into(),
                info: format!(
                    "{}  ·  {} 本",
                    duration(n(day, "listened_ms")),
                    n(day, "books")
                ),
                ..Entry::default()
            });
        }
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
