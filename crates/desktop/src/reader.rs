//! One background queue per client. Opaque server cursors and cookies stay in Rust.
mod about;
mod access;
mod account;
pub(crate) mod appearance;
mod artwork;
mod audio_settings;
pub(crate) mod avatar;
mod batch;
mod bookmarks;
mod browse;
mod collections;
mod detail;
mod discovery;
mod export;
mod feedback;
mod home;
mod inbox;
mod journal;
mod library;
mod membership;
mod mini;
mod navigation;
mod notebook;
mod now_tools;
mod panels;
mod pending;
mod preferences;
mod presence;
pub(crate) mod rates;
mod records;
mod search;
pub(crate) mod sequence;
mod signin;
mod subtitles;
mod sync_center;
mod transfers;
use crate::{
    album::{self, Detail, Edition},
    audio::{Input, Player, Status},
    downloads::{self, Manager, Selected},
    skip,
    vault::Vault,
};
use audnext_site::media::{Cover, MediaReader};
use audnext_site::{
    Books, Contributor, DEVICE_CONFLICT, LoginStore, Result, Section, Session, Site,
};
use ring::digest::{SHA256, digest};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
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
const SUPERSEDED: &str = "已取消上次查询";

// This one-shot token is the only object shared with the UI thread. The
// reader and all borrowed response data remain on the owning queue.
#[derive(Default)]
pub(crate) struct PageRequest(AtomicBool);
impl PageRequest {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn check(&self) -> Result<()> {
        if self.0.load(Ordering::Acquire) {
            Err(SUPERSEDED)
        } else {
            Ok(())
        }
    }
}

pub(crate) fn directory() -> Result<PathBuf> {
    #[cfg(target_os = "windows")]
    let base = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base = {
        // Keep HOME intact during native keychain tests. Only the app data
        // directory is replaced, so Security.framework sees the login keychain.
        let isolated = env::var_os("AUDNEXT_SMOKE_PORT").is_some()
            && env::args_os().any(|v| {
                matches!(
                    v.to_str(),
                    Some(
                        "--remember-smoke"
                            | "--restore-smoke"
                            | "--cleared-smoke"
                            | "--update-smoke"
                    )
                )
            });
        let home = if isolated {
            env::var_os("AUDNEXT_FIXTURE_HOME")
        } else {
            env::var_os("HOME")
        };
        home.map(|v| PathBuf::from(v).join("Library/Application Support"))
    };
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

#[derive(Clone)]
enum Thumbnail {
    Jacket(Cover),
    Portrait(Uuid),
}

#[derive(Default)]
struct Pages {
    local: Vec<downloads::LocalCard>,
    index: usize,
    scope: Option<(Section, String)>,
    cursors: Vec<String>,
    visible: Vec<(Uuid, bool)>,
    items: Vec<(Uuid, Option<Thumbnail>)>,
    first_row: Vec<Uuid>,
    playable: Vec<Uuid>,
    link: Option<audnext_site::share::BookLink>,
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
        self.index = index;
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
            .map(|b| {
                (
                    b.id,
                    b.portrait
                        .map(Thumbnail::Portrait)
                        .or_else(|| b.cover.clone().map(Thumbnail::Jacket)),
                )
            })
            .collect();
        self.playable = books
            .items
            .iter()
            .filter(|book| book.quick_play)
            .map(|book| book.id)
            .collect();
        self.first_row.clear();
        if section == Section::Home {
            // The first item is featured. The next visible covers come from
            // the new arrivals tab, even when the API lists series first.
            use audnext_site::HomeGroup;
            let rest = books.items.iter().skip(1);
            let active = if rest.clone().any(|b| b.home_group == HomeGroup::New) {
                HomeGroup::New
            } else {
                rest.clone()
                    .find(|b| b.home_group != HomeGroup::Listening)
                    .map(|b| b.home_group)
                    .unwrap_or_default()
            };
            self.first_row.extend(
                books
                    .items
                    .iter()
                    .take(1)
                    .chain(rest.filter(|b| b.home_group == active))
                    .take(5)
                    .filter(|b| b.cover.is_some())
                    .map(|b| b.id),
            );
        }
        self.visible = books
            .items
            .iter()
            .filter_map(|book| book.favorite.map(|v| (book.id, v)))
            .collect();
        Ok(())
    }
}

pub(crate) struct Reader {
    downloads: Option<Manager>,
    selected: Option<Selected>,
    playing: Option<Selected>,
    extras: Vec<detail::Extras>,
    detail_dirty: bool,
    pub jacket_revision: u64,
    pins: Option<(u64, Vec<i64>)>,
    offline: bool,
    loopback: bool,
    sync: Option<crate::progress::Service>,
    rt: Runtime,
    session: Option<Arc<Mutex<Session>>>,
    edition: Option<Edition>,
    player: Option<Player>,
    sessions: crate::audio::Sessions,
    pages: Pages,
    browse: browse::Browse,
    artwork: Option<artwork::Cache>,
    thumbnails: artwork::Thumbnails,
    sequence: sequence::Sequence,
    picker: Option<collections::Picker>,
    list_view: collections::ListView,
    navigation: navigation::Navigation,
    discovery: discovery::Discover,
    timer_defaults: (bool, u32),
    timer_options: appearance::TimerOptions,
    prefs: preferences::Preferences,
    display: appearance::Display,
    mini: u32,
    rates: rates::Rates,
    avatar: avatar::Avatar,
    identity: avatar::Identity,
    badge: Option<inbox::Badge>,
    presence: presence::Reporter,
    offers: membership::Offers,
    review: Option<crate::notes::Comparison>,
    records: Option<records::Records>,
    notebook: Option<notebook::Notebook>,
    mark_scope: Option<bookmarks::Scope>,
    batch: Option<batch::Batch>,
    sync_view: sync_center::View,
    export: Option<export::Pending>,
    captions: Option<crate::captions::Document>,
    attempt: Option<signin::Attempt>,
    access: Option<access::Access>,
    sound: crate::audio::sound::Sound,
    mixer: crate::audio::output::Volume,
    output: String,
    pub media_public: bool,
    pub supports_tracks: bool,
    pub web_playback: bool,
}

