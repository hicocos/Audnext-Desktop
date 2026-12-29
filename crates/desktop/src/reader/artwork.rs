//! Disposable online images never enter the sync or offline license database.
//! Indexes are scoped by site, user and device. A cached PNG is never served
//! until a conditional GET has confirmed both permission and the exact ETag.
mod queue;
use super::{
    panels::{Command as Cmd, Entry, Panel},
    *,
};
use audnext_site::media::Artwork;
pub(super) use queue::Thumbnails;
use rusqlite::{Connection, params};

const BUDGET: i64 = 80 * 1024 * 1024;
const DISABLED: &str = "cache.artwork.disabled";
const UNAVAILABLE: &str = "无法访问本机封面缓存";
pub(super) struct Cache {
    db: Connection,
    enabled: bool,
}
struct Hit {
    tag: String,
    png: Vec<u8>,
}

// The cache read and commit stay on the reader queue. Only the network
// operation runs alongside the album's optional skip-settings request.
pub(super) struct CoverRequest {
    id: Uuid,
    cover: Cover,
    side: u32,
    resource: String,
    cached: Option<Hit>,
}

impl CoverRequest {
    pub(super) async fn fetch(&self, reader: &MediaReader<'_>) -> Result<Artwork> {
        let tag = self.cached.as_ref().map(|hit| hit.tag.as_str());
        reader.artwork(&self.cover, self.side, tag).await
    }
}
impl Cache {
    fn open(root: &std::path::Path, owner: &str, enabled: bool) -> Result<Self> {
        if owner.len() != 64 || !owner.bytes().all(|v| v.is_ascii_hexdigit()) {
            return Err(UNAVAILABLE);
        }
        downloads::private_dir(root)?;
        let path = root.join(format!("{owner}.sqlite3"));
        drop(downloads::file(&path)?);
        let db = Connection::open(path).map_err(|_| UNAVAILABLE)?;
        Self::init(db, enabled).map_err(|_| UNAVAILABLE)
    }
    fn init(db: Connection, enabled: bool) -> rusqlite::Result<Self> {
        db.busy_timeout(Duration::from_millis(120))?;
        db.execute_batch(
            "PRAGMA auto_vacuum=FULL;
            PRAGMA synchronous=NORMAL;
            CREATE TABLE IF NOT EXISTS home_preview(
                scope TEXT PRIMARY KEY, saved INTEGER NOT NULL, counts TEXT NOT NULL, titles TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS pictures(
                item TEXT NOT NULL,side INTEGER NOT NULL,resource TEXT NOT NULL,etag TEXT NOT NULL,
                png BLOB NOT NULL,checksum BLOB NOT NULL,touch INTEGER NOT NULL,
                UNIQUE(item,side)
            );
            CREATE INDEX IF NOT EXISTS pictures_access ON pictures(touch);",
        )?;
        let cache = Self { db, enabled };
        if !enabled {
            cache.clear()?;
        }
        Ok(cache)
    }
    fn lookup(&self, item: &str, side: u32, resource: &str) -> Option<Hit> {
        if !self.enabled {
            return None;
        }
        let hit = self
            .db
            .query_row(
                "SELECT etag,png,checksum FROM pictures
            WHERE item=?1 AND side=?2 AND resource=?3 AND length(png) BETWEEN 1 AND 2097152
            AND length(etag)<=160 AND length(checksum)=32",
                params![item, side, resource],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Vec<u8>>(1)?,
                        row.get::<_, Vec<u8>>(2)?,
                    ))
                },
            )
            .ok()?;
        if digest(&SHA256, &hit.1).as_ref() != hit.2 {
            self.remove(item);
            return None;
        }
        Some(Hit {
            tag: hit.0,
            png: hit.1,
        })
    }
    fn touch(&self, item: &str, side: u32) {
        let _=self.db.execute("UPDATE pictures SET touch=(SELECT coalesce(max(touch),0)+1 FROM pictures) WHERE item=?1 AND side=?2",params![item,side]);
    }
    fn save(
        &mut self,
        item: &str,
        side: u32,
        resource: &str,
        tag: &str,
        png: &[u8],
    ) -> rusqlite::Result<()> {
        if !self.enabled || png.len() > 2 * 1024 * 1024 {
            return Ok(());
        }
        let tx = self.db.transaction()?;
        tx.execute(
            "DELETE FROM pictures WHERE item=?1 AND resource<>?2",
            params![item, resource],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO pictures(item,side,resource,etag,png,checksum,touch)
            VALUES(?1,?2,?3,?4,?5,?6,(SELECT coalesce(max(touch),0)+1 FROM pictures))",
            params![
                item,
                side,
                resource,
                tag,
                png,
                digest(&SHA256, png).as_ref()
            ],
        )?;
        // Keep both many small thumbnails and a few large covers bounded.
        tx.execute(
            "DELETE FROM pictures WHERE rowid IN (
            SELECT id FROM (SELECT rowid AS id, row_number() OVER w AS n,
                sum(length(png)) OVER w AS bytes FROM pictures WINDOW w AS (ORDER BY touch DESC))
            WHERE bytes>?1 OR n>1200)",
            [BUDGET],
        )?;
        tx.commit()
    }
    pub fn remove(&self, item: &str) {
        let _ = self.db.execute("DELETE FROM pictures WHERE item=?", [item]);
    }
    // Only display labels are persisted, never reading positions, grants,
    // playback targets, identities, cursors, or links to a private resource.
    pub(super) fn save_home(
        &self,
        scope: &str,
        counts: &str,
        titles: &str,
    ) -> rusqlite::Result<()> {
        if !self.enabled {
            return Ok(());
        }
        if counts.is_empty() && titles.is_empty() {
            self.db
                .execute("DELETE FROM home_preview WHERE scope=?", [scope])?;
            return Ok(());
        }
        self.db.execute(
            "INSERT OR REPLACE INTO home_preview(scope,saved,counts,titles)
            VALUES (?1,unixepoch(),?2,?3)",
            params![scope, counts, titles],
        )?;
        self.db.execute_batch(
            "DELETE FROM home_preview WHERE rowid IN (
            SELECT rowid FROM home_preview ORDER BY saved DESC,rowid DESC LIMIT -1 OFFSET 6);",
        )
    }
    pub(super) fn clear_home(&self) -> rusqlite::Result<()> {
        self.db.execute("DELETE FROM home_preview", [])?;
        Ok(())
    }
    pub(super) fn home(&self, scope: &str) -> Option<(String, String)> {
        if !self.enabled {
            return None;
        }
        self.db
            .execute(
                "DELETE FROM home_preview WHERE unixepoch()-saved NOT BETWEEN 0 AND 43199",
                [],
            )
            .ok()?;
        self.db
            .query_row(
                "SELECT counts,titles FROM home_preview WHERE scope=? AND length(counts)<=128
            AND length(titles)<=1024 AND unixepoch()-saved BETWEEN 0 AND 43199",
                [scope],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok()
    }
    pub fn clear(&self) -> rusqlite::Result<()> {
        self.clear_home()?;
        self.db.execute("DELETE FROM pictures", [])?;
        Ok(())
    }
    fn usage(&self) -> rusqlite::Result<(u32, i64)> {
        self.db.query_row(
            "SELECT count(*),coalesce(sum(length(png)),0) FROM pictures",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }
}
impl Reader {
    pub(super) fn load_artwork(&mut self) {
        let Some(downloads) = self.downloads.as_ref() else {
            return;
        };
        let enabled = self.preference(DISABLED).is_ok_and(|s| s != "1");
        self.artwork = directory()
            .and_then(|dir| {
                Cache::open(
                    &dir.with_file_name("covers"),
                    &downloads.catalog.key,
                    enabled,
                )
            })
            .ok();
    }
    pub(super) fn clear_artwork(&mut self) {
        self.thumbnails.close(&self.rt);
        if let Some(c) = self.artwork.take() {
            let _ = c.clear();
        }
    }
    pub(super) fn remove_artwork(&mut self, id: Uuid) {
        self.thumbnails.forget(id);
        for job in &mut self.extras {
            job.forget_art(id);
        }
        if self
            .selected
            .as_ref()
            .is_some_and(|b| b.online_detail && b.album.item_id == id && b.cover.is_some())
        {
            self.detail_dirty = true;
        }
        if self
            .playing
            .as_ref()
            .is_some_and(|b| b.online_detail && b.album.item_id == id && b.cover.is_some())
        {
            self.jacket_revision = self.jacket_revision.wrapping_add(1).max(1);
        }
        for book in [&mut self.playing, &mut self.selected]
            .into_iter()
            .flatten()
        {
            if book.online_detail && book.album.item_id == id {
                book.cover = None;
            }
        }
        if let Some(c) = self.artwork.as_ref() {
            c.remove(&id.to_string());
        }
    }
    pub(super) fn cover_request(&self, id: Uuid, cover: &Cover, side: u32) -> CoverRequest {
        let resource = format!("{}/{}", cover.media_version_id, cover.resource_id);
        let cached = self
            .artwork
            .as_ref()
            .and_then(|v| v.lookup(&id.to_string(), side, &resource));
        CoverRequest {
            id,
            cover: cover.clone(),
            side,
            resource,
            cached,
        }
    }
    pub(super) fn online_cover(&mut self, id: Uuid, cover: &Cover, side: u32) -> Result<Vec<u8>> {
        let request = self.cover_request(id, cover, side);
        let session = self.session.as_ref().ok_or(SIGN_IN)?;
        let response = self.rt.block_on(request.fetch(&MediaReader::new(session)));
        self.finish_cover(request, response)
    }
    pub(super) fn finish_cover(
        &mut self,
        request: CoverRequest,
        response: Result<Artwork>,
    ) -> Result<Vec<u8>> {
        let CoverRequest {
            id,
            side,
            resource,
            cached,
            ..
        } = request;
        let item = id.to_string();
        self.discard_expired();
        if !self.active() {
            return Err(SIGN_IN);
        }
        match response {
            Ok(Artwork::Current) => {
                if let Some(cache) = self.artwork.as_ref() {
                    cache.touch(&item, side);
                }
                Ok(cached.ok_or(UNAVAILABLE)?.png)
            }
            Ok(Artwork::Fresh { data, etag }) => {
                let png = album::png(data, side)?;
                if let Some(cache) = self.artwork.as_mut() {
                    if let Some(tag) = etag {
                        let _ = cache.save(&item, side, &resource, &tag, &png);
                    } else {
                        cache.remove(&item);
                    }
                }
                Ok(png)
            }
            Err(e) => {
                self.invalidate_denied(e);
                if !audnext_site::media::retryable(e) {
                    self.remove_artwork(id);
                }
                Err(e)
            }
        }
    }
    pub(super) fn storage_panel(&mut self, op: &str, arg: i64) -> Result<Panel> {
        let mut p = Panel {
            title: "存储管理".into(),
            note: "仅统计当前站点、账号和设备的本机数据。".into(),
            actions: vec![Cmd::new("我的收听", "tools"), Cmd::new("刷新", "storage")],
            ..Default::default()
        };
        let (_, summary) = self.downloads.as_ref().ok_or(SIGN_IN)?.overview()?;
        p.rows.push(Entry {
            title: "本机下载".into(),
            info: summary,
            actions: vec![Cmd::new("管理下载任务", "transfers")],
            detail: "下载含离线许可、专辑详情和独立封面，清理在线封面不会影响离线收听。".into(),
            ..Default::default()
        });
        if op == "storage.clear" || op == "storage.artwork" {
            let enabled = arg == 1;
            if op == "storage.artwork" && !matches!(arg, 0 | 1) {
                return Err(INVALID_PAGE);
            }
            if op == "storage.clear" || !enabled {
                self.thumbnails.reset();
                self.artwork
                    .as_ref()
                    .ok_or(UNAVAILABLE)?
                    .clear()
                    .map_err(|_| UNAVAILABLE)?;
                p.note = "已清理当前账号的在线封面和首页预览。".into();
            }
            if op == "storage.artwork" {
                self.prefer(DISABLED, if enabled { "0" } else { "1" })?;
                self.artwork.as_mut().ok_or(UNAVAILABLE)?.enabled = enabled;
            }
        }
        let mut row = Entry {
            title: "在线封面".into(),
            ..Default::default()
        };
        if let Some(c) = &self.artwork
            && let Ok((count, bytes)) = c.usage()
        {
            row.info = if c.enabled {
                format!(
                    "{} 张  ·  {}  ·  最多 80 MiB",
                    count,
                    downloads::size(bytes)
                )
            } else {
                "已关闭本机缓存".into()
            };
            row.detail = "同一页复用已加载的封面，跨页使用磁盘缓存前向站点确认。仅在非计费网络预取首页首排。自动登录时可预览 12 小时内的新书标题和统计。退出登录会清理两项缓存。".into();
            if c.enabled {
                row.actions.push(
                    Cmd::new("关闭并清理", "storage.artwork")
                        .arg(0)
                        .confirm("关闭并清理此账号的在线封面和首页预览缓存？"),
                );
            } else {
                row.actions
                    .push(Cmd::new("开启缓存", "storage.artwork").arg(1));
            }
            if count > 0 {
                row.actions.push(
                    Cmd::new("清理缓存", "storage.clear")
                        .confirm("清除本机为这个账号缓存的在线封面和首页预览？"),
                );
            }
        } else {
            row.info = "缓存不可用，在线封面仍可按需读取。".into();
        }
        p.rows.push(row);
        let conn = self.sync.as_ref().ok_or(SIGN_IN)?.database();
        let (files, size): (u32, i64) = conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT count(*),coalesce(sum(length(cues)),0) FROM caption_files",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| STORAGE)?;
        p.rows.push(Entry {
            title: "本机字幕".into(),
            info: format!("{files} 份  ·  {}", downloads::size(size)),
            actions: vec![Cmd::new("字幕设置", "subtitles")],
            ..Default::default()
        });
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn home_previews_are_scoped_bounded_and_expire() {
        let c = Cache::init(Connection::open_in_memory().unwrap(), true).unwrap();
        for i in 0..7 {
            c.save_home(&i.to_string(), "summary", "title").unwrap();
        }
        assert!(c.home("0").is_none());
        assert!(c.home("all").is_none());
        assert_eq!(c.home("6").unwrap().1, "title");
        c.db.execute("UPDATE home_preview SET saved=saved-43200", [])
            .unwrap();
        assert!(c.home("6").is_none());
        c.save_home("one", "summary", "title").unwrap();
        c.clear().unwrap();
        assert!(c.home("one").is_none());
    }
    #[test]
    fn artwork_keys_include_size_and_version_and_damaged_entries_are_discarded() {
        let mut c = Cache::init(Connection::open_in_memory().unwrap(), true).unwrap();
        c.save("a", 120, "v1", "one", b"small").unwrap();
        c.save("a", 480, "v1", "two", b"large").unwrap();
        assert_eq!(c.lookup("a", 480, "v1").unwrap().png, b"large");
        assert!(c.lookup("a", 120, "v2").is_none());
        assert!(c.lookup("b", 120, "v1").is_none());
        c.save("a", 120, "v2", "three", b"small").unwrap();
        assert!(c.lookup("a", 480, "v1").is_none());
        c.db.execute("UPDATE pictures SET png=x'1234'", []).unwrap();
        assert!(c.lookup("a", 120, "v2").is_none());
        assert_eq!(c.usage().unwrap(), (0, 0));
    }
}
