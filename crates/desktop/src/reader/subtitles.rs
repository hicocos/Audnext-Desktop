use super::{
    library::clock,
    panels::{Command as Cmd, Entry, Panel},
    *,
};
use crate::captions::{self, Document, Scope};
const SWITCHED: &str = "正在播放的专辑或音轨已变化，请重新选择字幕";

impl Reader {
    fn caption_scope(&self, single: bool) -> Result<Scope> {
        if !self.current_selected() {
            return Err("请先播放当前专辑");
        }
        let edition = self.edition.as_ref().ok_or(SWITCHED)?;
        let player = self.player.as_ref().ok_or(SWITCHED)?;
        let status = player.status()?;
        if !(1..=3).contains(&status.state) {
            return Err(SWITCHED);
        }
        let layout = &edition.layout;
        let mut scope = Scope {
            item: edition.item,
            version: layout.media_version_id,
            track: None,
            origin: 0,
            limit: layout.duration_ms,
            number: 0,
            total: layout.tracks.len() as u32,
        };
        if single && layout.tracks.len() > 1 {
            let at = player
                .selected()
                .map_or(status.position, |(_, end)| status.position.min(end - 1));
            let index = layout
                .tracks
                .partition_point(|t| t.offset_ms <= at)
                .checked_sub(1)
                .ok_or(SWITCHED)?;
            let track = &layout.tracks[index];
            scope.origin = track.offset_ms;
            scope.limit = track.offset_ms + track.duration_ms;
            scope.number = (index + 1) as u32;
            scope.track = Some(track.track_id);
        }
        Ok(scope)
    }

    // The callback finishing an old system file picker cannot affect another
    // account, book, track or preview. Validate the token and the live clock.
    fn active_document(&self, token: &str) -> Result<&Document> {
        let doc = self
            .captions
            .as_ref()
            .filter(|d| d.token.to_string() == token)
            .ok_or(SWITCHED)?;
        if self.caption_scope(doc.scope.track.is_some())? != doc.scope {
            return Err(SWITCHED);
        }
        Ok(doc)
    }