impl Reader {
    pub fn new() -> Result<Self> {
        Ok(Self {
            downloads: None,
            selected: None,
            playing: None,
            extras: Vec::new(),
            detail_dirty: false,
            jacket_revision: 0,
            pins: None,
            offline: false,
            loopback: false,
            rt: Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .map_err(|_| "无法启动网络服务")?,
            sync: None,
            session: None,
            edition: None,
            player: None,
            sessions: Default::default(),
            pages: Pages::default(),
            browse: browse::Browse::default(),
            artwork: None,
            thumbnails: Default::default(),
            sequence: Default::default(),
            picker: None,
            list_view: Default::default(),
            navigation: Default::default(),
            discovery: Default::default(),
            timer_defaults: (false, 0),
            timer_options: Default::default(),
            prefs: Default::default(),
            display: Default::default(),
            mini: mini::DEFAULT,
            rates: Default::default(),
            avatar: Default::default(),
            identity: Default::default(),
            badge: None,
            presence: Default::default(),
            offers: Default::default(),
            review: None,
            records: None,
            notebook: None,
            mark_scope: None,
            batch: None,
            sync_view: Default::default(),
            export: None,
            captions: None,
            attempt: None,
            access: None,
            sound: Default::default(),
            mixer: Default::default(),
            output: String::new(),
            media_public: false,
            supports_tracks: false,
            web_playback: false,
        })
    }

    fn online<T>(&mut self, op: impl AsyncFnOnce(&mut Session) -> Result<T>) -> Result<T> {
        self.discard_expired();
        let session = self
            .session
            .as_ref()
            .ok_or("请联网并登录站点后再使用此功能")?;
        let (result, recent, tracks, playback, live) = self.rt.block_on(async {
            let mut s = session.lock().await;
            let result = op(&mut s).await;
            (
                result,
                s.rules().recent_item_sort,
                s.rules().track_favorites,
                s.web_playback(),
                s.is_active(),
            )
        });
        // A worker may already be waiting for the lock. Preserve the result
        // observed under that lock when a command invalidated the session.
        if !live {
            self.session = None;
        }
        self.browse.recent = recent;
        if let Err(error) = &result {
            self.invalidate_denied(error);
        }
        self.supports_tracks = tracks;
        self.web_playback = playback;
        self.discard_expired();
        result
    }

    fn invalidate_denied(&mut self, error: &str) {
        if audnext_site::download::denied(error) {
            self.browse.clear_pages();
            self.browse.forget_paths();
            if error != audnext_site::sync::MISSING {
                self.thumbnails.reset();
            }
        }
    }

