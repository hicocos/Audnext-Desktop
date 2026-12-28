use super::{
    library::{STALE, clock, id, point},
    panels::{Command as Cmd, Entry, Panel, Paper, Reading, location},
    *,
};
use crate::notes::{CHANGED, Note, Store};
use audnext_site::media::Layout;
const PAGE: usize = 40;
#[derive(Clone)]
pub(super) struct Scope {
    album: String,
    query: String,
    page: usize,
    tab: usize,
}

fn note_text(layout: &Layout, at: i64, value: &str) -> String {
    let raw = value.trim();
    if !raw.is_empty() {
        return raw.into();
    }
    let title = album::chapters(layout)
        .into_iter()
        .find(|(_, start, end)| (*start..*end).contains(&at))
        .map(|(v, _, _)| v.chars().take(1900).collect::<String>())
        .unwrap_or_else(|| "书签".into());
    format!("{title} · {}", clock(at))
}

pub(super) fn stamp(n: &Note) -> String {
    time::OffsetDateTime::from_unix_timestamp(n.stamp / 1000)
        .ok()
        .and_then(|v| v.checked_to_offset(time::UtcOffset::from_hms(8, 0, 0).ok()?))
        .map(|v| format!("{} {:02}:{:02} 北京时间", v.date(), v.hour(), v.minute()))
        .unwrap_or_default()
}

fn keys(s: &str) -> Result<(Uuid, Uuid)> {
    let (a, b) = s.split_once('/').ok_or(CHANGED)?;
    Ok((id(a)?, id(b)?))
}
impl Reader {
    pub fn bookmark_times(&mut self) -> &[i64] {
        if !self.active() || self.playing.is_none() {
            self.pins = None;
            return &[];
        }
        let revision = crate::notes::revision();
        if self.pins.as_ref().is_none_or(|p| p.0 != revision) {
            self.pins = Some((revision, self.playing_pins().unwrap_or_default()));
        }
        self.pins.as_ref().map_or(&[], |(_, pins)| pins)
    }

    fn playing_pins(&self) -> Result<Vec<i64>> {
        let book = &self.playing.as_ref().ok_or(STALE)?.album;
        let layout = book.timeline.as_ref().ok_or(STALE)?;
        let store = Store(self.sync.as_ref().ok_or(SIGN_IN)?.database());
        let points = store.positions(book.item_id, layout.media_version_id)?;
        if points.is_empty() {
            return Ok(vec![]);
        }
        let timeline = album::timeline(layout)?;
        let mut times = vec![];
        for point in points {
            if !(0..layout.duration_ms).contains(&point.book_ms) {
                continue;
            }
            let sample = timeline.position(point.book_ms);
            if sample.track_id == point.track_id.as_u128() && sample.track_ms == point.track_ms {
                times.push(point.book_ms);
            }
        }
        times.sort_unstable();
        times.dedup();
        Ok(times)
    }