    pub fn captions(
        &mut self,
        key: &str,
        op: i32,
        arg: i64,
        filename: &str,
        bytes: &[u8],
    ) -> Result<&Document> {
        self.discard_expired();
        let db = self.sync.as_ref().ok_or(SIGN_IN)?.database();
        if op == 0 {
            self.verify_album(key)?;
            let base = self.caption_scope(false)?;
            let single = Scope::mode(&db.lock().unwrap(), base.item, base.version, arg)?;
            let scope = self.caption_scope(single)?;
            let doc = scope.load(&db.lock().unwrap())?;
            if arg >= 0 {
                scope.remember(&db.lock().unwrap())?;
            }
            self.captions = Some(doc);
        } else {
            let scope = self.active_document(key)?.scope;
            match op {
                1 => {
                    let parsed = scope.preview(filename, bytes)?;
                    self.active_document(key)?;
                    self.captions = Some(parsed);
                }
                2 => {
                    let doc = self.captions.as_mut().ok_or(SWITCHED)?;
                    if !doc.preview {
                        return Err(SWITCHED);
                    }
                    doc.save(&db.lock().unwrap())?;
                    doc.token = Uuid::new_v4();
                }
                3 => self.captions = Some(scope.load(&db.lock().unwrap())?),
                4 | 6 => {
                    let mut next = arg;
                    if op == 6 {
                        let index = usize::try_from(arg).map_err(|_| SWITCHED)?;
                        let doc = self.active_document(key)?;
                        let cue = doc.cues.get(index).ok_or(SWITCHED)?;
                        next = self.player.as_ref().ok_or(SWITCHED)?.status()?.position - cue.start;
                    }
                    let doc = self.captions.as_mut().ok_or(SWITCHED)?;
                    let old = doc.shift;
                    doc.set_shift(next)?;
                    if !doc.preview
                        && let Err(e) = doc.save(&db.lock().unwrap())
                    {
                        doc.shift = old;
                        return Err(e);
                    }
                    doc.token = Uuid::new_v4();
                }
                5 => {
                    if self.active_document(key)?.preview {
                        return Err("请先确认或取消字幕预览");
                    }
                    scope.remove(&db.lock().unwrap())?;
                    self.captions = Some(Document::new(scope));
                }
                _ => return Err("未知字幕操作"),
            }
        }
        self.captions.as_ref().ok_or(SWITCHED)
    }
    pub(super) fn subtitle_settings(&mut self, op: &str, key: &str, arg: i64) -> Result<Panel> {
        let db = self.sync.as_ref().ok_or(SIGN_IN)?.database();
        if op == "subtitles.clear" {
            captions::clear(&mut db.lock().unwrap())?;
            self.captions = None;
        }
        if op == "subtitles.remove" {
            let mut parts = key.split('/');
            let item = library::id(parts.next().ok_or(SWITCHED)?)?;
            let version = library::id(parts.next().ok_or(SWITCHED)?)?;
            let slot = parts.next().ok_or(SWITCHED)?;
            if parts.next().is_some() {
                return Err(SWITCHED);
            }
            let track = if slot.is_empty() {
                None
            } else {
                Some(library::id(slot)?)
            };
            let n = db
                .lock()
                .unwrap()
                .execute(
                    "DELETE FROM caption_files WHERE item=? AND version=? AND slot=?",
                    rusqlite::params![item.to_string(), version.to_string(), slot],
                )
                .map_err(|_| STORAGE)?;
            if n != 1 {
                return Err("该字幕已被移除，请刷新列表");
            }
            if self.captions.as_ref().is_some_and(|v| {
                v.scope.item == item && v.scope.version == version && v.scope.track == track
            }) {
                self.captions = None;
                return Ok(Panel {
                    navigate: "captions.cleared".into(),
                    ..Default::default()
                });
            }
        }
        let (n, bytes) = captions::usage(&db.lock().unwrap())?;
        let mut p = Panel {
            title: "本机字幕".into(),
            note:
                "播放中点「字幕跟读」，选择或拖入 SRT、WebVTT 或 LRC 文件。字幕和校时只保存在本机。"
                    .into(),
            rows: vec![Entry {
                title: format!("{} 份字幕副本  ·  {:.2} MB", n, bytes as f64 / 1048576.),
                info: "支持 SRT、VTT 和 LRC。整书从 0 开始计时，单轨从当前音轨开头计时。".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        if n > 0 {
            p.actions.push(
                Cmd::new("清除字幕副本", "subtitles.clear").confirm(
                    "删除此账号在本机的全部字幕副本和校准记录？原文件、书签与音频会保留。",
                ),
            );
        }
        let page = arg.max(0).min((n - 1).max(0) / 20);
        if page > 0 {
            p.actions
                .push(Cmd::new("上一页", "subtitles").arg(page - 1));
        }
        if (page + 1) * 20 < n {
            p.actions
                .push(Cmd::new("下一页", "subtitles").arg(page + 1));
        }
        if op == "subtitles.remove" {
            p.note = "已移除本机字幕副本，原文件保留。".into();
        }
        let data = db.lock().unwrap();
        let mut stmt = data
            .prepare(
                "SELECT c.item,c.version,c.slot,substr(c.name,1,160),c.shift,length(c.cues),d.title
            FROM caption_files c LEFT JOIN downloads d ON (d.item=c.item AND d.version=c.version)
            ORDER BY c.name,c.item,c.version,c.slot LIMIT 20 OFFSET ?",
            )
            .map_err(|_| STORAGE)?;
        let rows = stmt
            .query_map([page * 20], |r| {
                let item: String = r.get(0)?;
                let version: String = r.get(1)?;
                let slot: String = r.get(2)?;
                let name: String = r.get(3)?;
                let shift: i64 = r.get(4)?;
                let size: i64 = r.get(5)?;
                let title: Option<String> = r.get(6)?;
                let label = if name.is_empty() {
                    "未命名字幕".into()
                } else {
                    name
                };
                let info = format!(
                    "{}  ·  {:.1} KiB  ·  校时 {:+.3} 秒",
                    if slot.is_empty() { "整书" } else { "单轨" },
                    size as f64 / 1024.,
                    shift as f64 / 1000.
                );
                let remove = Cmd::new("移除此副本", "subtitles.remove")
                    .key(format!("{item}/{version}/{slot}"))
                    .arg(page)
                    .confirm(&format!(
                        "移除「{label}」的本机副本和校时记录？原文件、其他字幕和音频会保留。"
                    ));
                Ok(Entry {
                    title: label,
                    info,
                    detail: title.unwrap_or_default(),
                    actions: vec![remove],
                    ..Default::default()
                })
            })
            .map_err(|_| STORAGE)?;
        for row in rows {
            p.rows.push(row.map_err(|_| STORAGE)?);
        }
        if op == "subtitles.clear" {
            p.navigate = "captions.cleared".into();
        }
        Ok(p)
    }
    pub(super) fn cue_actions(&mut self, op: &str, key: &str, arg: i64) -> Result<Panel> {
        let doc = self.active_document(key)?;
        if doc.preview {
            return Err("请先保存这份字幕");
        }
        if op == "cue.export" {
            let (bytes, count) = doc.calibrated_srt()?;
            return Ok(self.choose_export(
                bytes,
                super::export::Format::Subtitles,
                format!("已导出 {count} 句校时字幕"),
            ));
        }
        let i = usize::try_from(arg).map_err(|_| SWITCHED)?;
        let (at, end) = doc.visible(i).ok_or("该句超出当前音频范围")?;
        if op == "cue.repeat" {
            self.set_repeat(at, end, 3)?;
            return Ok(Panel {
                title: "已开始复听".into(),
                navigate: "close".into(),
                ..Default::default()
            });
        }
        let mut p = Panel {
            title: format!("第 {} 句  ·  {} – {}", i + 1, clock(at), clock(end)),
            note: "添加书签只提交时间和你输入的备注。".into(),
            ..Default::default()
        };
        let mut choices = vec![];
        if end - at >= 2000 {
            choices.push(Cmd::new("复听这句 3 遍", "cue.repeat").key(key).arg(arg));
        }
        choices.push(
            Cmd::new("在句首加书签", "marks.add")
                .key(format!("{}/{}", doc.scope.item, doc.scope.version))
                .arg(at)
                .prompt("输入笔记，可留空。不会自动填写字幕内容。", ""),
        );
        choices.push(
            Cmd::new("另存校时字幕", "cue.export")
                .key(key)
                .confirm("将当前字幕按校时结果导出为 UTF-8 SRT，超出音频范围的部分会被去掉。"),
        );
        p.rows.push(Entry {
            title: doc.cues[i].text.clone(),
            actions: choices,
            ..Default::default()
        });
        Ok(p)
    }
}
