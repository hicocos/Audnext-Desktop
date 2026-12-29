//! Build a seekable block map only as part of a successful whole-file check.
//! A decoder sees bytes from the exact buffer that just passed verification.
//! The map is disposable, scoped to a profile and a specific manifest entry.
use super::*;
use ring::digest::{Context, SHA256, digest};
use rusqlite::OptionalExtension;
use std::io;
use symphonia::core::io::MediaSource;

const BLOCK: u64 = 256 * 1024;
const HASH: usize = 32;
const MAX_MAP: u64 = 8 * 1024 * 1024;

fn open(path: &Path, entry: &Entry) -> Result<File> {
    if path.is_symlink() {
        return Err(CORRUPT);
    }
    let file = File::open(path).map_err(|_| CORRUPT)?;
    let meta = file.metadata().map_err(|_| CORRUPT)?;
    if !meta.is_file() || meta.len() != entry.length_bytes {
        return Err(CORRUPT);
    }
    Ok(file)
}
fn map_size(len: u64) -> u64 {
    len.div_ceil(BLOCK) * HASH as u64
}

fn checksum(entry: &Entry, hashes: &[u8]) -> ring::digest::Digest {
    let mut context = Context::new(&SHA256);
    context.update(entry.sha256.as_bytes());
    context.update(&entry.length_bytes.to_le_bytes());
    context.update(&BLOCK.to_le_bytes());
    context.update(hashes);
    context.finish()
}

impl Catalog {
    // Old profiles have no map. Invalid cache data always takes the complete
    // verification path, never the unchecked file path.
    fn saved_map(&self, item: Uuid, entry: &Entry) -> Option<Vec<u8>> {
        let len = map_size(entry.length_bytes);
        if len > MAX_MAP {
            return None;
        }
        let (hashes,check):(Vec<u8>,Vec<u8>)=self.database.lock().unwrap().query_row(
            "SELECT hashes,checksum FROM audio_blocks WHERE item=? AND resource=? AND sha=? AND length(hashes)=? AND length(checksum)=32",
            params![item.to_string(),entry.resource_id.to_string(),entry.sha256,len as i64],
            |r|Ok((r.get(0)?,r.get(1)?))).optional().ok()??;
        (checksum(entry, &hashes).as_ref() == check).then_some(hashes)
    }

    fn scan(
        &self,
        item: Uuid,
        file: &mut File,
        entry: &Entry,
        check: impl Fn() -> Result<()>,
    ) -> Result<Vec<u8>> {
        let index = map_size(entry.length_bytes) <= MAX_MAP;
        let mut hashes = Vec::new();
        let mut whole = Context::new(&SHA256);
        let mut buffer = vec![0u8; BLOCK as usize];
        let mut left = entry.length_bytes;
        while left > 0 {
            check()?;
            let slice = &mut buffer[..left.min(BLOCK) as usize];
            file.read_exact(slice).map_err(|_| DISK)?;
            whole.update(slice);
            if index {
                hashes.extend_from_slice(digest(&SHA256, slice).as_ref());
            }
            left -= slice.len() as u64;
        }
        let actual: String = whole
            .finish()
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if entry.sha256 != actual || file.metadata().map_err(|_| DISK)?.len() != entry.length_bytes
        {
            return Err(CORRUPT);
        }
        check()?;
        if index {
            let _=self.database.lock().unwrap().execute(
                "INSERT OR REPLACE INTO audio_blocks(item,resource,sha,hashes,checksum) VALUES(?,?,?,?,?)",
                params![item.to_string(),entry.resource_id.to_string(),entry.sha256,hashes,checksum(entry,&hashes).as_ref()]);
        }
        Ok(hashes)
    }

    pub(super) fn verify_download(
        &self,
        item: Uuid,
        path: &Path,
        entry: &Entry,
        check: impl Fn() -> Result<()>,
    ) -> Result<()> {
        self.scan(item, &mut open(path, entry)?, entry, check)?;
        Ok(())
    }

