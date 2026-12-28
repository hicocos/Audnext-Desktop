//! Desired text, last site revision and an immutable submission are separate.
//! Per-device SQLite and the serialized authenticated session prevent an edit
//! during reconnect from changing the body associated with an in-flight key.
pub(crate) mod index;
use audnext_site::{
    Result, Session,
    library::{Mark, validate_note},
    media::Point,
    sync,
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use uuid::Uuid;

const DISK: &str = "本机书签记录读写失败";
pub const CHANGED: &str = "书签已变化，请刷新后再操作";
const LIMIT: &str = "书签数量过多，请在站点整理后再刷新";

// The background sync worker can update bookmarks between two UI polls.
// Only an invalidation counter is process-wide. The positions themselves
// belong to the reader and are discarded when its playback changes.
static CHANGES: AtomicU64 = AtomicU64::new(1);
pub(crate) fn revision() -> u64 {
    CHANGES.load(Ordering::Acquire)
}

pub struct Store(pub Arc<Mutex<Connection>>);
#[derive(Serialize, Deserialize)]
struct Submission {
    id: Uuid,
    text: Option<String>,
}
#[derive(Serialize, Deserialize)]
pub struct Note {
    pub item: Uuid,
    pub id: Uuid,
    pub token: Uuid,
    pub point: Point,
    pub text: Option<String>,
    pub stamp: i64,
    pub remote: Option<Mark>,
    sent: Option<Submission>,
    pub error: Option<String>,
}
fn now() -> i64 {
    (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64
}
fn timestamp(raw: &str) -> i64 {
    time::OffsetDateTime::parse(raw, &time::format_description::well_known::Rfc3339)
        .map_or(0, |v| (v.unix_timestamp_nanos() / 1_000_000) as i64)
}
impl Note {
    pub fn new(item: Uuid, point: Point, text: String) -> Result<Self> {
        validate_note(&text)?;
        Ok(Self {
            item,
            id: Uuid::new_v4(),
            token: Uuid::new_v4(),
            point,
            text: Some(text),
            stamp: now(),
            remote: None,
            sent: None,
            error: None,
        })
    }
    fn imported(mark: Mark, id: Uuid) -> Self {
        Self {
            item: mark.item_id,
            id,
            token: Uuid::new_v4(),
            point: mark.position,
            text: Some(mark.note.clone()),
            stamp: timestamp(&mark.updated_at),
            remote: Some(mark),
            sent: None,
            error: None,
        }
    }
    pub fn dirty(&self) -> bool {
        self.sent.is_some() || self.text.as_deref() != self.remote.as_ref().map(|v| v.note.as_str())
    }
    pub fn verify(&self, token: Uuid) -> Result<()> {
        if self.token != token {
            return Err(CHANGED);
        }
        Ok(())
    }
    fn save(&self, db: &Connection) -> Result<()> {
        if self.text.is_none() && self.remote.is_none() && self.sent.is_none() {
            return self.remove(db);
        }
        let data = serde_json::to_string(self).map_err(|_| DISK)?;
        let state = if self.error.is_some() {
            2
        } else {
            i32::from(self.dirty())
        };
        db.execute(
            "INSERT INTO reader_notes(item,id,body,pending) VALUES(?,?,?,?)
            ON CONFLICT(item,id) DO UPDATE SET body=excluded.body,pending=excluded.pending",
            params![self.item.to_string(), self.id.to_string(), data, state],
        )
        .map_err(|_| DISK)?;
        CHANGES.fetch_add(1, Ordering::Release);
        Ok(())
    }
    fn remove(&self, db: &Connection) -> Result<()> {
        db.execute(
            "DELETE FROM reader_notes WHERE item=? AND id=?",
            [self.item.to_string(), self.id.to_string()],
        )
        .map_err(|_| DISK)?;
        CHANGES.fetch_add(1, Ordering::Release);
        Ok(())
    }
}
fn decode(item: Uuid, id: Uuid, raw: &str) -> Result<Note> {
    let n: Note = serde_json::from_str(raw).map_err(|_| DISK)?;
    if n.item != item
        || n.id != id
        || item.is_nil()
        || id.is_nil()
        || n.remote
            .as_ref()
            .is_some_and(|v| v.item_id != item || v.bookmark_id.is_nil())
        || n.point.book_ms < 0
        || n.point.media_version_id.is_nil()
        || n.point.track_id.is_nil()
    {
        return Err(DISK);
    }
    Ok(n)
}
fn load(db: &Connection, item: Uuid, id: Uuid) -> Result<Note> {
    let raw: String = db
        .query_row(
            "SELECT body FROM reader_notes WHERE item=? AND id=?",
            [item.to_string(), id.to_string()],
            |r| r.get(0),
        )
        .map_err(|_| CHANGED)?;
    decode(item, id, &raw)
}
fn book(db: &Connection, item: Uuid) -> Result<Vec<Note>> {
    let mut q = db
        .prepare("SELECT id,body FROM reader_notes WHERE item=? ORDER BY id")
        .map_err(|_| DISK)?;
    let rows = q
        .query_map([item.to_string()], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(|_| DISK)?;
    let mut result = vec![];
    for row in rows {
        let (id, raw) = row.map_err(|_| DISK)?;
        result.push(decode(item, id.parse().map_err(|_| DISK)?, &raw)?);
    }
    result.sort_by_key(|v| std::cmp::Reverse(v.stamp));
    Ok(result)
}
impl Store {
    pub fn add(&self, n: &Note) -> Result<()> {
        n.save(&self.0.lock().unwrap())
    }
    // Fetch positions only. Deleted notes and other audio editions must not
    // create ghost pins. The timeline still checks track IDs and offsets.
    pub(crate) fn positions(&self, item: Uuid, version: Uuid) -> Result<Vec<Point>> {
        let db = self.0.lock().unwrap();
        let mut q = db.prepare(
            "SELECT json_extract(body,'$.point') FROM reader_notes WHERE item=?1
             AND json_extract(body,'$.point.media_version_id')=?2 AND json_type(body,'$.text')='text'
             ORDER BY json_extract(body,'$.stamp') DESC,id LIMIT 512"
        ).map_err(|_|DISK)?;
        let rows = q
            .query_map([item.to_string(), version.to_string()], |row| {
                row.get::<_, String>(0)
            })
            .map_err(|_| DISK)?;
        let mut points = vec![];
        for row in rows {
            if let Ok(point) = serde_json::from_str(&row.map_err(|_| DISK)?) {
                points.push(point);
            }
        }
        Ok(points)
    }
    pub fn list(&self, item: Uuid) -> Result<Vec<Note>> {
        book(&self.0.lock().unwrap(), item)
    }
    pub fn get(&self, item: Uuid, id: Uuid) -> Result<Note> {
        load(&self.0.lock().unwrap(), item, id)
    }
    pub fn change(&self, item: Uuid, id: Uuid, token: Uuid, value: Option<String>) -> Result<()> {
        let db = self.0.lock().unwrap();
        let mut note = load(&db, item, id)?;
        note.verify(token)?;
        if let Some(raw) = value.as_deref() {
            validate_note(raw)?;
        }
        if note.text.is_none() || note.error.is_some() {
            return Err(CHANGED);
        }
        note.text = value;
        note.stamp = now();
        note.token = Uuid::new_v4();
        note.save(&db)
    }
    pub fn pending(&self, item: Option<Uuid>) -> Result<Vec<(Uuid, Uuid)>> {
        let db = self.0.lock().unwrap();
        let mut q=db.prepare("SELECT item,id FROM reader_notes WHERE pending=1 AND (?1 IS NULL OR item=?1) LIMIT 32").map_err(|_|DISK)?;
        let rows = q
            .query_map([item.map(|v| v.to_string())], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|_| DISK)?;
        rows.map(|row| {
            let (item, id) = row.map_err(|_| DISK)?;
            Ok((
                item.parse().map_err(|_| DISK)?,
                id.parse().map_err(|_| DISK)?,
            ))
        })
        .collect()
    }
    pub async fn send(&self, s: &mut Session, item: Uuid, id: Uuid) -> Result<()> {
        // Called under the session mutex. The DB is never held across a request.
        for _ in 0..3 {
            let work = {
                let db = self.0.lock().unwrap();
                let mut note = match load(&db, item, id) {
                    Err(CHANGED) => return Ok(()),
                    other => other?,
                };
                if note.error.is_some() || !note.dirty() {
                    return Ok(());
                }
                if note.sent.is_none() {
                    note.sent = Some(Submission {
                        id: Uuid::new_v4(),
                        text: note.text.clone(),
                    });
                    note.save(&db)?;
                }
                note
            };
            let sent = work.sent.as_ref().ok_or(DISK)?;
            let result = if let Some(remote) = work.remote.as_ref() {
                s.edit_mark(
                    item,
                    remote.bookmark_id,
                    remote.revision,
                    sent.text.as_deref(),
                    sent.id,
                )
                .await
            } else {
                s.add_mark(item, work.point, sent.text.as_deref().ok_or(DISK)?, sent.id)
                    .await
                    .map(Some)
            };
            let db = self.0.lock().unwrap();
            let mut latest = load(&db, item, id)?;
            if latest.sent.as_ref().map(|v| v.id) != Some(sent.id) {
                return Err(CHANGED);
            }
            match result {
                Ok(Some(mark)) => {
                    if mark.position != work.point {
                        return Err(CHANGED);
                    }
                    latest.remote = Some(mark);
                    latest.sent = None;
                    latest.save(&db)?;
                }
                Ok(None) => return latest.remove(&db),
                Err(e)
                    if matches!(
                        e,
                        sync::CHANGED
                            | sync::MISSING
                            | "专辑版本已更新，请重新打开详情"
                            | "站点拒绝访问"
                            | "书签坐标无效或已过期"
                    ) =>
                {
                    latest.error = Some(
                        if e == sync::CHANGED {
                            "其他设备也修改了这条书签"
                        } else {
                            e
                        }
                        .into(),
                    );
                    latest.sent = None;
                    latest.token = Uuid::new_v4();
                    return latest.save(&db);
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
    pub async fn snapshot(&self, s: &mut Session, item: Uuid) -> Result<HashMap<Uuid, Mark>> {
        let mut cursor = String::new();
        let mut seen = HashSet::new();
        let mut result = HashMap::new();
        loop {
            if !seen.insert(cursor.clone()) || seen.len() > 256 {
                return Err(LIMIT);
            }
            let response = s.bookmarks(item, &cursor).await?;
            for mark in response.items {
                if result.insert(mark.bookmark_id, mark).is_some() {
                    return Err(CHANGED);
                }
            }
            let Some(next) = response.next_cursor else {
                break;
            };
            cursor = next;
        }
        Ok(result)
    }
    fn merge(&self, item: Uuid, mut remote: HashMap<Uuid, Mark>) -> Result<()> {
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(|_| DISK)?;
        let existing = book(&tx, item)?;
        let uncertain = existing
            .iter()
            .any(|v| v.remote.is_none() && v.sent.is_some());
        for note in existing {
            let Some(previous) = note.remote.as_ref() else {
                continue;
            };
            let current = remote.remove(&previous.bookmark_id);
            if note.dirty() || note.error.is_some() {
                continue;
            }
            match current {
                None => note.remove(&tx)?,
                Some(mark) if mark != *previous => Note::imported(mark, note.id).save(&tx)?,
                _ => {}
            }
        }
        if !uncertain {
            for mark in remote.into_values() {
                Note::imported(mark, Uuid::new_v4()).save(&tx)?;
            }
        }
        tx.commit().map_err(|_| DISK)
    }
    pub async fn refresh(&self, s: &mut Session, item: Uuid) -> Result<()> {
        for (_, id) in self.pending(Some(item))? {
            self.send(s, item, id).await?;
        }
        let snapshot = self.snapshot(s, item).await?;
        self.merge(item, snapshot)
    }
    pub async fn compare(
        &self,
        s: &mut Session,
        item: Uuid,
        id: Uuid,
        token: Uuid,
    ) -> Result<Comparison> {
        let note = self.get(item, id)?;
        note.verify(token)?;
        if note.error.is_none() {
            return Err(CHANGED);
        }
        // A comparison can start in the cross-book notebook without an
        // open detail. Revalidate the original position against this album.
        let album = s.album(item).await?;
        let current = album.media_version_id == Some(note.point.media_version_id)
            && album.timeline.as_ref().is_some_and(|layout| {
                let point = note.point;
                if !(0..layout.duration_ms).contains(&point.book_ms) {
                    return false;
                }
                crate::album::timeline(layout).is_ok_and(|timeline| {
                    let at = timeline.position(point.book_ms);
                    at.track_id == point.track_id.as_u128() && at.track_ms == point.track_ms
                })
            });
        let mut snapshot = self.snapshot(s, item).await?;
        let remote = note
            .remote
            .as_ref()
            .and_then(|v| snapshot.remove(&v.bookmark_id));
        Ok(Comparison {
            title: album.title,
            current,
            note,
            remote,
            key: Uuid::new_v4(),
        })
    }
    pub async fn resolve(&self, s: &mut Session, shown: &Comparison, choice: &str) -> Result<()> {
        let n = &shown.note;
        let fresh = self.compare(s, n.item, n.id, n.token).await?;
        if fresh.remote != shown.remote || !shown.allows(choice) || !fresh.allows(choice) {
            return Err(CHANGED);
        }
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(|_| DISK)?;
        let mut note = load(&tx, n.item, n.id)?;
        note.verify(n.token)?;
        if note.error.is_none() || note.sent.is_some() {
            return Err(CHANGED);
        }
        match choice {
            "marks.server" | "marks.both" => {
                if choice == "marks.both" {
                    let text = note.text.clone().ok_or(CHANGED)?;
                    Note::new(note.item, note.point, text)?.save(&tx)?;
                }
                if let Some(remote) = shown.remote.clone() {
                    Note::imported(remote, note.id).save(&tx)?;
                } else {
                    note.remove(&tx)?;
                }
            }
            "marks.local" => {
                note.remote = shown.remote.clone();
                if let Some(mark) = &note.remote
                    && mark.position != note.point
                    && note.text.is_some()
                {
                    return Err(CHANGED);
                }
                note.error = None;
                note.token = Uuid::new_v4();
                note.save(&tx)?;
            }
            _ => return Err(CHANGED),
        }
        tx.commit().map_err(|_| DISK)
    }
}
pub struct Comparison {
    pub title: String,
    current: bool,
    pub note: Note,
    pub remote: Option<Mark>,
    pub key: Uuid,
}

impl Comparison {
    pub fn allows(&self, choice: &str) -> bool {
        match choice {
            "marks.server" => true,
            "marks.local" => {
                self.remote
                    .as_ref()
                    .is_none_or(|r| r.position == self.note.point)
                    && (self.note.text.is_none() || self.current)
            }
            "marks.both" => self.remote.is_some() && self.note.text.is_some() && self.current,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_later_offline_edit_keeps_the_pending_submission_immutable() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE reader_notes(item TEXT,id TEXT,body TEXT,pending INTEGER,PRIMARY KEY(item,id));").unwrap();
        let store = Store(Arc::new(Mutex::new(db)));
        let item = Uuid::new_v4();
        let point = Point {
            media_version_id: Uuid::new_v4(),
            track_id: Uuid::new_v4(),
            book_ms: 2000,
            track_ms: 1000,
        };
        let mut n = Note::new(item, point, "original".into()).unwrap();
        let key = Uuid::new_v4();
        n.sent = Some(Submission {
            id: key,
            text: n.text.clone(),
        });
        store.add(&n).unwrap();
        assert!(store.positions(item, point.media_version_id).unwrap() == vec![point]);
        assert!(store.positions(item, Uuid::new_v4()).unwrap().is_empty());
        assert!(
            store
                .positions(Uuid::new_v4(), point.media_version_id)
                .unwrap()
                .is_empty()
        );
        store
            .change(item, n.id, n.token, Some("later".into()))
            .unwrap();
        assert!(store.change(item, n.id, n.token, None).is_err());
        let edited = store.get(item, n.id).unwrap();
        assert_eq!(edited.text.as_deref(), Some("later"));
        let sent = edited.sent.unwrap();
        assert_eq!(sent.id, key);
        assert_eq!(sent.text.as_deref(), Some("original"));
        store.change(item, n.id, edited.token, None).unwrap();
        assert_eq!(store.pending(Some(item)).unwrap(), vec![(item, n.id)]);
        assert!(store.get(item, n.id).unwrap().text.is_none());
        assert!(
            store
                .positions(item, point.media_version_id)
                .unwrap()
                .is_empty()
        );
    }
}
