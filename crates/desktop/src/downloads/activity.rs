//! Resume metadata stays in the existing device profile. Adding columns with
//! defaults keeps older explicit-column inserts readable after an upgrade.
use super::*;

pub(super) fn prepare(conn: &mut rusqlite::Connection) -> Result<()> {
    let tx = db(conn.transaction())?;
    let columns: bool = db(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('downloads') WHERE name='duration')",
        [],
        |r| r.get(0),
    ))?;
    if !columns {
        db(tx.execute_batch(
            "ALTER TABLE downloads ADD COLUMN duration INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE downloads ADD COLUMN played INTEGER NOT NULL DEFAULT 0;
             UPDATE downloads SET duration=coalesce(json_extract(detail,'$.duration_ms'),0),
                 credits=trim(credits||coalesce(' · '||(SELECT group_concat(json_extract(value,'$.name'),'、') FROM json_each(detail,'$.narrators')),'')
                    ||coalesce(' · '||(SELECT group_concat(json_extract(value,'$.name'),'、') FROM json_each(detail,'$.series')),''),' ·')
                WHERE json_valid(detail);"
        ))?;
    }
    // The progress service and the transfer catalog share one connection.
    // Remember the position of a streamed edition for its matching download
    // as well. An old history-only branch must not move that resume point.
    if db(tx.table_exists(None, "branch_positions"))? {
        db(tx.execute_batch(
            "CREATE TEMP TRIGGER IF NOT EXISTS remember_copy_position AFTER INSERT ON main.branch_positions
              BEGIN
                UPDATE downloads SET position=json_extract(NEW.point,'$.book_ms'),played=CAST(unixepoch('subsec')*1000 AS INTEGER)
                  WHERE item=(SELECT item FROM branches WHERE branch=NEW.branch AND mode='progress' AND blocked=0)
                    AND version=json_extract(NEW.point,'$.media_version_id') AND state=4 AND until>unixepoch()
                    AND json_extract(NEW.point,'$.book_ms') BETWEEN 0 AND duration
                    AND position<>json_extract(NEW.point,'$.book_ms');
              END;"
        ))?;
    }
    db(tx.commit())
}

pub(super) fn credits(book: &Album) -> String {
    let mut parts = vec![];
    for (tag, names) in [
        ("", &book.authors),
        ("演播 ", &book.narrators),
        ("系列 ", &book.series),
    ] {
        let names = names
            .iter()
            .map(|p| p.name.trim())
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join("、");
        if !names.is_empty() {
            parts.push(format!("{tag}{names}"))
        }
    }
    parts.join(" · ")
}
pub(super) fn progress(at: i64, duration: i64) -> Option<(String, (u64, u64))> {
    if duration <= 0 || at <= 0 || at > duration {
        return None;
    }
    let text = if at == duration {
        "本机已播至结尾".into()
    } else {
        let s = at / 1000;
        let percent = i128::from(at) * 100 / i128::from(duration);
        format!(
            "本机 {percent}% · {:02}:{:02}:{:02}",
            s / 3600,
            s / 60 % 60,
            s % 60
        )
    };
    Some((text, (at as u64, duration as u64)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_preserves_old_positions_and_follows_only_the_active_edition() {
        let mut c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(r#"
            CREATE TABLE downloads(item TEXT PRIMARY KEY,version TEXT,credits TEXT,detail TEXT,
                                  state INTEGER,position INTEGER,until INTEGER);
            CREATE TABLE branches(branch TEXT PRIMARY KEY,item TEXT,mode TEXT,blocked INTEGER);
            CREATE TABLE branch_positions(branch TEXT PRIMARY KEY,point TEXT);
            INSERT INTO branches VALUES('active','book','progress',0),('other','book','history_only',0);
            INSERT INTO downloads VALUES('book','version','作者','{"duration_ms":6000,"narrators":[{"name":"冬青"}],"series":[{"name":"晚风"}]}',4,1000,unixepoch()+600);
            INSERT INTO downloads VALUES('pending','none','','',1,-1,0);
        "#).unwrap();
        prepare(&mut c).unwrap();
        prepare(&mut c).unwrap();
        let value = || {
            c.query_row(
                "SELECT position,duration,credits FROM downloads WHERE item='book'",
                [],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                },
            )
            .unwrap()
        };
        assert_eq!(value(), (1000, 6000, "作者 · 冬青 · 晚风".into()));
        for (branch, version, at, expected) in [
            ("active", "version", 2000, 2000),
            ("other", "version", 3900, 2000),
            ("active", "old", 400, 2000),
            ("active", "version", 6100, 2000),
            ("active", "version", 1500, 1500),
        ] {
            c.execute("INSERT OR REPLACE INTO branch_positions VALUES(?,json_object('book_ms',?,'media_version_id',?))",params![branch,at,version]).unwrap();
            assert_eq!(value().0, expected);
        }
    }
}