    pub(super) fn source(
        &self,
        item: Uuid,
        path: &Path,
        entry: &Entry,
        check: impl Fn() -> Result<()>,
        fail: impl Fn() + Send + Sync + 'static,
    ) -> Result<Box<dyn MediaSource>> {
        let mut file = open(path, entry)?;
        let hashes = match self.saved_map(item, entry) {
            Some(v) => v,
            None => self.scan(item, &mut file, entry, &check)?,
        };
        check()?;
        // Very large tracks retain the previous full verification policy.
        if hashes.is_empty() {
            file.rewind().map_err(|_| DISK)?;
            return Ok(Box::new(file));
        }
        let catalog = self.clone();
        Ok(Box::new(Checked {
            file,
            hashes,
            len: entry.length_bytes,
            pos: 0,
            offset: None,
            data: Vec::new(),
            fail: Box::new(move || {
                let _ = catalog.step(item, READY, FAILED, CORRUPT);
                fail();
            }),
        }))
    }
}
struct Checked {
    file: File,
    hashes: Vec<u8>,
    len: u64,
    pos: u64,
    offset: Option<u64>,
    data: Vec<u8>,
    fail: Box<dyn Fn() + Send + Sync>,
}
impl MediaSource for Checked {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}
impl Seek for Checked {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        self.pos = match from {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::End(delta) => self.len.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.pos.checked_add_signed(delta),
        }
        .ok_or_else(|| io::Error::other(CORRUPT))?;
        Ok(self.pos)
    }
}
impl Read for Checked {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len || buf.is_empty() {
            return Ok(0);
        }
        let block = self.pos / BLOCK;
        let start = block * BLOCK;
        if self.offset != Some(start) {
            self.offset = None;
            self.data.resize((self.len - start).min(BLOCK) as usize, 0);
            let i = (block as usize) * HASH;
            if self.file.seek(SeekFrom::Start(start)).is_err()
                || self.file.read_exact(&mut self.data).is_err()
                || self.hashes.get(i..i + HASH) != Some(digest(&SHA256, &self.data).as_ref())
            {
                (self.fail)();
                return Err(io::Error::other(CORRUPT));
            }
            self.offset = Some(start);
        }
        let n = (&self.data[(self.pos - start) as usize..]).read(buf)?;
        self.pos += n as u64;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_copy_builds_map_and_never_outputs_a_bad_block() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let item = Uuid::new_v4();
        let data = vec![42u8; BLOCK as usize + 11];
        let entry = Entry {
            resource_id: Uuid::new_v4(),
            track_ids: vec![],
            url: String::new(),
            content_type: String::new(),
            length_bytes: data.len() as u64,
            etag: String::new(),
            sha256: digest(&SHA256, &data)
                .as_ref()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
        };
        {
            let database = Arc::new(std::sync::Mutex::new(
                rusqlite::Connection::open_in_memory().unwrap(),
            ));
            let catalog =
                Catalog::open(database.clone(), &dir, "a".repeat(64), Uuid::new_v4()).unwrap();
            database.lock().unwrap().execute(
                "INSERT INTO downloads(item,version,title,credits,detail,state,queued) VALUES(?,'','','','',4,0)",[item.to_string()]).unwrap();
            let path = dir.join("example.audio");
            fs::write(&path, &data).unwrap();
            let source = || catalog.source(item, &path, &entry, || Ok(()), || {});
            assert!(catalog.saved_map(item, &entry).is_none());
            let mut f = source().unwrap();
            assert_eq!(catalog.saved_map(item, &entry).unwrap().len(), HASH * 2);
            f.seek(SeekFrom::End(-12)).unwrap();
            let mut bytes = [0; 12];
            f.read_exact(&mut bytes).unwrap();
            assert_eq!(bytes, [42; 12]);
            drop(f);
            let mut changed = data;
            changed[BLOCK as usize] = 17;
            fs::write(&path, changed).unwrap();
            let mut f = source().unwrap();
            f.read_exact(&mut bytes).unwrap();
            f.seek(SeekFrom::Start(BLOCK)).unwrap();
            assert!(f.read(&mut bytes).is_err());
            assert_eq!(bytes, [42; 12]);
            database
                .lock()
                .unwrap()
                .execute("UPDATE audio_blocks SET checksum=zeroblob(32)", [])
                .unwrap();
            assert!(catalog.saved_map(item, &entry).is_none());
            assert_eq!(source().err(), Some(CORRUPT));
            database
                .lock()
                .unwrap()
                .execute("DELETE FROM downloads", [])
                .unwrap();
            assert_eq!(
                database
                    .lock()
                    .unwrap()
                    .query_row("SELECT count(*) FROM audio_blocks", [], |r| r
                        .get::<_, i64>(0))
                    .unwrap(),
                0
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
