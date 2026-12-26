//! One background queue per client. Opaque server cursors and cookies stay in Rust.
use crate::{
    album::{self, Detail, Edition},
    audio::{Player, Status},
};
use audnext_site::media::Cover;
use audnext_site::{Books, DEVICE_CONFLICT, Result, Section, Session, Site};
use ring::digest::{SHA256, digest};
use std::sync::Arc;
use std::{
    env,
    fs::{self, File},
    io::{Read, Seek, Write},
    path::PathBuf,
    time::Duration,
};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::Mutex;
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
    items: Vec<(Uuid, Option<Cover>)>,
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
        self.items = books
            .items
            .iter()
            .map(|b| (b.id, b.cover.clone()))
            .collect();
        self.visible = books
            .items
            .iter()
            .filter_map(|book| book.favorite.map(|v| (book.id, v)))
            .collect();
        Ok(())
    }
}

pub(crate) struct Reader {
    sync: Option<crate::progress::Service>,
    rt: Runtime,
    session: Option<Arc<Mutex<Session>>>,
    edition: Option<Edition>,
    player: Option<Player>,
    pages: Pages,
}

impl Reader {
    pub fn new() -> Result<Self> {
        Ok(Self {
            rt: Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .map_err(|_| "无法启动网络服务")?,
            sync: None,
            session: None,
            edition: None,
            player: None,
            pages: Pages::default(),
        })
    }