    // The playing album may differ from the selected detail. Bind to the key
    // and timestamp captured by the native transport when the user clicked.
    pub(super) fn instant_bookmark(&mut self, key: &str, at: i64) -> Result<Panel> {
        let status = self.status()?;
        if !matches!(status.state, 1..=3) || status.audible == 0 {
            return Err("请先开始收听");
        }
        let playing = &self.playing.as_ref().ok_or(STALE)?.album;
        let item = playing.item_id;
        let layout = playing.timeline.as_ref().ok_or(STALE)?;
        let (start, end) = self
            .player
            .as_ref()
            .and_then(Player::selected)
            .unwrap_or((0, layout.duration_ms));
        if key != format!("{item}/{}", layout.media_version_id)
            || !(start..=end).contains(&at)
            || at.abs_diff(status.position) > 5000
        {
            return Err("当前音频或位置已切换，请重新添加书签");
        }
        let at = at.min(end - 1);
        let chapter = album::chapters(layout)
            .into_iter()
            .find(|(_, a, b)| (*a..*b).contains(&at))
            .map(|v| v.0)
            .unwrap_or_else(|| "书签".into());
        let text = format!(
            "{} · {}",
            chapter.chars().take(1900).collect::<String>(),
            clock(at)
        );
        let note = Note::new(item, point(layout, at)?, text)?;
        let service = self.sync.as_ref().ok_or(SIGN_IN)?;
        let added = Store(service.database()).add_instant(&note, &playing.title, &chapter)?;
        if added && !self.offline {
            let _ = service.action(0, 0);
        }
        Ok(Panel {
            navigate: "marked".into(),
            note: format!(
                "{}  ·  {}",
                if added {
                    "已添加书签"
                } else {
                    "此处已有书签"
                },
                clock(at)
            ),
            ..Default::default()
        })
    }
    pub(super) fn compare_note(
        &mut self,
        store: &Store,
        item: Uuid,
        mark: Uuid,
        token: Uuid,
        notebook: Option<Uuid>,
    ) -> Result<Panel> {
        let review = self.online(async |s| store.compare(s, item, mark, token).await)?;
        let local = &review.note;
        let remote = review.remote.as_ref();
        let action = |name: &str, choice: &str, confirmation: &str| {
            let mut cmd = if let Some(ticket) = notebook {
                let mut c = Cmd::new(name, &format!("notebook.{choice}")).key(ticket);
                c.value = review.key.to_string();
                c
            } else {
                Cmd::new(name, choice).key(review.key)
            };
            cmd.confirm = confirmation.into();
            cmd.style("side", "")
        };
        let mut p = Panel {
            title: "核对书签".into(),
            note: "先对照时间与备注。确认时会再次检查站点上的内容和音频版本。".into(),
            reading: Some(Reading {
                kind: "compare",
                headline: "这条书签有改动".into(),
                caption: review.title.clone(),
                ..Default::default()
            }),
            actions: vec![
                if let Some(ticket) = notebook {
                    Cmd::new("返回", "notebook.refresh").key(ticket)
                } else {
                    Cmd::new("返回", "marks.refresh")
                }
                .style("side", "arrow-left"),
            ],
            rows: vec![
                Entry {
                    title: format!("本机  ·  {}", clock(local.point.book_ms)),
                    key: item.to_string(),
                    info: stamp(local),
                    detail: local.text.clone().unwrap_or_else(|| "已在本机删除".into()),
                    paper: Some(Paper::default()),
                    ..Default::default()
                },
                Entry {
                    title: remote.map_or_else(
                        || "站点".into(),
                        |v| format!("站点  ·  {}", clock(v.position.book_ms)),
                    ),
                    key: item.to_string(),
                    info: remote
                        .map_or_else(|| "未找到原记录".into(), |v| inbox::when(&v.updated_at)),
                    detail: remote.map_or_else(|| "站点暂无这条书签".into(), |v| v.note.clone()),
                    actions: vec![action(
                        "保留站点",
                        "marks.server",
                        "放弃这条书签的本机改动，使用站点上的内容？",
                    )],
                    paper: Some(Paper::default()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        if review.allows("marks.local") {
            p.rows[0].actions.push(action(
                "保留本机",
                "marks.local",
                if local.text.is_none() {
                    "确认从站点删除这条书签？"
                } else {
                    "用本机内容更新站点书签？"
                },
            ));
        }
        if review.allows("marks.both") {
            p.actions.push(
                action(
                    "两份都保留",
                    "marks.both",
                    "保留站点上的书签，并将本机笔记另存为一条新书签？",
                )
                .style("main", "bookmark"),
            );
        }
        self.review = Some(review);
        Ok(p)
    }

    pub(super) fn marks(&mut self, op: &str, key: &str, value: &str, arg: i64) -> Result<Panel> {
        let (item, version) = self.album_context()?;
        let token = format!("{item}/{version}");
        let store = Store(self.sync.as_ref().ok_or(SIGN_IN)?.database());
        let mut notice = String::new();
        let mut page = 0usize;
        let mut query = "";
        let mut tab = 0;
        let prior = self
            .mark_scope
            .as_ref()
            .filter(|v| v.album == token)
            .cloned();
        if matches!(
            op,
            "marks.edit"
                | "marks.delete"
                | "marks.refresh"
                | "marks.server"
                | "marks.local"
                | "marks.both"
        ) && let Some(scope) = prior.as_ref()
        {
            query = &scope.query;
            tab = scope.tab;
            page = scope.page;
        }
        match op {
            "marks" | "marks.refresh" => self.review = None,
            "marks.add" => {
                self.verify_album(key)?;
                let layout = &self.edition.as_ref().ok_or(STALE)?.layout;
                if !(0..layout.duration_ms).contains(&arg) {
                    return Err(STALE);
                }
                let mark = Note::new(item, point(layout, arg)?, note_text(layout, arg, value))?;
                store.add(&mark)?;
                notice = format!("已在 {} 添加书签", clock(arg));
            }
            "marks.edit" | "marks.delete" | "marks.review" | "marks.copy" => {
                let (album, target) = key.split_once(':').ok_or(CHANGED)?;
                self.verify_album(album)?;
                let (mark, tag) = keys(target)?;
                if op == "marks.review" {
                    return self.compare_note(&store, item, mark, tag, None);
                }
                let current = store.get(item, mark)?;
                if op == "marks.copy" {
                    current.verify(tag)?;
                    return Ok(Panel {
                        navigate: "copy".into(),
                        note: current.text.ok_or(CHANGED)?,
                        ..Default::default()
                    });
                }
                let layout = &self.edition.as_ref().ok_or(STALE)?.layout;
                let text = (op == "marks.edit").then(|| {
                    if value.trim().is_empty() && current.point.media_version_id != version {
                        format!("书签 · {}", clock(current.point.book_ms))
                    } else {
                        note_text(layout, current.point.book_ms, value)
                    }
                });
                store.change(item, mark, tag, text)?;
                notice = if op == "marks.edit" {
                    "书签已更新"
                } else {
                    "书签已移除"
                }
                .into();
            }
            "marks.server" | "marks.local" | "marks.both" => {
                let shown = self.review.take().ok_or(CHANGED)?;
                if shown.key.to_string() != key || shown.note.item != item {
                    return Err(CHANGED);
                }
                self.online(async |s| store.resolve(s, &shown, op).await)?;
                notice = "已按选择处理书签".into();
            }
            "marks.search" | "marks.page" | "marks.export" | "marks.filter" => {
                self.verify_album(if op == "marks.export" {
                    key.split_once(':').ok_or(CHANGED)?.0
                } else {
                    key
                })?;
                query = value.trim();
                if query.chars().count() > 120 || query.chars().any(char::is_control) {
                    return Err("搜索内容最多 120 个字符");
                }
                let index = usize::try_from(arg).map_err(|_| STALE)?;
                if op == "marks.page" {
                    page = index;
                } else if op == "marks.filter" {
                    page = index / 4;
                    tab = index % 4;
                } else {
                    tab = index;
                }
                if tab > 2 {
                    return Err(INVALID_PAGE);
                }
            }
            _ => return Err(INVALID_PAGE),
        }
        let mut local = self.offline;
        let filtering = matches!(
            op,
            "marks.search" | "marks.page" | "marks.export" | "marks.filter"
        );
        if !local && !filtering {
            match self.online(async |s| store.refresh(s, item).await) {
                Ok(()) => {}
                Err(e)
                    if self.active()
                        && (audnext_site::download::unavailable(e)
                            || e == audnext_site::lan::PAUSED
                            || e == "请求过于频繁，请稍后再试") =>
                {
                    local = true
                }
                Err(e) if self.active() && !notice.is_empty() => {
                    notice.push_str(&format!("，站点未确认。{e}"));
                    local = true;
                }
                Err(e) => return Err(e),
            }
        }
        if !filtering {
            self.label_bookmarks();
        }
        let notes = store.list(item)?;
        let pending = notes
            .iter()
            .filter(|m| m.error.is_none() && m.dirty())
            .count();
        let conflicts = notes.iter().filter(|m| m.error.is_some()).count();
        if !filtering && !local && pending > 0 {
            let _ = self.sync.as_ref().ok_or(SIGN_IN)?.action(0, 0);
        }
        let mut p = Panel {
            title: "本书书签与笔记".into(),
            actions: vec![
                Cmd::new("刷新", "marks.refresh"),
                Cmd::new("全部书签", "notebook").style("utility", "bookmark"),
            ],
            ..Default::default()
        };
        if let Ok(at) = self.current_at() {
            p.actions.push(
                Cmd::new("添加书签", "marks.add")
                    .style("main", "bookmark")
                    .key(&token)
                    .arg(at)
                    .prompt(
                        &format!("在 {} 处添加备注，留空会使用章节名和时间", clock(at)),
                        "",
                    ),
            );
        }
        p.actions.push(
            Cmd::new("搜索笔记", "marks.search")
                .key(&token)
                .prompt("章节名、序号或书签备注", query)
                .search(query)
                .arg(tab as i64),
        );
        let layout = &self.edition.as_ref().ok_or(STALE)?.layout;
        let chapters = album::chapters(layout);
        let timeline = album::timeline(layout)?;
        let words = query.to_lowercase();
        let mut matches = vec![];
        let mut counts = [0; 3];
        for m in &notes {
            if m.text.is_none() && m.error.is_none() {
                continue;
            }
            let at = m.point.book_ms;
            let sample = timeline.position(at);
            let available = (0..layout.duration_ms).contains(&at)
                && m.point.media_version_id == version
                && sample.track_id == m.point.track_id.as_u128()
                && sample.track_ms == m.point.track_ms;
            let chapter = chapters
                .partition_point(|c| c.1 <= at)
                .checked_sub(1)
                .filter(|&i| available && at < chapters[i].2);
            if words.is_empty()
                || m.text
                    .as_ref()
                    .is_some_and(|s| s.to_lowercase().contains(&words))
                || chapter.is_some_and(|i| album::matches(i + 1, &chapters[i].0, query))
            {
                let ok = [true, m.dirty() || m.error.is_some(), m.error.is_some()];
                for (n, v) in counts.iter_mut().zip(ok) {
                    *n += usize::from(v);
                }
                if ok[tab] {
                    matches.push((m, chapter, available));
                }
            }
        }
        matches.sort_by_key(|(n, _, _)| (n.point.book_ms, n.id));
        let mut selection = ring::digest::Context::new(&SHA256);
        let mut n = 0;
        for &(note, _, _) in &matches {
            if note.text.is_some() {
                selection.update(note.token.as_bytes());
                n += 1;
            }
        }
        let signature: String = selection
            .finish()
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let export = format!("{token}:{signature}");
        if op == "marks.export" {
            if n == 0 || key != export {
                return Err(CHANGED);
            }
            use std::fmt::Write as _;
            let title = &self.selected.as_ref().ok_or(STALE)?.album.title;
            let mut content =
                zeroize::Zeroizing::new(format!("《{title}》  ·  听书笔记\n共 {n} 条\n"));
            matches.sort_by_key(|v| v.0.point.book_ms);
            for &(entry, chapter, available) in &matches {
                let Some(text) = &entry.text else {
                    continue;
                };
                let chapter = chapter.map_or("", |i| chapters[i].0.as_str());
                let version = if available { "" } else { "  ·  旧版音频" };
                let _ = writeln!(
                    &mut *content,
                    "\n[{}] {chapter}{version}\n{}\n{text}",
                    clock(entry.point.book_ms),
                    stamp(entry)
                );
                if content.len() > 16 * 1024 * 1024 {
                    return Err("笔记过多，请用搜索缩小范围后再导出");
                }
            }
            let bytes = zeroize::Zeroizing::new(std::mem::take(&mut *content).into_bytes());
            return Ok(self.choose_export(
                bytes,
                super::export::Format::Notes,
                format!("已导出 {n} 条笔记"),
            ));
        }
        if n > 0 {
            let mut cmd = Cmd::new(
                if query.is_empty() {
                    "导出本书笔记"
                } else {
                    "导出搜索结果"
                },
                "marks.export",
            )
            .key(export)
            .confirm(&format!(
                "按书中时间顺序导出 {n} 条笔记，包含本机尚未同步的编辑。请妥善保管明文 TXT 文件。"
            ));
            cmd = cmd.style("side", "download").arg(tab as i64);
            cmd.value = query.into();
            p.actions.push(cmd);
        }
        let pages = matches.len().div_ceil(PAGE).max(1);
        page = page.min(pages - 1);
        for (label, to) in [("上一页", page.checked_sub(1)), ("下一页", Some(page + 1))] {
            if let Some(n) = to.filter(|&n| n < pages) {
                let mut cmd = Cmd::new(label, "marks.filter")
                    .key(&token)
                    .arg((n * 4 + tab) as i64);
                cmd.value = query.into();
                p.actions.push(cmd);
            }
        }
        for (i, label) in ["全部", "待处理", "需核对"].iter().enumerate() {
            let mut cmd = Cmd::new(label, "marks.filter")
                .key(&token)
                .arg(i as i64)
                .filter(i == tab, counts[i]);
            cmd.value = query.into();
            p.actions.push(cmd);
        }
        if tab != 0 || !query.is_empty() {
            p.actions.push(
                Cmd::new("清除筛选", "marks.filter")
                    .key(&token)
                    .style("", "rotate-cw"),
            );
        }
        let filtered = tab != 0 || !query.is_empty();
        let caption = self.selected.as_ref().ok_or(STALE)?.album.title.clone();
        p.reading = Some(Reading {
            kind: "marks",
            headline: format!("{} 条书签", matches.len()),
            caption,
            query: query.into(),
            placeholder: "搜索章节、序号或备注",
            location: location(page, pages, matches.len()),
            empty: if filtered {
                "没有匹配的书签"
            } else {
                "这本书还没有书签"
            },
            guidance: if filtered {
                "清除筛选，或试试其他章节名。"
            } else {
                "播放时点击书签图标，或在章节菜单中添加。"
            },
        });
        p.value = (page * 4 + tab) as i64;
        self.mark_scope = Some(Scope {
            album: token.clone(),
            query: query.into(),
            page,
            tab,
        });
        let mut hints = vec![];
        if !notice.is_empty() {
            hints.push(notice);
        }
        if local {
            hints.push("本机记录".into());
        }
        if pending > 0 {
            hints.push(format!("{pending} 条待同步"));
        }
        if conflicts > 0 {
            hints.push(format!("{conflicts} 条需要核对"));
        }
        if hints.is_empty() {
            hints.push("书签按时间排列，点时间按钮回到原位置。".into());
        }
        p.note = hints.join("  ·  ");
        for &(m, chapter, available) in matches.iter().skip(page * PAGE).take(PAGE) {
            let target = format!("{token}:{}/{}", m.id, m.token);
            let at = m.point.book_ms;
            let mut actions = vec![];
            let mut info = stamp(m);
            if available && m.text.is_some() {
                actions.push(Cmd::new("定位到这里", "exact").key(&token).arg(at));
            } else if !available {
                info.push_str("  ·  媒体版本已变更");
            }
            if let Some(error) = m.error.as_ref() {
                info.push_str(&format!("  ·  {error}"));
                if !self.offline {
                    actions.push(
                        Cmd::new("核对两边", "marks.review")
                            .key(&target)
                            .style("side", ""),
                    );
                }
            } else if let Some(text) = m.text.as_deref() {
                actions.push(
                    Cmd::new("编辑备注", "marks.edit")
                        .key(&target)
                        .prompt(
                            &format!(
                                "{}  ·  {}，留空会自动填写书签",
                                chapter.map_or("本书", |i| chapters[i].0.as_str()),
                                clock(at)
                            ),
                            text,
                        )
                        .style("quick", "square-pen"),
                );
                actions.push(Cmd::new("复制备注", "marks.copy").key(&target));
                actions.push(
                    Cmd::new("删除", "marks.delete")
                        .key(target)
                        .confirm(&format!(
                            "删除本书 {} 的书签？离线时会在下次联网后同步删除。",
                            clock(at)
                        )),
                );
            }
            p.rows.push(Entry {
                title: chapter.map_or_else(|| "书签".into(), |i| chapters[i].0.clone()),
                key: item.to_string(),
                at,
                paper: Some(Paper {
                    badge: if m.error.is_some() {
                        "需核对"
                    } else if !available {
                        "旧版音频"
                    } else if m.dirty() {
                        "待同步"
                    } else {
                        "已同步"
                    }
                    .into(),
                    warning: !available || m.error.is_some(),
                    progress: if available {
                        transfers::fraction(at, layout.duration_ms)
                    } else {
                        -1
                    },
                    number: clock(at),
                    cover: if available && self.selected.as_ref().is_some_and(|s| s.local) {
                        token.clone()
                    } else {
                        String::new()
                    },
                    online: self
                        .selected
                        .as_ref()
                        .filter(|_| available)
                        .and_then(|s| s.album.cover.clone())
                        .filter(|image| image.media_version_id == version)
                        .map(|image| (item, image)),
                }),
                info,
                detail: if chapter.is_some_and(|i| {
                    m.text.as_deref() == Some(&format!("{} · {}", chapters[i].0, clock(at)))
                }) {
                    String::new()
                } else {
                    m.text.clone().unwrap_or_else(|| "本机已删除".into())
                },
                actions,
                ..Default::default()
            });
        }
        Ok(p)
    }
}
