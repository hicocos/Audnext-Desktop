//! Shared search model for the native desktop prototypes.
mod album;
mod audio;
mod captions;
mod downloads;
mod ffi;
mod material;
mod notes;
pub mod playback;
mod progress;
mod reader;
mod skip;
mod updates;
mod vault;

use rusqlite::{Connection, Result, params};

pub struct Shelf(Connection);

#[derive(Debug, PartialEq, Eq)]
pub struct Book {
    pub id: u32,
    pub title: String,
    pub author: String,
}

// FTS5's default tokenizer treats continuous Chinese text as one token.
// Index each alphanumeric character separately and query a quoted phrase.
// This also supports two-character names, a single character and serial numbers.
fn terms(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for ch in text.chars().filter(|c| c.is_alphanumeric()) {
        out.push(ch);
        out.push(' ');
    }
    out
}

impl Shelf {
    pub fn demo(count: u32) -> Result<Self> {
        if count > 100_000 {
            return Err(rusqlite::Error::InvalidParameterName("count".into()));
        }
        let mut db = Connection::open_in_memory()?;
        let tx = db.transaction()?;
        tx.execute_batch(
            "CREATE TABLE books(id INTEGER PRIMARY KEY, title TEXT NOT NULL, author TEXT NOT NULL);
             CREATE VIRTUAL TABLE terms USING fts5(title,author,content='',columnsize=0);",
        )?;
        {
            let mut insert = tx.prepare("INSERT INTO books VALUES (?1,?2,?3)")?;
            let mut index =
                tx.prepare("INSERT INTO terms(rowid,title,author) VALUES (?1,?2,?3)")?;
            let places = [
                "森林", "海岸", "长安", "山谷", "北境", "江南", "河畔", "海岛", "云端", "星河",
            ];
            let stories = [
                "来信",
                "手记",
                "奇遇",
                "漫游",
                "往事",
                "夜话",
                "之旅",
                "故事集",
                "疑案",
                "回声",
            ];
            let authors = ["林舟", "闻溪", "许晴川", "余秋", "苏远", "陈木", "周夏"];
            for i in 0..count as usize {
                let id = i as u32 + 1;
                let place = places[i % places.len()];
                let story = stories[(i / places.len()) % stories.len()];
                let title = format!("{place}{story} · {id:06}");
                let author = authors[i % authors.len()];
                insert.execute(params![id, title, author])?;
                index.execute(params![id, terms(&title), terms(author)])?;
            }
        }
        tx.commit()?;
        Ok(Self(db))
    }

    pub fn search(&self, query: &str, offset: u32, limit: u32) -> Result<Vec<Book>> {
        if !(1..=200).contains(&limit) || query.len() > 1024 {
            return Err(rusqlite::Error::InvalidParameterName(
                "query or limit".into(),
            ));
        }
        let read = |row: &rusqlite::Row<'_>| {
            Ok(Book {
                id: row.get(0)?,
                title: row.get(1)?,
                author: row.get(2)?,
            })
        };
        if query.trim().is_empty() {
            // Demo IDs are dense and start at one. Jump directly to the requested page.
            return self
                .0
                .prepare_cached(
                    "SELECT id,title,author FROM books WHERE id > ?1 ORDER BY id LIMIT ?2",
                )?
                .query_map(params![offset, limit], read)?
                .collect();
        }
        let phrase = terms(query);
        if phrase.is_empty() {
            return Ok(Vec::new());
        }
        // Apply the page limit to rowids first so we only decode visible records.
        self.0.prepare_cached(
            "SELECT b.id,b.title,b.author FROM
             (SELECT rowid FROM terms WHERE terms MATCH ?1 ORDER BY rowid LIMIT ?2 OFFSET ?3) AS hits
             JOIN books b ON b.id=hits.rowid ORDER BY b.id",
        )?.query_map(params![format!("\"{phrase}\""), limit, offset], read)?.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_search_handles_short_chinese_terms_author_and_numbers() {
        let shelf = Shelf::demo(110).unwrap();
        for query in ["森林", "林来", "森", "林舟", "000001", " 森林\" "] {
            assert_eq!(shelf.search(query, 0, 1).unwrap()[0].id, 1);
        }
        for query in ["*", "OR", "来信林舟", "999999"] {
            assert!(shelf.search(query, 0, 100).unwrap().is_empty());
        }
    }

    #[test]
    fn pages_are_disjoint_and_stable() {
        let shelf = Shelf::demo(207).unwrap();
        for query in ["", "森", "林"] {
            let mut pages = shelf.search(query, 0, 7).unwrap();
            pages.extend(shelf.search(query, 7, 13).unwrap());
            assert_eq!(pages, shelf.search(query, 0, 20).unwrap());
            assert!(pages.windows(2).all(|w| w[0].id < w[1].id));
        }
        assert_eq!(shelf.search("", 200, 100).unwrap().len(), 7);
        assert!(shelf.search("", u32::MAX, 100).unwrap().is_empty());
        assert!(shelf.search("", 0, 201).is_err());
        assert!(shelf.search("", 0, 0).is_err());
        assert!(shelf.search(&"森".repeat(400), 0, 10).is_err());
        assert!(Shelf::demo(100_001).is_err());
    }
}