    pub fn active(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.try_lock().map(|g| g.is_active()).unwrap_or(true))
    }

    pub fn login(&mut self, address: &str, username: &str, password: &str) -> Result<()> {
        if self.active() {
            return Err("请先退出当前账号");
        }
        self.player.take();
        self.sync.take();
        self.edition = None;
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
        let account = Arc::new(Mutex::new(session));
        let dir = directory()?.with_file_name("progress");
        match crate::progress::Service::new(self.rt.handle().clone(), account.clone(), &dir) {
            Ok(service) => self.sync = Some(service),
            Err(e) => {
                if let Ok(s) = Arc::try_unwrap(account) {
                    self.rt.block_on(s.into_inner().logout())?;
                }
                return Err(e);
            }
        }
        self.session = Some(account);
        Ok(())
    }

    pub fn page(&mut self, section: Section, query: &str, index: usize) -> Result<Books> {
        self.edition = None;
        self.stop()?;
        self.pages.items.clear();
        let query = query.trim();
        self.pages.visible.clear();
        if index == 0 {
            self.pages = Pages::default();
        }
        let cursor = self.pages.cursor(section, query, index)?;
        let session = self.session.as_mut().ok_or(SIGN_IN)?;
        let result = self.rt.block_on(async {
            session
                .lock()
                .await
                .books(section, query, cursor, PAGE_SIZE)
                .await
        });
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
        let result = self
            .rt
            .block_on(async { session.lock().await.set_favorite(id, value).await });
        self.pages.visible.clear();
        self.discard_expired();
        result
    }

    pub fn album(&mut self, item: &str) -> Result<(Detail, Option<Vec<u8>>)> {
        self.stop()?;
        self.edition = None;
        let id = Uuid::parse_str(item).map_err(|_| INVALID_PAGE)?;
        if !self.pages.items.iter().any(|(v, _)| *v == id) {
            return Err(INVALID_PAGE);
        }
        let session = self.session.as_ref().ok_or(SIGN_IN)?;
        let result = self.rt.block_on(async {
            let mut s = session.lock().await;
            let album = s.album(id).await?;
            let allowed = s.web_playback();
            let cover = match album.cover.as_ref() {
                Some(c) if Some(c.media_version_id) == album.media_version_id => {
                    s.cover(c, true).await.ok()
                }
                _ => None,
            };
            if !s.is_active() {
                return Err(SIGN_IN);
            }
            Ok((album, allowed, cover))
        });
        self.discard_expired();
        let (album, allowed, cover) = result?;
        let (detail, edition) = album::detail(album, allowed);
        self.edition = edition;
        Ok((detail, cover.and_then(|bytes| album::png(bytes, 480).ok())))
    }

    pub fn thumbnail(&mut self, item: &str) -> Result<Vec<u8>> {
        let id = Uuid::parse_str(item).map_err(|_| INVALID_PAGE)?;
        let cover = self
            .pages
            .items
            .iter()
            .find(|(v, _)| *v == id)
            .and_then(|(_, cover)| cover.as_ref())
            .ok_or("暂无封面")?;
        let session = self.session.as_ref().ok_or(SIGN_IN)?;
        let data = self
            .rt
            .block_on(async { session.lock().await.cover(cover, false).await });
        self.discard_expired();
        album::png(data?, 120)
    }

    pub fn start(&mut self, at: i64, probe: bool) -> Result<()> {
        self.stop()?;
        let edition = self.edition.as_ref().ok_or("请先打开可播放的专辑")?.clone();
        let session = self.session.as_ref().ok_or(SIGN_IN)?.clone();
        let service = self.sync.as_ref().ok_or(SIGN_IN)?;
        let mut log = service.log.clone();
        // The diagnostic sink must never submit progress to a production site.
        if probe {
            log.enabled = self.rt.block_on(async {
                session
                    .lock()
                    .await
                    .identity()
                    .0
                    .starts_with("https://127.0.0.1:")
            });
        }
        if log.enabled {
            service.flush();
        }
        self.player = Some(Player::start(
            self.rt.handle().clone(),
            session,
            edition,
            at,
            probe,
            service.speed(),
            log,
        )?);
        Ok(())
    }
    pub fn set_speed(&mut self, speed: u32) -> Result<()> {
        if !crate::audio::tempo::valid(speed) {
            return Err("倍速须为 0.5 至 3 倍，每档 0.25 倍");
        }
        self.sync.as_ref().ok_or(SIGN_IN)?.set_speed(speed)?;
        if let Some(player) = self.player.as_ref() {
            player.set_speed(speed);
        }
        Ok(())
    }
    pub fn sync_info(&self, global: bool) -> Result<(crate::progress::Info, String)> {
        self.sync.as_ref().ok_or(SIGN_IN)?.info(if global {
            None
        } else {
            self.edition.as_ref().map(|e| e.item)
        })
    }
    pub fn sync_action(&self, choice: i32, proof: u64) -> Result<()> {
        self.sync.as_ref().ok_or(SIGN_IN)?.action(choice, proof)
    }
    pub fn control(&mut self, action: i32, at: i64) -> Result<()> {
        if action == 0 {
            return self.stop();
        }
        self.player
            .as_ref()
            .ok_or("当前没有播放任务")?
            .control(action, at)
    }
    pub fn status(&mut self) -> Result<Status> {
        self.discard_expired();
        if self.session.is_none() {
            return Err(SIGN_IN);
        }
        self.player
            .as_ref()
            .map_or(Ok(Status::default()), Player::status)
    }
    fn stop(&mut self) -> Result<()> {
        if let Some(player) = self.player.take() {
            let result = player.stop();
            if let Some(service) = &self.sync {
                service.flush();
            }
            result
        } else {
            Ok(())
        }
    }

    fn discard_expired(&mut self) {
        if !self.active() {
            self.player.take();
            self.sync.take();
            self.edition = None;
            self.session = None;
            self.pages = Pages::default();
        }
    }

    pub fn logout(&mut self) -> Result<()> {
        let stopped = self.stop();
        self.sync.take();
        self.pages = Pages::default();
        self.edition = None;
        if let Some(session) = self.session.take() {
            let session = Arc::try_unwrap(session)
                .map_err(|_| "播放仍在结束")?
                .into_inner();
            self.rt.block_on(session.logout())?;
        }
        stopped
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.stop();
        self.sync.take();
        if let Some(session) = self
            .session
            .take()
            .and_then(|s| Arc::try_unwrap(s).ok())
            .map(Mutex::into_inner)
        {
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
