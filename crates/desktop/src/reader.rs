//! One background queue per client. Opaque server cursors and cookies stay in Rust.
use audnext_site::{Books, DEVICE_CONFLICT, Result, Section, Session, Site};
use ring::digest::{SHA256, digest};
use std::{
    env,
    fs::{self, File},
    io::{Read, Seek, Write},
    path::PathBuf,
    time::Duration,
};
use tokio::runtime::{Builder, Runtime};
use uuid::Uuid;

const STORAGE: &str = "无法访问本机设备记录，请检查存储权限";
const SIGN_IN: &str = "请先登录站点";
const INVALID_PAGE: &str = "分页已变化，请刷新书架";
const PAGE_SIZE: usize = 50;

fn directory() -> Result<PathBuf> {
    #[cfg(target_os = "windows")]
    let base = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base = env::var_os("HOME").map(|v| PathBuf::from(v).join("Library/Application Support"));
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let base = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|v| PathBuf::from(v).join(".local/share")));
    Ok(base
        .filter(|v| v.is_absolute())
        .ok_or(STORAGE)?
        .join("Audnext/Desktop/devices"))
}

fn device_key(origin: &str, name: &str) -> String {
    let key = format!("{}\n{}", origin, name.trim().to_lowercase());
    digest(&SHA256, key.as_bytes())
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

// A device registration survives sign-out. Its UUID is not a session token.
// Lock only this account's file while registering, including across processes.
struct DeviceFile(File);
impl DeviceFile {
    fn open(origin: &str, name: &str) -> Result<Self> {
        let dir = directory()?;
        fs::create_dir_all(&dir).map_err(|_| STORAGE)?;
        let mut options = File::options();
        options.create(true).truncate(false).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options
            .open(dir.join(device_key(origin, name)))
            .map_err(|_| STORAGE)?;
        file.try_lock()
            .map_err(|_| "本机正在登录该账号，请稍后重试")?;
        Ok(Self(file))
    }

    fn id(&mut self) -> Result<Option<Uuid>> {
        match self.0.metadata().map_err(|_| STORAGE)?.len() {
            0 => Ok(None),
            16 => {
                let mut bytes = [0; 16];
                self.0.read_exact(&mut bytes).map_err(|_| STORAGE)?;
                Ok(Some(Uuid::from_bytes(bytes)))
            }
            _ => Err(STORAGE),
        }
    }

    fn save(&mut self, id: Option<Uuid>) -> Result<()> {
        self.0.rewind().map_err(|_| STORAGE)?;
        self.0.set_len(0).map_err(|_| STORAGE)?;
        if let Some(id) = id {
            self.0.write_all(id.as_bytes()).map_err(|_| STORAGE)?;
        }
        self.0.sync_data().map_err(|_| STORAGE)
    }
}

#[derive(Default)]
struct Pages {
    scope: Option<(Section, String)>,
    cursors: Vec<String>,
    visible: Vec<(Uuid, bool)>,
}

impl Pages {
    fn cursor(&self, section: Section, query: &str, index: usize) -> Result<Option<&str>> {
        if index == 0 {
            return Ok(None);
        }
        if !self
            .scope
            .as_ref()
            .is_some_and(|(s, q)| *s == section && q == query)
        {
            return Err(INVALID_PAGE);
        }
        self.cursors
            .get(index - 1)
            .map(|token| Some(token.as_str()))
            .ok_or(INVALID_PAGE)
    }

    fn loaded(&mut self, section: Section, query: &str, index: usize, books: &Books) -> Result<()> {
        self.cursors.truncate(index);
        if let Some(next) = &books.next {
            if self.cursors.contains(next) {
                return Err(INVALID_PAGE);
            }
            self.cursors.push(next.clone());
        }
        self.scope = Some((section, query.into()));
        self.visible = books
            .items
            .iter()
            .filter_map(|book| book.favorite.map(|v| (book.id, v)))
            .collect();
        Ok(())
    }
}

pub(crate) struct Reader {
    rt: Runtime,
    session: Option<Session>,
    pages: Pages,
}

impl Reader {
    pub fn new() -> Result<Self> {
        Ok(Self {
            rt: Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "无法启动网络服务")?,
            session: None,
            pages: Pages::default(),
        })
    }

    pub fn active(&self) -> bool {
        self.session.as_ref().is_some_and(Session::is_active)
    }

    pub fn login(&mut self, address: &str, username: &str, password: &str) -> Result<()> {
        if self.active() {
            return Err("请先退出当前账号");
        }
        self.session = None;
        self.pages = Pages::default();
        let site = self.rt.block_on(Site::connect(address.trim()))?;
        let mut storage = DeviceFile::open(site.origin(), username)?;
        let saved = storage.id()?;
        let session = match self.rt.block_on(site.login(username, password, saved)) {
            Err(DEVICE_CONFLICT) if saved.is_some() => {
                storage.save(None)?;
                return Err(DEVICE_CONFLICT);
            }
            result => result?,
        };
        if saved.is_none()
            && let Err(error) = storage.save(Some(session.device_id()))
        {
            self.rt.block_on(session.logout())?;
            return Err(error);
        }
        self.session = Some(session);
        Ok(())
    }

    pub fn page(&mut self, section: Section, query: &str, index: usize) -> Result<Books> {
        let query = query.trim();
        self.pages.visible.clear();
        if index == 0 {
            self.pages = Pages::default();
        }
        let cursor = self.pages.cursor(section, query, index)?;
        let session = self.session.as_mut().ok_or(SIGN_IN)?;
        let result = self
            .rt
            .block_on(session.books(section, query, cursor, PAGE_SIZE));
        self.discard_expired();
        let books = result?;
        self.pages.loaded(section, query, index, &books)?;
        Ok(books)
    }

    pub fn favorite(&mut self, item: &str, value: bool) -> Result<()> {
        let id = Uuid::parse_str(item).map_err(|_| INVALID_PAGE)?;
        if !self.pages.visible.contains(&(id, !value)) {
            return Err(INVALID_PAGE);
        }
        let session = self.session.as_mut().ok_or(SIGN_IN)?;
        let result = self.rt.block_on(session.set_favorite(id, value));
        self.pages.visible.clear();
        self.discard_expired();
        result
    }

    fn discard_expired(&mut self) {
        if !self.active() {
            self.session = None;
            self.pages = Pages::default();
        }
    }

    pub fn logout(&mut self) -> Result<()> {
        self.pages = Pages::default();
        if let Some(session) = self.session.take() {
            self.rt.block_on(session.logout())?;
        }
        Ok(())
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(session) = self.session.take() {
            self.rt.block_on(async {
                let _ = tokio::time::timeout(Duration::from_secs(3), session.logout()).await;
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registration_is_scoped_and_contains_no_plaintext_name() {
        let key = device_key("https://one.example", " Reader ");
        assert_eq!(key, device_key("https://one.example", "reader"));
        assert_ne!(key, device_key("https://two.example", "reader"));
        assert_ne!(key, device_key("https://one.example", "reader2"));
        assert_eq!(key.len(), 64);
        assert!(!key.contains("reader"));
    }

    #[test]
    fn cursors_belong_to_their_section_and_query() {
        let mut pages = Pages::default();
        let books = Books {
            items: vec![],
            next: Some("opaque+/=".into()),
        };
        pages.loaded(Section::Catalog, "森林", 0, &books).unwrap();
        assert_eq!(
            pages.cursor(Section::Catalog, "森林", 1),
            Ok(Some("opaque+/="))
        );
        assert!(pages.cursor(Section::Shelf, "森林", 1).is_err());
        assert!(pages.cursor(Section::Catalog, "林舟", 1).is_err());
        assert!(pages.cursor(Section::Catalog, "森林", 2).is_err());
        assert!(pages.loaded(Section::Catalog, "森林", 1, &books).is_err());
        pages
            .loaded(
                Section::Shelf,
                "",
                0,
                &Books {
                    items: vec![],
                    next: None,
                },
            )
            .unwrap();
        assert!(pages.cursor(Section::Catalog, "森林", 1).is_err());
    }
}
