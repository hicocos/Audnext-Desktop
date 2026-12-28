//! A local view of the owner's notes. Only rows with a bookmark get display
//! metadata. Do not request or store the entire site's catalog for this view.
use super::*;
use audnext_site::media::Layout;
use ring::digest::{Context, SHA256};

pub(crate) const PAGE: usize = 24;
#[derive(Clone, Default)]
pub(crate) struct Filter {
    pub query: String,
    pub book: Option<Uuid>,
    pub grouped: bool,
    pub pending: bool,
    pub conflicts: bool,
    pub page: usize,
    pub picked: Option<HashSet<Uuid>>,
}
pub(crate) struct Row {
    pub note: Note,
    pub title: String,
    pub chapter: String,
}
pub(crate) struct BookGroup {
    pub item: Uuid,
    pub title: String,
    pub count: usize,
    pub pending: usize,
}
pub(crate) struct Results {
    pub counts: [usize; 3],
    pub books: usize,
    pub total: usize,
    pub text_count: usize,
    pub rows: Vec<Row>,
    pub retained: HashSet<Uuid>,
    pub signature: [u8; 32],
}
impl Store {
    pub fn add_instant(&self, n: &Note, title: &str, chapter: &str) -> Result<bool> {
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(|_| DISK)?;
        let exists:bool=tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM reader_notes WHERE item=?1 AND
             json_extract(body,'$.point.media_version_id')=?2 AND json_extract(body,'$.point.book_ms')/1000=?3
             AND json_extract(body,'$.text')=?4)",
            params![n.item.to_string(),n.point.media_version_id.to_string(),n.point.book_ms/1000,n.text],|r|r.get(0)).map_err(|_|DISK)?;
        if exists {
            return Ok(false);
        }
        n.save(&tx)?;
        tx.execute(
            "INSERT INTO note_labels(item,id,version,title,chapter) VALUES(?,?,?,?,?)",
            params![
                n.item.to_string(),
                n.id.to_string(),
                n.point.media_version_id.to_string(),
                title.chars().take(320).collect::<String>(),
                chapter.chars().take(320).collect::<String>()
            ],
        )
        .map_err(|_| DISK)?;
        tx.commit().map_err(|_| DISK)?;
        Ok(true)
    }
    pub fn label_notes(&self, item: Uuid, title: &str, layout: &Layout) -> Result<()> {
        let notes = self.list(item)?;
        if notes.is_empty() {
            return Ok(());
        }
        let title: String = title.chars().take(320).collect();
        let chapters = crate::album::chapters(layout);
        let timeline = crate::album::timeline(layout)?;
        let mut db = self.0.lock().unwrap();
        let tx = db.transaction().map_err(|_| DISK)?;
        for note in notes {
            let at = note.point.book_ms;
            if note.point.media_version_id != layout.media_version_id
                || !(0..layout.duration_ms).contains(&at)
            {
                continue;
            }
            let position = timeline.position(at);
            if note.point.track_id.as_u128() != position.track_id
                || note.point.track_ms != position.track_ms
            {
                continue;
            }
            let chapter = chapters
                .partition_point(|v| v.1 <= at)
                .checked_sub(1)
                .filter(|&n| at < chapters[n].2)
                .map(|n| chapters[n].0.chars().take(320).collect::<String>())
                .unwrap_or_default();
            // If sync removed the note during lookup, an out-of-date label
            // must not recreate it. Key labels to the original audio edition.
            tx.execute("INSERT INTO note_labels(item,id,version,title,chapter)
                SELECT item,id,?3,?4,?5 FROM reader_notes WHERE item=?1 AND id=?2
                ON CONFLICT(item,id) DO UPDATE SET version=excluded.version,title=excluded.title,chapter=excluded.chapter
                WHERE version<>excluded.version OR title<>excluded.title OR chapter<>excluded.chapter",
                params![item.to_string(),note.id.to_string(),layout.media_version_id.to_string(),title,chapter]
            ).map_err(|_|DISK)?;
        }
        tx.commit().map_err(|_| DISK)
    }
    /// Labels are optional, scoped to this profile and tied to the edition
    /// that supplied the chapter. Do not pull the catalog for this picker.
    pub fn marked_books(&self) -> Result<Vec<BookGroup>> {
        let db = self.0.lock().unwrap();
        let mut q = db
            .prepare(
                "SELECT n.item, coalesce(max(l.title),max(d.title),'未记录书名') AS title,
            count(*),sum(n.pending<>0)
            FROM reader_notes n LEFT JOIN note_labels l ON l.item=n.item AND l.id=n.id
                AND l.version=json_extract(n.body,'$.point.media_version_id')
            LEFT JOIN downloads d ON d.item=n.item
            WHERE n.pending=2 OR json_extract(n.body,'$.text') IS NOT NULL
            GROUP BY n.item ORDER BY title COLLATE audio_title,n.item",
            )
            .map_err(|_| DISK)?;
        let mut cursor = q.query([]).map_err(|_| DISK)?;
        let mut rows = vec![];
        while let Some(r) = cursor.next().map_err(|_| DISK)? {
            rows.push(BookGroup {
                item: r
                    .get::<_, String>(0)
                    .map_err(|_| DISK)?
                    .parse()
                    .map_err(|_| DISK)?,
                title: r.get(1).map_err(|_| DISK)?,
                count: r.get::<_, u32>(2).map_err(|_| DISK)? as usize,
                pending: r.get::<_, u32>(3).map_err(|_| DISK)? as usize,
            });
        }
        Ok(rows)
    }
    pub fn index(&self, f: &Filter, export: bool) -> Result<Results> {
        let db = self.0.lock().unwrap();
        let order = if f.grouped {
            "title COLLATE audio_title,item,book_ms,id"
        } else {
            "stamp DESC,item,id"
        };
        let start = f.page.saturating_mul(PAGE);
        let stop = start.saturating_add(PAGE);
        let mut stmt=db.prepare(&format!(
            "WITH notes AS (
                SELECT n.item,n.id,n.pending,
                    coalesce(l.title,d.title,'未记录书名') AS title,
                    coalesce(l.chapter,'') AS chapter,
                    json_extract(n.body,'$.stamp') AS stamp,
                    json_extract(n.body,'$.point.book_ms') AS book_ms,
                    json_extract(n.body,'$.token') AS token,
                    json_extract(n.body,'$.text') AS note
                FROM reader_notes n
                LEFT JOIN note_labels l ON l.item=n.item AND l.id=n.id
                    AND l.version=json_extract(n.body,'$.point.media_version_id')
                LEFT JOIN downloads d ON d.item=n.item
                WHERE (?1 IS NULL OR n.item=?1) AND (n.pending=2 OR json_extract(n.body,'$.text') IS NOT NULL)
            )
            SELECT item,id,title,chapter,token,note IS NOT NULL,pending FROM notes
            WHERE ?2='' OR instr(lower(title || ' ' || chapter || ' ' || coalesce(note,'')),lower(?2))>0
            ORDER BY {order}")).map_err(|_|DISK)?;
        let mut cursor = stmt
            .query(params![f.book.map(|v| v.to_string()), f.query])
            .map_err(|_| DISK)?;
        let mut result = Results {
            counts: [0; 3],
            books: 0,
            total: 0,
            text_count: 0,
            rows: vec![],
            retained: HashSet::new(),
            signature: [0; 32],
        };
        let mut books = HashSet::new();
        let mut signature = Context::new(&SHA256);
        let mut bytes = 0;
        while let Some(row) = cursor.next().map_err(|_| DISK)? {
            let state: i32 = row.get(6).map_err(|_| DISK)?;
            result.counts[0] += 1;
            result.counts[1] += usize::from(state != 0);
            result.counts[2] += usize::from(state == 2);
            if (f.pending && state == 0) || (f.conflicts && state != 2) {
                continue;
            }
            books.insert(row.get::<_, String>(0).map_err(|_| DISK)?);
            let text: bool = row.get(5).map_err(|_| DISK)?;
            let token: String = row.get(4).map_err(|_| DISK)?;
            let token: Uuid = token.parse().map_err(|_| DISK)?;
            let include = text && f.picked.as_ref().is_none_or(|p| p.contains(&token));
            if include {
                if f.picked.is_some() {
                    result.retained.insert(token);
                }
                result.text_count += 1;
                signature.update(token.as_bytes());
            }
            let index = result.total;
            result.total += 1;
            if !(if export {
                include
            } else {
                (start..stop).contains(&index)
            }) {
                continue;
            }
            let id = |i: usize| {
                row.get::<_, String>(i)
                    .map_err(|_| DISK)?
                    .parse()
                    .map_err(|_| DISK)
            };
            let note = load(&db, id(0)?, id(1)?)?;
            note.verify(token)?;
            let title: String = row.get(2).map_err(|_| DISK)?;
            let chapter: String = row.get(3).map_err(|_| DISK)?;
            bytes += title.len() + chapter.len() + note.text.as_deref().map_or(0, str::len) + 128;
            if bytes > 16 * 1024 * 1024 {
                return Err("笔记过多，请按书籍或关键词筛选后导出");
            }
            result.rows.push(Row {
                note,
                title,
                chapter,
            });
        }
        result.books = books.len();
        result
            .signature
            .copy_from_slice(signature.finish().as_ref());
        Ok(result)
    }
}
