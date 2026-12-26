//! Private, account-local subtitles. A scope is an exact book edition and,
//! optionally, one audio track. Neither raw input nor paths are persisted.
mod parser;
use audnext_site::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MAX_BYTES: usize = 4 * 1024 * 1024;
const CORRUPT: &str = "字幕副本损坏，请在「我的收听 → 本机字幕」中移除此副本后重新导入";
const STORAGE: &str = "无法读写本机字幕副本";
const SHIFT: &str = "校时后全部字幕都超出了音频范围";

#[derive(Serialize, Deserialize, Debug)]
pub struct Cue {
    pub start: i64,
    pub end: i64,
    pub text: String,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Scope {
    pub item: Uuid,
    pub version: Uuid,
    pub track: Option<Uuid>,
    pub origin: i64,
    pub limit: i64,
    pub number: u32,
    pub total: u32,
}
impl Scope {
    fn slot(self) -> String {
        self.track.map_or_else(String::new, |v| v.to_string())
    }
    pub fn mode(db: &Connection, item: Uuid, version: Uuid, choice: i64) -> Result<bool> {
        match choice {
            -1 => Ok(db
                .query_row(
                    "SELECT single FROM caption_modes WHERE item=? AND version=?",
                    params![item.to_string(), version.to_string()],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|_| STORAGE)?
                .unwrap_or(false)),
            0 | 1 => Ok(choice == 1),
            _ => Err("请选择整书或当前音轨"),
        }
    }
    pub fn remember(self, db: &Connection) -> Result<()> {
        db.execute(
            "INSERT OR REPLACE INTO caption_modes(item,version,single) VALUES(?,?,?)",
            params![
                self.item.to_string(),
                self.version.to_string(),
                self.track.is_some()
            ],
        )
        .map_err(|_| STORAGE)?;
        Ok(())
    }
    pub fn remove(self, db: &Connection) -> Result<()> {
        db.execute(
            "DELETE FROM caption_files WHERE item=? AND version=? AND slot=?",
            params![self.item.to_string(), self.version.to_string(), self.slot()],
        )
        .map_err(|_| STORAGE)?;
        Ok(())
    }
    pub fn load(self, db: &Connection) -> Result<Document> {
        let mut doc = Document::new(self);
        if let Some((name, shift, data)) = db
            .query_row(
                "SELECT name,shift,cues FROM caption_files WHERE item=? AND version=? AND slot=?",
                params![self.item.to_string(), self.version.to_string(), self.slot()],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, Vec<u8>>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(|_| STORAGE)?
        {
            if data.len() > 32 * 1024 * 1024 || name.len() > 640 {
                return Err(CORRUPT);
            }
            doc.name = name;
            doc.cues = serde_json::from_slice(&data).map_err(|_| CORRUPT)?;
            let mut last = self.origin;
            if doc.cues.is_empty()
                || doc.cues.len() > 50000
                || doc.cues.iter().any(|v| {
                    let bad = v.start < last
                        || v.end > self.limit
                        || v.start >= v.end
                        || v.text.len() > 8192;
                    last = v.end;
                    bad
                })
            {
                return Err(CORRUPT);
            }
            doc.set_shift(shift)?;
        }
        Ok(doc)
    }
    pub fn preview(self, filename: &str, bytes: &[u8]) -> Result<Document> {
        let mut doc = Document::new(self);
        doc.name = filename
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("本机字幕")
            .chars()
            .filter(|v| !v.is_control())
            .take(160)
            .collect();
        doc.cues = parser::parse(bytes, self.origin, self.limit)?;
        doc.preview = true;
        Ok(doc)
    }
}
pub struct Document {
    pub scope: Scope,
    pub token: Uuid,
    pub name: String,
    pub shift: i64,
    pub preview: bool,
    pub cues: Vec<Cue>,
}
impl Document {
    pub fn new(scope: Scope) -> Self {
        Self {
            scope,
            token: Uuid::new_v4(),
            name: String::new(),
            shift: 0,
            preview: false,
            cues: Vec::new(),
        }
    }
    pub fn visible(&self, index: usize) -> Option<(i64, i64)> {
        let row = self.cues.get(index)?;
        let lower = self.scope.origin.max(row.start + self.shift);
        let upper = self.scope.limit.min(row.end + self.shift);
        (lower < upper).then_some((lower, upper))
    }
    /// Use the active timeline, clipped to the track or book boundaries.
    /// A single-track SRT always starts at track zero, even for later tracks.
    pub fn calibrated_srt(&self) -> Result<(zeroize::Zeroizing<Vec<u8>>, usize)> {
        fn time(ms: i64) -> String {
            format!(
                "{:02}:{:02}:{:02},{:03}",
                ms / 3600000,
                ms / 60000 % 60,
                ms / 1000 % 60,
                ms % 1000
            )
        }
        use std::fmt::Write;
        let mut data = zeroize::Zeroizing::new(String::new());
        let mut count = 0;
        for (i, cue) in self.cues.iter().enumerate() {
            if let Some((start, end)) = self.visible(i) {
                count += 1;
                let a = time(start - self.scope.origin);
                let b = time(end - self.scope.origin);
                let _ = writeln!(&mut *data, "{count}\n{a} --> {b}\n{}\n", cue.text.trim());
            }
        }
        if count == 0 || data.len() > MAX_BYTES * 4 {
            return Err("没有可导出的字幕，或文件超出大小限制");
        }
        Ok((
            zeroize::Zeroizing::new(std::mem::take(&mut *data).into_bytes()),
            count,
        ))
    }
    pub fn set_shift(&mut self, shift: i64) -> Result<()> {
        if shift.unsigned_abs() > (self.scope.limit - self.scope.origin) as u64
            || !self
                .cues
                .iter()
                .any(|v| v.start + shift < self.scope.limit && v.end + shift > self.scope.origin)
        {
            return Err(SHIFT);
        }
        self.shift = shift;
        Ok(())
    }
    pub fn save(&mut self, db: &Connection) -> Result<()> {
        if self.cues.is_empty() {
            return Err(CORRUPT);
        }
        let s = self.scope;
        if self.preview {
            let bytes = serde_json::to_vec(&self.cues).map_err(|_| STORAGE)?;
            if bytes.len() > 32 * 1024 * 1024 {
                return Err("字幕过长，请按轨拆分");
            }
            db.execute(
                "INSERT OR REPLACE INTO caption_files(item,version,slot,name,shift,cues)
                VALUES(?,?,?,?,?,?)",
                params![
                    s.item.to_string(),
                    s.version.to_string(),
                    s.slot(),
                    self.name,
                    self.shift,
                    bytes
                ],
            )
            .map_err(|_| STORAGE)?;
            self.preview = false;
        } else {
            let count = db
                .execute(
                    "UPDATE caption_files SET shift=? WHERE item=? AND version=? AND slot=?",
                    params![
                        self.shift,
                        s.item.to_string(),
                        s.version.to_string(),
                        s.slot()
                    ],
                )
                .map_err(|_| STORAGE)?;
            if count != 1 {
                return Err(STORAGE);
            }
        }
        Ok(())
    }
}

pub fn usage(db: &Connection) -> Result<(i64, i64)> {
    db.query_row(
        "SELECT count(*), coalesce(sum(length(cues)),0) FROM caption_files",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .map_err(|_| STORAGE)
}
pub fn clear(db: &mut Connection) -> Result<()> {
    let tx = db.transaction().map_err(|_| STORAGE)?;
    tx.execute_batch("DELETE FROM caption_modes; DELETE FROM caption_files;")
        .map_err(|_| STORAGE)?;
    tx.commit().map_err(|_| STORAGE)
}