    fn preference(&self, name: &str) -> Result<String> {
        use rusqlite::OptionalExtension;
        let conn = self.sync.as_ref().ok_or(SIGN_IN)?.database();
        let value = conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT value FROM desktop_preferences WHERE name=?",
                [name],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| STORAGE)?;
        Ok(value.unwrap_or_default())
    }
    fn prefer(&self, name: &str, value: &str) -> Result<()> {
        let conn = self.sync.as_ref().ok_or(SIGN_IN)?.database();
        conn.lock().unwrap().execute("INSERT INTO desktop_preferences(name,value) VALUES (?,?) ON CONFLICT(name) DO UPDATE SET value=excluded.value",[name,value]).map_err(|_|STORAGE)?;
        Ok(())
    }
    pub fn active(&self) -> bool {
        self.offline
            || self
                .session
                .as_ref()
                .is_some_and(|s| s.try_lock().map(|g| g.is_active()).unwrap_or(true))
    }

    pub fn login(
        &mut self,
        address: &str,
        username: &str,
        password: &str,
        remember: bool,
        recent: bool,
        network: u64,
    ) -> Result<()> {
        let step = self.begin_login(address, username, password, remember, recent, network)?;
        self.cancel_login();
        match step {
            1 => Ok(()),
            2 => Err(audnext_site::verification::TELEGRAM),
            _ => Err(audnext_site::verification::CAPTCHA),
        }
    }

    pub fn restore(&mut self) -> Result<Option<String>> {
        if self.active() {
            return Err("请先退出当前账号");
        }
        self.discard_expired();
        let Some(vault) = Vault::open(false)? else {
            return Ok(None);
        };
        let session = self.rt.block_on(Session::restore(vault))?;
        let origin = session.identity().0.to_owned();
        self.attach(session, true)?;
        Ok(Some(origin))
    }

    pub fn forget(&self) -> Result<()> {
        if self.active() {
            return Err("请先退出当前账号");
        }
        if let Some(vault) = Vault::open(false)? {
            vault.clear()?;
        }
        Ok(())
    }

    fn attach(&mut self, session: Session, restored: bool) -> Result<()> {
        self.loopback = session.identity().0.starts_with("https://127.0.0.1:");
        self.supports_tracks = session.rules().track_favorites;
        self.web_playback = session.web_playback();
        self.browse.modern = session.rules().name.is_some();
        self.browse.recent = session.rules().recent_item_sort;
        self.browse.remember_home = session.remembered();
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
        let (key, device) = self.rt.block_on(async {
            let session = account.lock().await;
            let (origin, user, device) = session.identity();
            (downloads::owner(origin, user, device), device)
        });
        let start = || -> Result<Manager> {
            let catalog = downloads::Catalog::open(
                self.sync.as_ref().ok_or(STORAGE)?.database(),
                &directory()?.with_file_name("offline"),
                key,
                device,
            )?;
            let manager = Manager::new(catalog, Some((self.rt.handle().clone(), account.clone())))?;
            manager.catalog.activate(self.loopback)?;
            Ok(manager)
        };
        let result = start();
        self.session = Some(account);
        match result {
            Ok(manager) => {
                self.downloads = Some(manager);
                self.load_preferences();
                self.load_artwork();
                if !restored && let Some(c) = &self.artwork {
                    let _ = c.clear_home();
                }
                self.load_library();
                if !self.active() {
                    return Err(SIGN_IN);
                }
                Ok(())
            }
            Err(e) => {
                let _ = self.logout();
                Err(e)
            }
        }
    }

    pub fn open_offline(&mut self) -> Result<()> {
        if self.active() {
            return Err("请先退出当前账号");
        }
        self.discard_expired();
        let root = directory()?.with_file_name("offline");
        let (key, device, loopback) = downloads::active(&root)?;
        let service =
            crate::progress::Service::offline(&directory()?.with_file_name("progress"), &key)?;
        let catalog = downloads::Catalog::open(service.database(), &root, key, device)?;
        if catalog.count()? == 0 {
            return Err("本机暂无下载，请登录后在专辑页下载");
        }
        self.sync = Some(service);
        self.downloads = Some(Manager::new(catalog, None)?);
        self.offline = true;
        self.load_preferences();
        self.load_artwork();
        self.loopback = loopback;
        Ok(())
    }

    pub fn download_state(&mut self) -> Result<downloads::Snapshot> {
        self.discard_expired();
        self.downloads
            .as_ref()
            .ok_or(SIGN_IN)?
            .status(self.selected.as_ref())
    }

    pub fn can_stream(&self) -> bool {
        self.active()
            && !self.offline
            && self.edition.is_some()
            && self.selected.as_ref().is_some_and(|s| s.online_detail)
    }
    pub fn delivery(&self) -> crate::audio::Delivery {
        self.player
            .as_ref()
            .map(Player::delivery)
            .unwrap_or_default()
    }
    pub fn download_action(&mut self, action: i32) -> Result<()> {
        self.discard_expired();
        if action == 3
            && self
                .playing
                .as_ref()
                .zip(self.selected.as_ref())
                .is_some_and(|(p, s)| {
                    (p.local || self.substituted()) && p.album.item_id == s.album.item_id
                })
        {
            self.stop()?;
        }
        if action == 5 {
            if !self.can_stream() {
                return Err("请从在线书库打开本书后选择在线播放");
            }
            self.selected.as_mut().ok_or(INVALID_PAGE)?.local = false;
            return Ok(());
        }
        let selected = self.selected.as_mut().ok_or(INVALID_PAGE)?;
        let downloads = self.downloads.as_ref().ok_or(SIGN_IN)?;
        if action == 4 {
            let status = downloads.status(Some(selected))?.status;
            if status.state != downloads::READY || status.allowed == 0 || selected.local {
                return Err("当前专辑版本没有可播放的本机下载");
            }
            selected.local = true;
            return Ok(());
        }
        if action == 6 {
            let item = selected.album.item_id;
            if !selected.allowed
                || self
                    .playing
                    .as_ref()
                    .is_some_and(|p| p.album.item_id == item)
            {
                return Err("请先停止播放，再更新离线许可");
            }
            let version = selected.album.media_version_id.ok_or(INVALID_PAGE)?;
            let changed = downloads.edit("transfers.renew", item, version);
            self.discard_expired();
            return changed;
        }
        downloads.action(selected, action)?;
        if action == 3 && selected.local {
            self.edition = None;
            self.selected = None;
        }
        Ok(())
    }

    pub fn local_card(&self, index: usize) -> downloads::LocalCard {
        self.pages.local.get(index).copied().unwrap_or_default()
    }

    fn read_page<T>(
        &mut self,
        request: &PageRequest,
        op: impl AsyncFnOnce(MediaReader<'_>) -> Result<T>,
    ) -> Result<T> {
        let session = self.session.as_ref().ok_or(SIGN_IN)?;
        let check = || request.check();
        let result = self
            .rt
            .block_on(op(MediaReader::interruptible(session, &check)));
        self.discard_expired();
        if let Err(e) = &result {
            self.invalidate_denied(e);
        } else if !self.active() {
            return Err(SIGN_IN);
        } else {
            request.check()?;
        }
        result
    }

    pub fn page(
        &mut self,
        section: Section,
        query: &str,
        index: usize,
        options: u32,
        request: &PageRequest,
    ) -> Result<Books> {
        self.load_page(section, query, index, options, None, request)
    }

    fn load_page(
        &mut self,
        section: Section,
        query: &str,
        index: usize,
        options: u32,
        contributor: Option<Contributor>,
        request: &PageRequest,
    ) -> Result<Books> {
        self.discard_expired();
        request.check()?;
        if section != Section::Home || index != 0 {
            self.browse.cancel_feed();
        }
        self.edition = None;
        self.selected = None;
        self.retain_extras();
        self.detail_dirty = false;
        // Only the second half of this very same home request is eligible.
        let merging =
            section == Section::Home && index == 0 && options & 8 == 0 && self.home_status() == 2;
        if !merging {
            self.thumbnails.reset();
        }
        self.pages.items.clear();
        self.pages.playable.clear();
        self.pages.local.clear();
        self.browse.token = 0;
        self.captions = None;
        let query = query.trim();
        self.pages.visible.clear();
        if index == 0 {
            self.browse.leave_page(&mut self.pages);
            self.pages = Pages::default();
        }
        if section == Section::Downloads {
            self.browse.contributor = None;
            let filter = options & 7;
            let order = if options & 64 != 0 && index == 0 {
                let order = if options & 128 != 0 {
                    4
                } else {
                    (options >> 4) & 3
                };
                self.prefer("downloads.order", &order.to_string())?;
                order
            } else {
                self.preference("downloads.order")?
                    .parse::<u32>()
                    .unwrap_or(0)
                    .min(4)
            };
            let view = filter | (order << 4);
            let manager = self.downloads.as_ref().ok_or(SIGN_IN)?;
            let (books, cards) = manager.books(query, index, PAGE_SIZE, view)?;
            request.check()?;
            self.pages.local = cards;
            self.browse.options = view;
            self.pages.loaded(section, query, index, &books)?;
            if options & search::SUBMIT != 0 {
                self.remember_query();
            }
            return Ok(books);
        }
        if self.offline {
            return Err("离线模式只能查看本机下载");
        }
        if query.contains("://") {
            self.browse.contributor = None;
            self.browse.options = 0;
            if section != Section::Catalog || index != 0 {
                return Err(INVALID_PAGE);
            }
            let link =
                self.online(async |s| audnext_site::share::BookLink::parse(query, s.identity().0))?;
            let (link, book) = self.read_page(request, async |s| {
                let a = s.album(link.item).await?;
                let subtitle = match link.target(a.media_version_id, a.duration_ms.unwrap_or(0)) {
                    Ok(Some(ms)) => format!(
                        "分享位置  ·  {}  ·  打开专辑后可选择播放",
                        library::clock(ms)
                    ),
                    Ok(None) => "分享的专辑  ·  打开查看详情".into(),
                    Err(e) => e.into(),
                };
                Ok((
                    link,
                    audnext_site::Book {
                        home_group: Default::default(),
                        portrait: None,
                        byline: None,
                        completed: false,
                        duration_ms: a.duration_ms.and_then(|ms| ms.try_into().ok()),
                        id: a.item_id,
                        title: a.title,
                        subtitle,
                        favorite: a.favorite,
                        completion_revision: None,
                        resume: None,
                        quick_play: false,
                        cover: a.cover,
                    },
                ))
            })?;
            let books = Books {
                items: vec![book],
                numbers: None,
                next: None,
            };
            self.pages.loaded(section, "", index, &books)?;
            self.pages.link = Some(link);
            return Ok(books);
        }
        let page = self.fetch(section, query, index, options, contributor, request);
        if page.is_err() {
            self.thumbnails.reset();
        }
        if (section == Section::Catalog || options & search::RETURN != 0)
            && index > 0
            && (matches!(page, Err(audnext_site::BAD_QUERY))
                || page.as_ref().is_ok_and(|v| v.items.is_empty()))
        {
            // The anchor may have been removed or changed on the site.
            return self.load_page(
                section,
                query,
                0,
                (options & !(64 | search::RETURN)) | 8,
                contributor,
                request,
            );
        }
        let books = match page {
            Ok(page) => page,
            Err(SUPERSEDED) => return Err(SUPERSEDED),
            Err(reason) => {
                self.browse.clear_pages();
                if !audnext_site::download::unavailable(reason)
                    && let Some(c) = &self.artwork
                {
                    let _ = c.clear_home();
                }
                if self.active()
                    && self.browse.selected.is_some()
                    && matches!(
                        section,
                        Section::Home | Section::Listening | Section::Catalog
                    )
                    && matches!(reason, audnext_site::sync::MISSING | "站点拒绝访问")
                {
                    self.change_library(None)?;
                    return Err("所选书库已不可用，已切回全部书库，请刷新");
                }
                return Err(reason);
            }
        };
        request.check()?;
        self.pages.loaded(section, query, index, &books)?;
        if merging {
            // grid_layout is scoped to the installed page.
            self.thumbnails.merge_home(&books, self.grid_layout());
        }
        if options & search::SUBMIT != 0 {
            self.remember_query();
        }
        Ok(books)
    }

    pub fn page_token(&self) -> u64 {
        self.browse.token
    }
    pub fn people_scope(&self) -> u32 {
        self.browse.options & search::PEOPLE
    }
    pub fn loaded_index(&self) -> u32 {
        self.pages.index as u32
    }
    pub fn catalog_order(&self) -> u32 {
        if matches!(self.pages.scope, Some((Section::Downloads, _))) {
            (self.browse.options >> 4) & 7
        } else {
            self.browse.options & 20
        }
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
        self.browse.clear_pages();
        // Saving a book never changes catalog membership or sort order.
        // Keep this exact page usable only after the server confirms the
        // intended mutation. A second stale click still fails the old-value
        // check above. Shelf membership changes must reload the list.
        if result.is_ok() && matches!(self.pages.scope, Some((Section::Catalog, _))) {
            for (item, saved) in &mut self.pages.visible {
                if *item == id {
                    *saved = value;
                }
            }
        } else {
            self.pages.visible.clear();
        }
        self.discard_expired();
        result
    }

    pub fn album(&mut self, item: &str) -> Result<(Detail, Option<Vec<u8>>)> {
        let result = self.open_detail(item, false);
        self.thumbnails.reset();
        result
    }

    /// Start a visible row without navigating away. Do not interrupt the
    /// previous book if validation fails, or cancel this page's thumbnails.
    pub fn play_shelf(&mut self, item: &str, probe: bool) -> Result<(Detail, Option<Vec<u8>>)> {
        self.discard_expired();
        let id = Uuid::parse_str(item).map_err(|_| INVALID_PAGE)?;
        let local = matches!(self.pages.scope, Some((Section::Downloads, _)));
        if !self.pages.playable.contains(&id)
            || (!local && !self.web_playback)
            || self.selected.is_some()
        {
            return Err(INVALID_PAGE);
        }
        let mut result = self.start_row(item, probe);
        if let Ok((_, art)) = &mut result
            && let Some(current) = &self.selected
        {
            art.clone_from(&current.cover);
        }
        // Return to the same browsing context as Reader::page. The transport
        // owns a separate snapshot and can reopen it at any time.
        self.edition = None;
        self.selected = None;
        result
    }

    fn start_row(&mut self, item: &str, probe: bool) -> Result<(Detail, Option<Vec<u8>>)> {
        let album = self.open_detail(item, true)?;
        if !album.0.unavailable.is_empty() {
            return Err(album.0.unavailable);
        }
        if self.current_selected() {
            match self.status()?.state {
                1 | 2 => return Ok(album),
                3 => {
                    self.control(2, 0)?;
                    return Ok(album);
                }
                _ => (),
            }
        }
        self.start(-1, probe)?;
        Ok(album)
    }

    fn open_detail(&mut self, item: &str, stay: bool) -> Result<(Detail, Option<Vec<u8>>)> {
        self.discard_expired();
        self.edition = None;
        let id = Uuid::parse_str(item).map_err(|_| INVALID_PAGE)?;
        if !stay {
            // Retain the displayed rendering only until the detail confirms
            // or replaces the exact cover. Release all old request slots now.
            self.thumbnails.cancel_pending();
        }
        let panel_selection = !stay && self.discovery.next.take() == Some(id);
        if !panel_selection && !self.pages.items.iter().any(|(v, _)| *v == id) {
            return Err(INVALID_PAGE);
        }
        if !panel_selection {
            if self.people_scope() != 0 {
                return Err(INVALID_PAGE);
            }
            self.remember_query();
        }
        self.selected = None;
        if self.offline
            || (!panel_selection
                && self
                    .pages
                    .scope
                    .as_ref()
                    .is_some_and(|(s, _)| *s == Section::Downloads))
        {
            return self.load_local_album(id, stay);
        }
        let link = self.pages.link.filter(|v| !panel_selection && v.item == id);
        let (mut detail, art) = self.online_album(id)?;
        if let Some(link) = link {
            let version = self
                .selected
                .as_ref()
                .and_then(|v| v.album.media_version_id);
            detail.target = link
                .target(version, detail.duration)
                .map_or(-2, |v| v.unwrap_or(-1));
        }
        Ok((detail, art))
    }
    fn local_album(&mut self, id: Uuid) -> Result<(Detail, Option<Vec<u8>>)> {
        self.load_local_album(id, false)
    }
    fn load_local_album(&mut self, id: Uuid, quick: bool) -> Result<(Detail, Option<Vec<u8>>)> {
        let catalog = &self.downloads.as_ref().ok_or(SIGN_IN)?.catalog;
        let album = catalog.detail(id)?;
        let cover = catalog.artwork(id)?;
        let state = catalog.get(id)?.0.state;
        let (mut detail, edition) = album::detail(album.clone(), true);
        if state != downloads::READY {
            detail.unavailable = if state == downloads::DENIED {
                "下载授权已失效"
            } else if state == downloads::EXPIRED {
                "许可已过期，请联网更新"
            } else {
                "请先完成下载或修复本机文件"
            };
        }
        self.edition = edition;
        if self.edition.is_some() && !self.offline {
            self.local_rule(id, album.media_version_id, quick)?;
        }
        self.selected = Some(Selected {
            album,
            cover: cover.clone(),
            allowed: !self.offline,
            online_detail: false,
            local: true,
        });
        self.label_bookmarks();
        Ok((detail, cover))
    }

    pub fn current_selected(&self) -> bool {
        self.playing
            .as_ref()
            .zip(self.selected.as_ref())
            .is_some_and(|(p, s)| {
                p.album.item_id == s.album.item_id
                    && p.album.media_version_id == s.album.media_version_id
                    && p.local == s.local
            })
    }

    pub fn reopen(&mut self) -> Result<(Detail, Option<Vec<u8>>)> {
        self.poll_extras();
        self.discard_expired();
        self.thumbnails.reset();
        let now = self.playing.as_ref().ok_or("当前没有播放任务")?;
        let (detail, edition) = album::detail(now.album.clone(), true);
        self.edition = edition;
        self.selected = Some(now.clone());
        Ok((detail, now.cover.clone()))
    }

    pub fn thumbnail(&mut self, item: &str) -> Result<Vec<u8>> {
        self.discard_expired();
        let id = Uuid::parse_str(item).map_err(|_| INVALID_PAGE)?;
        if self
            .pages
            .scope
            .as_ref()
            .is_some_and(|(s, _)| *s == Section::Downloads)
        {
            if !self.pages.items.iter().any(|(book, _)| *book == id) {
                return Err(INVALID_PAGE);
            }
            return self
                .downloads
                .as_ref()
                .ok_or(SIGN_IN)?
                .catalog
                .artwork(id)?
                .ok_or("暂无封面");
        }
        let cover = self
            .pages
            .items
            .iter()
            .find(|(v, _)| *v == id)
            .and_then(|(_, cover)| cover.as_ref())
            .ok_or("暂无封面")?;
        let side = if self.grid_layout() { 240 } else { 120 };
        match cover.clone() {
            Thumbnail::Jacket(c) => self.online_cover(id, &c, side),
            Thumbnail::Portrait(person) => {
                let session = self.session.as_ref().ok_or(SIGN_IN)?;
                let data = self.rt.block_on(MediaReader::new(session).portrait(person));
                self.discard_expired();
                if let Err(error) = data {
                    self.invalidate_denied(error);
                    return Err(error);
                }
                if !self.active() {
                    return Err(SIGN_IN);
                }
                album::png(data?, side)
            }
        }
    }

    pub fn start(&mut self, at: i64, probe: bool) -> Result<()> {
        self.start_selection(at, probe, None, None)
    }
    fn start_selection(
        &mut self,
        at: i64,
        probe: bool,
        selection: Option<(i64, i64)>,
        scheduled: Option<crate::audio::assist::Timer>,
    ) -> Result<()> {
        self.discard_expired();
        let edition = self.edition.as_ref().ok_or("请先打开可播放的专辑")?.clone();
        let completion_revision = self.browse.completion_revision(edition.item);
        let timer = scheduled
            .unwrap_or_else(|| self.player.as_ref().map(Player::clock).unwrap_or_default());
        // A rejected detail never interrupts the current book. Once the user
        // actually switches, save the old position and release the session
        // slot. A different book need not wait for the old book's upload.
        self.record_bedtime();
        if scheduled.is_none() && self.sleep().mode != 1 {
            self.prefs.cancel_pending();
        }
        self.stop()?;
        let selected = self.selected.as_ref().ok_or(SIGN_IN)?;
        let service = self.sync.as_ref().ok_or(SIGN_IN)?;
        service.remember_name(selected.album.item_id, &selected.album.title);
        let mut log = service.log.clone();
        log.completion_revision = completion_revision;
        // The diagnostic sink must never submit progress to a production site.
        if probe && !self.loopback {
            log.enabled = false;
        }
        // A restart of the same book may rely on its server position or
        // switch to a downloaded copy. Preserve the receipt barrier there.
        if log.enabled
            && !self.offline
            && self
                .downloads
                .as_ref()
                .ok_or(SIGN_IN)?
                .catalog
                .has_unconfirmed(edition.item)?
        {
            service.flush();
        }
        let source = if selected.local {
            Input::Local(Box::new(
                self.downloads
                    .as_ref()
                    .ok_or(SIGN_IN)?
                    .playable(&selected.album)?,
            ))
        } else {
            let backup = if self.prefs.fallback && selected.allowed {
                self.downloads
                    .as_ref()
                    .and_then(|m| m.standby(&selected.album))
            } else {
                None
            };
            Input::Online(self.session.as_ref().ok_or(SIGN_IN)?.clone(), backup)
        };
        // A local licence check can overlap a rule lookup. Accept an on-time
        // reply before starting, then use the normal future-boundary policy.
        if selected.local {
            self.poll_extras();
        }
        let selected = self.selected.as_ref().ok_or(SIGN_IN)?.clone();
        let rule = self.skip_info()?.rule();
        let speed = self.rates.speed(selected.album.item_id);
        self.player = Some(Player::start(
            self.rt.handle().clone(),
            source,
            edition,
            at,
            probe,
            log,
            crate::audio::Settings {
                sessions: &self.sessions,
                mode: self.prefs.mode,
                auto_finish: self.prefs.auto_finish,
                speed,
                rewind: self.prefs.rewind,
                sound: self.sound,
                volume: self.mixer,
                device: self.output.clone(),
                rule,
                timer,
                selection,
            },
        )?);
        self.browse.clear_cache();
        if self.supports_tracks
            && !self.offline
            && let Some(version) = selected.album.media_version_id
        {
            self.sync
                .as_ref()
                .ok_or(SIGN_IN)?
                .follow_tracks(selected.album.item_id, version);
        }
        self.playing = Some(selected);
        Ok(())
    }

    fn skip_store(&self) -> Result<skip::Store> {
        Ok(skip::Store(self.sync.as_ref().ok_or(SIGN_IN)?.database()))
    }
    fn apply_playing_rule(&self, id: Uuid, store: &skip::Store) -> Result<()> {
        if self.playing.as_ref().is_some_and(|p| p.album.item_id == id)
            && let Some(player) = &self.player
        {
            player.set_rule(store.get(id)?.rule());
        }
        Ok(())
    }
    pub fn skip_info(&self) -> Result<skip::Info> {
        let id = self.edition.as_ref().ok_or(skip::DISABLED)?.item;
        self.skip_store()?.get(id)
    }
    // The dock and mini window must never change which album is open.
    // A rate token already identifies this account and book. The skip rule
    // has the same scope, independent of media version and playback speed.
    fn playing_skip_item(&mut self, token: u64) -> Result<Uuid> {
        if !matches!(self.status()?.state, 1..=3) || token == 0 || token != self.rate(true).token {
            return Err("播放内容已变化，请重新打开片头片尾设置");
        }
        Ok(self.playing.as_ref().ok_or(skip::DISABLED)?.album.item_id)
    }
    pub fn playing_skip(&mut self, token: u64) -> Result<skip::Info> {
        let id = self.playing_skip_item(token)?;
        self.skip_store()?.get(id)
    }
    pub fn set_playing_skip(&mut self, token: u64, rule: audnext_site::skip::Rule) -> Result<()> {
        let id = self.playing_skip_item(token)?;
        self.save_skip(id, rule)
    }
    pub fn set_skip(&mut self, rule: audnext_site::skip::Rule) -> Result<()> {
        self.discard_expired();
        let id = self.edition.as_ref().ok_or(skip::DISABLED)?.item;
        self.save_skip(id, rule)
    }
    fn save_skip(&mut self, id: Uuid, rule: audnext_site::skip::Rule) -> Result<()> {
        self.skip_store()?.queue(id, rule)?;
        if self.playing.as_ref().is_some_and(|p| p.album.item_id == id)
            && let Some(player) = &self.player
        {
            player.set_rule(rule);
        }
        if let Some(service) = &self.sync
            && !self.offline
        {
            service.sync_skip(id);
            self.discard_expired();
            if !self.active() {
                return Err(SIGN_IN);
            }
            self.apply_playing_rule(id, &self.skip_store()?)?;
        }
        if self.skip_store()?.get(id)?.state == 2 {
            return Err(skip::CONFLICT);
        }
        Ok(())
    }
    fn load_preferences(&mut self) {
        self.load_display();
        self.load_mini();
        if let Some(manager) = &self.downloads {
            manager.network.restrict(
                !self
                    .preference("downloads.unmetered")
                    .is_ok_and(|v| v.is_empty() || v == "0"),
            );
        }
        self.load_rates();
        self.prefs =
            preferences::Preferences::load(&self.preference("listening.prefs").unwrap_or_default());
        self.output.clear();
        self.mixer = Default::default();
        let volume = self.preference("volume").unwrap_or_default();
        if let Some((percent, muted)) = volume.split_once(':') {
            self.mixer.percent = percent
                .parse::<u32>()
                .ok()
                .filter(|p| *p <= 100)
                .unwrap_or(100);
            self.mixer.muted = (muted == "1").into();
        }
        let key = self.preference("sound").unwrap_or_default();
        self.sound.choice = crate::audio::sound::PRESETS
            .iter()
            .position(|p| p.0 == key)
            .unwrap_or_default();
        self.sound.fast = self.preference("fast").is_ok_and(|v| v == "1");
        let prefs = self.preference("timer").unwrap_or_default();
        self.timer_defaults = (
            prefs.starts_with("1:"),
            prefs
                .split_once(':')
                .and_then(|(_, v)| v.parse().ok())
                .filter(|n| *n <= 120)
                .unwrap_or_default(),
        );
        self.media_public = self.preference("media_public").is_ok_and(|v| v == "1");
    }
    pub fn sleep(&self) -> crate::audio::assist::Sleep {
        let mut timer = self.player.as_ref().map(Player::timer).unwrap_or_default();
        self.queue_sleep(&mut timer);
        if timer.mode != 1 {
            timer.finish_chapter = i32::from(self.timer_defaults.0);
        }
        if matches!(timer.mode, 0 | 3) {
            timer.fade_seconds = self.timer_defaults.1;
        }
        timer
    }
    pub fn set_sleep(&mut self, mode: i32, value: u32, finish: bool, fade: u32) -> Result<()> {
        self.record_bedtime();
        if !self.schedule_queue(mode, value, fade)? {
            self.player
                .as_ref()
                .ok_or("请先播放专辑")?
                .set_timer(mode, value, finish, fade)?;
            if matches!(mode, 0..=2) {
                self.sequence.cancel_stop();
            }
        }
        self.start_bedtime(mode);
        if mode == 1 && value.is_multiple_of(60) && (60..=21600).contains(&value) {
            self.remember_timer_options(appearance::TimerOptions {
                minutes: value / 60,
                ..self.timer_options
            })?;
        } else if mode == 2 {
            self.remember_timer_options(appearance::TimerOptions {
                chapters: value,
                ..self.timer_options
            })?;
        }
        if matches!(mode, 1 | 2 | 5) {
            if mode != 2 {
                self.timer_defaults.0 = finish;
            }
            self.timer_defaults.1 = fade;
            self.prefer(
                "timer",
                &format!("{}:{fade}", i32::from(self.timer_defaults.0)),
            )?;
        }
        Ok(())
    }
    pub fn chapter(&mut self, at: i64, probe: bool) -> Result<()> {
        let layout = &self.edition.as_ref().ok_or(skip::DISABLED)?.layout;
        let to = crate::audio::assist::chapter_target(layout, self.skip_info()?.rule(), at);
        if self.current_selected() && self.status().is_ok_and(|s| matches!(s.state, 1..=3)) {
            return self.control(3, to);
        }
        self.start(to, probe)
    }
    // The shelf's popover belongs to the transport. A different album may be
    // selected for browsing, so never consult or replace the detail selection.
    pub fn seek_playing_chapter(&mut self, key: &str, index: u32) -> Result<()> {
        if !matches!(self.status()?.state, 1..=3) || self.queue().total != 0 {
            return Err("播放内容已变化，请重新打开目录");
        }
        let book = &self.playing.as_ref().ok_or("当前没有播放任务")?.album;
        let layout = book.timeline.as_ref().ok_or(INVALID_PAGE)?;
        if key != format!("{}/{}", book.item_id, layout.media_version_id) {
            return Err("播放内容已变化，请重新打开目录");
        }
        let at = album::chapters(layout)
            .get(index as usize)
            .ok_or(INVALID_PAGE)?
            .1;
        let rule = self.skip_store()?.get(book.item_id)?.rule();
        let to = crate::audio::assist::chapter_target(layout, rule, at);
        self.control(3, to)
    }

    pub fn sync_info(&self, global: bool) -> Result<(crate::progress::Info, String)> {
        let (mut info, text) = self.sync.as_ref().ok_or(SIGN_IN)?.info(if global {
            None
        } else {
            self.edition.as_ref().map(|e| e.item)
        })?;
        info.speed = self.rate(global).percent;
        Ok((info, text))
    }
    pub fn sync_action(&self, choice: i32, proof: u64) -> Result<()> {
        self.sync.as_ref().ok_or(SIGN_IN)?.action(choice, proof)
    }
    pub fn control(&mut self, action: i32, at: i64) -> Result<()> {
        self.record_bedtime();
        if action == 0 {
            self.prefs.cancel_pending();
            return self.stop();
        }
        if action == 6 {
            self.control(3, at)?;
            return self.control(2, 0);
        }
        if action == 4 || action == 5 {
            if self.step_track(action == 5)? {
                return Ok(());
            }
            let pos = self.status()?.position;
            let book = self.playing.as_ref().ok_or("没有正在收听的专辑")?;
            let layout = book.album.timeline.as_ref().ok_or(INVALID_PAGE)?;
            let offsets = album::chapters(layout)
                .into_iter()
                .map(|v| v.1)
                .collect::<Vec<_>>();
            let idx = offsets.partition_point(|v| *v <= pos);
            let Some(offset) = offsets.get(if action == 4 {
                idx.saturating_sub(2)
            } else {
                idx
            }) else {
                return Ok(());
            };
            let dest = crate::audio::assist::chapter_target(
                layout,
                self.skip_store()?.get(book.album.item_id)?.rule(),
                *offset,
            );
            return self.control(3, dest);
        }
        let player = self.player.as_ref().ok_or("当前没有播放任务")?;
        let selected = player.selected();
        let fired = matches!(action, 2 | 3) && player.timer().mode == 3;
        player.control(action, at)?;
        if fired {
            self.sequence.cancel_stop();
        }
        if action == 3 && selected.is_some_and(|(start, end)| at < start || at >= end) {
            self.sequence.clear();
        }
        Ok(())
    }
    pub fn substituted(&self) -> bool {
        self.player.as_ref().is_some_and(Player::substituted)
    }
    pub fn status(&mut self) -> Result<Status> {
        self.playback_snapshot().map(|(status, _)| status)
    }
    pub fn playback_snapshot(&mut self) -> Result<(Status, u64)> {
        self.poll_extras();
        self.discard_expired();
        if !self.active() {
            return Err(SIGN_IN);
        }
        if self.substituted()
            && let Some(now) = &mut self.playing
            && !now.local
        {
            now.local = true;
            if let Some(selected) = &mut self.selected
                && selected.album.item_id == now.album.item_id
                && selected.album.media_version_id == now.album.media_version_id
            {
                selected.local = true;
            }
        }
        self.record_bedtime();
        // A retry can discover that another device won a revision conflict.
        // Apply that rule to the playing item even if the user left its view.
        if let (Some(service), Some(book), Some(player)) = (&self.sync, &self.playing, &self.player)
            && service.take_skip_update()
            && let Ok(info) = skip::Store(service.database()).get(book.album.item_id)
        {
            player.set_rule(info.rule());
        }
        self.player
            .as_ref()
            .map_or(Ok((Status::default(), 0)), Player::snapshot)
    }
    fn stop(&mut self) -> Result<()> {
        self.jacket_revision = 0;
        self.record_bedtime();
        self.browse.clear_cache();
        self.playing = None;
        self.pins = None;
        self.captions = None;
        self.sequence.clear();
        if let Some(player) = self.player.take() {
            if let Some(service) = &self.sync {
                service.forget_tracks();
            }
            // The decoder persists its final mark and wakes the journal
            // worker before joining. A stop never waits for its HTTP receipt.
            player.stop(&mut self.sessions)?;
        }
        self.retain_extras();
        self.sessions.collect(false)
    }

    fn stop_and_flush(&mut self) -> Result<()> {
        self.browse.cancel_feed();
        self.extras.clear();
        let result = self.stop().and(self.sessions.collect(true));
        if let Some(service) = &self.sync {
            service.flush();
        }
        result
    }

    fn discard_expired(&mut self) {
        if !self.active() {
            self.stop_presence();
            self.extras.clear();
            self.detail_dirty = false;
            self.jacket_revision = 0;
            self.player.take();
            self.sessions = Default::default();
            self.playing = None;
            self.pins = None;
            if let Some(d) = self.downloads.take() {
                let _ = d.catalog.deactivate();
            }
            self.selected = None;
            self.sync.take();
            self.edition = None;
            self.session = None;
            self.browse = Default::default();
            self.clear_artwork();
            self.sequence = Default::default();
            self.prefs = Default::default();
            self.display = Default::default();
            self.mini = mini::DEFAULT;
            self.rates = Default::default();
            self.stop_badge();
            self.identity.close(&self.rt);
            self.avatar = Default::default();
            self.offers = Default::default();
            self.review = None;
            self.records = None;
            self.notebook = None;
            self.mark_scope = None;
            self.batch = None;
            self.sync_view = Default::default();
            self.export = None;
            self.cancel_login();
            self.captions = None;
            self.picker = None;
            self.list_view = Default::default();
            self.navigation = Default::default();
            self.discovery = Default::default();
            self.pages = Pages::default();
        }
    }

    pub fn logout(&mut self) -> Result<()> {
        self.stop_presence();
        self.stop_badge();
        self.identity.close(&self.rt);
        self.thumbnails.close(&self.rt);
        let stopped = self.stop_and_flush();
        self.sessions = Default::default();
        let mut cleared = Ok(());
        if let Some(d) = self.downloads.take()
            && !self.offline
        {
            cleared = d.catalog.deactivate();
        }
        self.offline = false;
        self.browse = Default::default();
        self.clear_artwork();
        self.sequence = Default::default();
        self.prefs = Default::default();
        self.display = Default::default();
        self.mini = mini::DEFAULT;
        self.rates = Default::default();
        self.avatar = Default::default();
        self.offers = Default::default();
        self.review = None;
        self.records = None;
        self.notebook = None;
        self.mark_scope = None;
        self.batch = None;
        self.sync_view = Default::default();
        self.export = None;
        self.cancel_login();
        self.captions = None;
        self.picker = None;
        self.list_view = Default::default();
        self.navigation = Default::default();
        self.discovery = Default::default();
        self.selected = None;
        self.sync.take();
        self.pages = Pages::default();
        self.edition = None;
        if let Some(session) = self.session.take() {
            let session = Arc::try_unwrap(session)
                .map_err(|_| "播放仍在结束")?
                .into_inner();
            self.rt.block_on(session.logout())?;
        }
        cleared?;
        stopped
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.stop_presence();
        self.thumbnails.reset();
        let _ = self.stop_and_flush();
        self.stop_badge();
        self.identity.close(&self.rt);
        self.thumbnails.close(&self.rt);
        self.discard_expired();
        self.downloads.take();
        self.sync.take();
        if let Some(session) = self
            .session
            .take()
            .and_then(|s| Arc::try_unwrap(s).ok())
            .map(Mutex::into_inner)
            && !session.remembered()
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
            numbers: None,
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
                    numbers: None,
                    next: None,
                },
            )
            .unwrap();
        assert!(pages.cursor(Section::Catalog, "森林", 1).is_err());
    }
}
