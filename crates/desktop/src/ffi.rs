//! C ABI for include/audnext.h. All pointer lifetimes are specified there.
mod captions;
mod glass;
mod jacket;
mod matches;
use crate::{
    Shelf,
    reader::{PageRequest, Reader},
};
use audnext_site::{Result, Section};
use std::ffi::{CStr, CString, c_char};
use std::ptr::{null, null_mut};

struct Row {
    local: crate::downloads::LocalCard,
    matches: [Vec<matches::TextMatch>; 3],
    byline: Option<CString>,
    portrait: bool,
    completed: bool,
    group: u32,
    duration_ms: i64,
    id: u32,
    title: CString,
    author: CString,
    item_id: Option<CString>,
    favorite: Option<bool>,
    resume: Option<(u64, u64)>,
    quick_play: bool,
}
#[derive(Default)]
struct CatalogMeta {
    token: u64,
    people: u32,
    index: u32,
    order: u32,
}
struct Page(Vec<Row>, bool, CString, CString, bool, bool, CatalogMeta);

#[unsafe(no_mangle)]
extern "C" fn aud_shelf_demo(books: u32) -> *mut Shelf {
    Shelf::demo(books).map_or(null_mut(), |shelf| Box::into_raw(Box::new(shelf)))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_shelf_free(shelf: *mut Shelf) {
    if !shelf.is_null() {
        drop(unsafe { Box::from_raw(shelf) });
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_search(
    shelf: *mut Shelf,
    query: *const c_char,
    offset: u32,
    limit: u32,
) -> *mut Page {
    let Some(shelf) = (unsafe { shelf.as_ref() }) else {
        return null_mut();
    };
    if query.is_null() {
        return null_mut();
    }
    let Ok(query) = unsafe { CStr::from_ptr(query) }.to_str() else {
        return null_mut();
    };
    let Ok(books) = shelf.search(query, offset, limit) else {
        return null_mut();
    };
    let terms = matches::Terms::new(query);
    let rows: Option<Vec<_>> = books
        .into_iter()
        .map(|book| {
            Some(Row {
                local: Default::default(),
                matches: [terms.find(&book.title), terms.find(&book.author), vec![]],
                byline: None,
                portrait: false,
                completed: false,
                group: 0,
                duration_ms: 0,
                id: book.id,
                title: CString::new(book.title).ok()?,
                author: CString::new(book.author).ok()?,
                item_id: None,
                favorite: None,
                resume: None,
                quick_play: false,
            })
        })
        .collect();
    rows.map_or(null_mut(), |rows| {
        Box::into_raw(Box::new(Page(
            rows,
            false,
            CString::default(),
            CString::default(),
            false,
            false,
            CatalogMeta::default(),
        )))
    })
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_len(page: Option<&Page>) -> u32 {
    page.map_or(0, |p| p.0.len() as u32)
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_id(page: Option<&Page>, index: u32) -> u32 {
    page.and_then(|p| p.0.get(index as usize))
        .map_or(0, |r| r.id)
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_title(page: Option<&Page>, index: u32) -> *const c_char {
    page.and_then(|p| p.0.get(index as usize))
        .map_or(null(), |r| r.title.as_ptr())
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_author(page: Option<&Page>, index: u32) -> *const c_char {
    page.and_then(|p| p.0.get(index as usize))
        .map_or(null(), |r| r.author.as_ptr())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_page_free(page: *mut Page) {
    if !page.is_null() {
        drop(unsafe { Box::from_raw(page) });
    }
}

#[test]
fn owned_page_survives_shelf_close() {
    unsafe {
        let shelf = aud_shelf_demo(10);
        assert!(!shelf.is_null());
        assert!(aud_search(shelf, null(), 0, 1).is_null());
        assert!(aud_search(shelf, c"".as_ptr(), 0, 0).is_null());
        let page = aud_search(shelf, c"森林".as_ptr(), 0, 10);
        aud_shelf_free(shelf);
        assert_eq!(aud_page_len(page.as_ref()), 1);
        assert_eq!(aud_page_id(page.as_ref(), 0), 1);
        assert!(aud_page_title(page.as_ref(), 1).is_null());
        assert_eq!(CStr::from_ptr(aud_page_author(page.as_ref(), 0)), c"林舟");
        aud_page_free(page);
        aud_page_free(null_mut());
    }
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_item_id(page: Option<&Page>, index: u32) -> *const c_char {
    page.and_then(|p| p.0.get(index as usize))
        .and_then(|r| r.item_id.as_ref())
        .map_or(null(), |s| s.as_ptr())
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_favorite(page: Option<&Page>, index: u32) -> i32 {
    page.and_then(|p| p.0.get(index as usize))
        .and_then(|r| r.favorite)
        .map_or(-1, i32::from)
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_has_next(page: Option<&Page>) -> i32 {
    i32::from(page.is_some_and(|p| p.1))
}

struct Client {
    reader: Reader,
    origin: CString,
    panel: CString,
    error: CString,
    progress: CString,
    download: CString,
    download_lines: [CString; 2],
}

impl Client {
    fn call<T>(&mut self, operation: impl FnOnce(&mut Reader) -> Result<T>) -> Option<T> {
        let result = operation(&mut self.reader);
        self.error = CString::new(result.as_ref().err().copied().unwrap_or("")).unwrap_or_default();
        result.ok()
    }
}

// Only borrow UTF-8 arguments during the synchronous call, never retain password pointers.
unsafe fn input<'a>(s: *const c_char) -> Result<&'a str> {
    if s.is_null() {
        return Err("缺少参数");
    }
    unsafe { CStr::from_ptr(s) }
        .to_str()
        .map_err(|_| "输入文字编码错误")
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_new() -> *mut Client {
    Reader::new().map_or(null_mut(), |reader| {
        Box::into_raw(Box::new(Client {
            reader,
            origin: CString::default(),
            panel: CString::default(),
            error: CString::default(),
            progress: CString::default(),
            download: CString::default(),
            download_lines: Default::default(),
        }))
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_login(
    client: Option<&mut Client>,
    site: *const c_char,
    user: *const c_char,
    password: *const c_char,
) -> i32 {
    unsafe { aud_reader_sign_in(client, site, user, password, 0) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_sign_in(
    client: Option<&mut Client>,
    site: *const c_char,
    user: *const c_char,
    password: *const c_char,
    remember: i32,
) -> i32 {
    unsafe { aud_reader_connect(client, site, user, password, remember, 0, 0) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_connect(
    client: Option<&mut Client>,
    site: *const c_char,
    user: *const c_char,
    password: *const c_char,
    remember: i32,
    recent: i32,
    network: u64,
) -> i32 {
    i32::from(
        client
            .and_then(|c| {
                c.call(|r| unsafe {
                    r.login(
                        input(site)?,
                        input(user)?,
                        input(password)?,
                        remember == 1,
                        recent == 1,
                        network,
                    )
                })
            })
            .is_some(),
    )
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_begin_login(
    client: Option<&mut Client>,
    site: *const c_char,
    user: *const c_char,
    password: *const c_char,
    remember: i32,
    recent: i32,
    network: u64,
) -> i32 {
    client
        .and_then(|c| {
            c.call(|r| unsafe {
                r.begin_login(
                    input(site)?,
                    input(user)?,
                    input(password)?,
                    remember == 1,
                    recent == 1,
                    network,
                )
            })
        })
        .unwrap_or(0)
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_login_prompt(client: Option<&Client>) -> *const c_char {
    client
        .and_then(|c| c.reader.prompt())
        .map_or(c"".as_ptr(), |s| s.as_ptr())
}
#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_verify_login(
    client: Option<&mut Client>,
    step: i32,
    answer: *const c_char,
) -> i32 {
    client
        .and_then(|c| c.call(|r| r.verify_login(step, unsafe { input(answer)? })))
        .unwrap_or(0)
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_cancel_login(client: Option<&mut Client>) {
    if let Some(c) = client {
        c.reader.cancel_login();
    }
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_restore(client: Option<&mut Client>) -> *const c_char {
    let Some(c) = client else { return null() };
    let Some(origin) = c.call(Reader::restore) else {
        return null();
    };
    c.origin = text(origin.as_deref().unwrap_or_default());
    c.origin.as_ptr()
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_forget(client: Option<&mut Client>) -> i32 {
    i32::from(client.and_then(|c| c.call(|r| r.forget())).is_some())
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_active(client: Option<&Client>) -> i32 {
    i32::from(client.is_some_and(|c| c.reader.active()))
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_presence(client: Option<&mut Client>, platform: i32, visible: i32) {
    use audnext_site::presence::Platform;
    let Some(client) = client else { return };
    let platform = match platform {
        1 => Platform::Windows,
        2 => Platform::MacOS,
        _ => return,
    };
    client.reader.poll_presence(platform, visible != 0);
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_error(client: Option<&Client>) -> *const c_char {
    client.map_or(c"无法启动站点连接".as_ptr(), |c| c.error.as_ptr())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_page(
    client: Option<&mut Client>,
    section: u32,
    query: *const c_char,
    index: u32,
) -> *mut Page {
    unsafe { aud_reader_browse(client, section, query, index, 8) }
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_request_new() -> *mut PageRequest {
    Box::into_raw(Box::default())
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_request_cancel(request: Option<&PageRequest>) {
    if let Some(request) = request {
        request.cancel();
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_page_request_free(request: *mut PageRequest) {
    if !request.is_null() {
        drop(unsafe { Box::from_raw(request) });
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_browse(
    client: Option<&mut Client>,
    section: u32,
    query: *const c_char,
    index: u32,
    options: u32,
) -> *mut Page {
    unsafe { aud_reader_query(client, section, query, index, options, 0, null(), None) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_works(
    client: Option<&mut Client>,
    mode: u32,
    person: *const c_char,
    query: *const c_char,
    index: u32,
    options: u32,
) -> *mut Page {
    unsafe { aud_reader_query(client, 2, query, index, options, mode, person, None) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_query(
    client: Option<&mut Client>,
    section: u32,
    query: *const c_char,
    index: u32,
    options: u32,
    mode: u32,
    person: *const c_char,
    request: Option<&PageRequest>,
) -> *mut Page {
    let page = client.and_then(|c| {
        c.call(|r| {
            let section = match section {
                0 => Section::Shelf,
                1 => Section::Listening,
                2 => Section::Catalog,
                3 => Section::Downloads,
                4 => Section::Home,
                _ => return Err("未知的书架栏目"),
            };
            let local = PageRequest::default();
            let request = request.unwrap_or(&local);
            let query = unsafe { input(query)? };
            let books = if person.is_null() && mode == 0 {
                r.page(section, query, index as usize, options, request)?
            } else if section == Section::Catalog && mode != 0 {
                r.works(
                    mode,
                    unsafe { input(person)? },
                    query,
                    index as usize,
                    options,
                    request,
                )?
            } else {
                return Err("无效的人物栏目");
            };
            request.check()?;
            book_page(r, section, query, books)
        })
    });
    page.map_or(null_mut(), |p| Box::into_raw(Box::new(p)))
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_byline(p: Option<&Page>, index: u32) -> *const c_char {
    p.and_then(|p| p.0.get(index as usize))
        .and_then(|row| row.byline.as_ref())
        .map_or(null(), |s| s.as_ptr())
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_local(page: Option<&Page>, index: u32) -> crate::downloads::LocalCard {
    page.and_then(|p| p.0.get(index as usize))
        .map(|r| r.local)
        .unwrap_or_default()
}
#[unsafe(no_mangle)]
extern "C" fn aud_page_portrait(p: Option<&Page>, index: u32) -> i32 {
    i32::from(
        p.and_then(|p| p.0.get(index as usize))
            .is_some_and(|b| b.portrait),
    )
}

fn book_page(
    r: &Reader,
    section: Section,
    query: &str,
    books: audnext_site::Books,
) -> Result<Page> {
    let terms = matches::Terms::new(query);
    let rows = books
        .items
        .into_iter()
        .enumerate()
        .map(|(index, b)| {
            // If only the full credits explain a hit, keep them. A compact
            // caption must never hide a match on e.g. a narrator.
            let credits = terms.find(&b.subtitle);
            let compact = b
                .byline
                .as_deref()
                .filter(|_| matches!(section, Section::Catalog | Section::Downloads));
            let short_marks = compact.map_or_else(Vec::new, |caption| terms.find(caption));
            let byline = compact
                .filter(|_| short_marks.len() == credits.len())
                .and_then(|s| CString::new(s).ok());
            Ok(Row {
                local: if section == Section::Downloads {
                    r.local_card(index)
                } else {
                    Default::default()
                },
                matches: [terms.find(&b.title), credits, short_marks],
                byline,
                portrait: b.portrait.is_some(),
                completed: b.completed,
                group: b.home_group as u32,
                duration_ms: b
                    .duration_ms
                    .and_then(|ms| i64::try_from(ms).ok())
                    .unwrap_or(0),
                id: 0,
                title: CString::new(b.title).map_err(|_| "书名无效")?,
                author: CString::new(b.subtitle).map_err(|_| "书目信息无效")?,
                item_id: Some(CString::new(b.id.to_string()).map_err(|_| "书目编号无效")?),
                favorite: b.favorite,
                resume: b.resume,
                quick_play: b.quick_play && (section == Section::Downloads || r.web_playback),
            })
        })
        .collect::<Result<_>>()?;
    Ok(Page(
        rows,
        books.next.is_some(),
        text(r.library_name()),
        if section == Section::Catalog {
            text(
                &books
                    .numbers
                    .map(|(n, t)| format!("第 {n} / {t} 页"))
                    .unwrap_or_default(),
            )
        } else {
            text(r.library_counts())
        },
        r.has_recent_sort(),
        r.grid_layout(),
        CatalogMeta {
            token: r.page_token(),
            people: r.people_scope(),
            index: r.loaded_index(),
            order: r.catalog_order(),
        },
    ))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_favorite(
    client: Option<&mut Client>,
    item_id: *const c_char,
    value: i32,
) -> i32 {
    i32::from(
        client
            .and_then(|c| {
                c.call(|r| {
                    if !(0..=1).contains(&value) {
                        return Err("收藏状态无效");
                    }
                    r.favorite(unsafe { input(item_id)? }, value == 1)
                })
            })
            .is_some(),
    )
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_logout(client: Option<&mut Client>) -> i32 {
    i32::from(client.and_then(|c| c.call(Reader::logout)).is_some())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_free(client: *mut Client) {
    if !client.is_null() {
        drop(unsafe { Box::from_raw(client) });
    }
}

struct Image(Vec<u8>);
struct Album {
    title: CString,
    credits: CString,
    description: CString,
    reason: CString,
    duration: i64,
    chapters: Vec<(CString, i64, i64)>,
    target: i64,
    key: CString,
    cover: Option<Image>,
    illustration: Option<Image>,
    tint: u32,
    backdrop: Option<Image>,
}

fn text(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_album(
    client: Option<&mut Client>,
    id: *const c_char,
) -> *mut Album {
    client
        .and_then(|c| c.call(|r| r.album(unsafe { input(id)? })))
        .map_or(null_mut(), export_album)
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_poll_album(
    client: Option<&mut Client>,
    pending: Option<&mut i32>,
) -> *mut Album {
    let mut unused = 0;
    let pending = pending.unwrap_or(&mut unused);
    *pending = 0;
    client
        .and_then(|c| c.reader.poll_album(pending))
        .map_or(null_mut(), export_album)
}
#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_play_shelf(
    client: Option<&mut Client>,
    id: *const c_char,
    probe: i32,
) -> *mut Album {
    client
        .and_then(|c| c.call(|r| r.play_shelf(unsafe { input(id)? }, probe != 0)))
        .map_or(null_mut(), export_album)
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_reopen(client: Option<&mut Client>) -> *mut Album {
    client
        .and_then(|c| c.call(Reader::reopen))
        .map_or(null_mut(), export_album)
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_is_current(client: Option<&Client>) -> i32 {
    i32::from(client.is_some_and(|c| c.reader.current_selected()))
}

fn export_album((a, cover): (crate::album::Detail, Option<Vec<u8>>)) -> *mut Album {
    // A generated jacket is presentation only. Keep the underlying cover
    // and its absence observable to older clients and to offline storage.
    let illustration = if cover.is_none() {
        jacket::print(&a.key).map(Image)
    } else {
        None
    };
    let (tint, backdrop) = cover
        .as_deref()
        .and_then(crate::album::appearance)
        .map(|(tint, field)| (tint, Some(Image(field))))
        .unwrap_or((0x228d93, None));
    Box::into_raw(Box::new(Album {
        tint,
        backdrop,
        title: text(&a.title),
        credits: text(&a.credits),
        description: text(&a.description),
        reason: text(a.unavailable),
        key: text(&a.key),
        target: a.target,
        duration: a.duration,
        chapters: a
            .tracks
            .into_iter()
            .map(|(label, offset, end)| (text(&label), offset, end))
            .collect(),
        cover: cover.map(Image),
        illustration,
    }))
}
#[unsafe(no_mangle)]
unsafe extern "C" fn aud_album_free(detail: *mut Album) {
    if !detail.is_null() {
        drop(unsafe { Box::from_raw(detail) });
    }
}
#[unsafe(no_mangle)]
extern "C" fn aud_album_text(a: Option<&Album>, field: u32) -> *const c_char {
    let Some(a) = a else { return null() };
    match field {
        0 => a.title.as_ptr(),
        1 => a.credits.as_ptr(),
        2 => a.description.as_ptr(),
        3 => a.reason.as_ptr(),
        4 => a.key.as_ptr(),
        _ => null(),
    }
}
#[unsafe(no_mangle)]
extern "C" fn aud_album_target(a: Option<&Album>) -> i64 {
    a.map_or(-1, |a| a.target)
}
#[unsafe(no_mangle)]
extern "C" fn aud_album_duration(a: Option<&Album>) -> i64 {
    a.map_or(0, |a| a.duration)
}
#[unsafe(no_mangle)]
extern "C" fn aud_album_count(a: Option<&Album>) -> u32 {
    a.map_or(0, |a| a.chapters.len() as u32)
}
#[unsafe(no_mangle)]
extern "C" fn aud_album_chapter(a: Option<&Album>, index: u32) -> *const c_char {
    a.and_then(|a| a.chapters.get(index as usize))
        .map_or(null(), |v| v.0.as_ptr())
}
#[unsafe(no_mangle)]
extern "C" fn aud_album_offset(a: Option<&Album>, index: u32) -> i64 {
    a.and_then(|a| a.chapters.get(index as usize))
        .map_or(-1, |v| v.1)
}
#[unsafe(no_mangle)]
extern "C" fn aud_album_chapter_end(a: Option<&Album>, index: u32) -> i64 {
    a.and_then(|a| a.chapters.get(index as usize))
        .map_or(-1, |v| v.2)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_chapter_matches(
    number: u32,
    label: *const c_char,
    query: *const c_char,
) -> i32 {
    let (Ok(title), Ok(filter)) = (unsafe { input(label) }, unsafe { input(query) }) else {
        return 0;
    };
    i32::from(crate::album::matches(number as usize, title, filter))
}

#[unsafe(no_mangle)]
extern "C" fn aud_album_tint(a: Option<&Album>) -> u32 {
    a.map_or(0x228d93, |v| v.tint)
}
#[unsafe(no_mangle)]
extern "C" fn aud_album_backdrop(a: Option<&Album>) -> *const Image {
    a.and_then(|a| a.backdrop.as_ref())
        .map_or(null(), std::ptr::from_ref)
}
#[unsafe(no_mangle)]
extern "C" fn aud_album_cover(a: Option<&Album>) -> *const Image {
    a.and_then(|a| a.cover.as_ref())
        .map_or(null(), std::ptr::from_ref)
}
#[unsafe(no_mangle)]
extern "C" fn aud_album_jacket(a: Option<&Album>) -> *const Image {
    a.and_then(|a| a.cover.as_ref().or(a.illustration.as_ref()))
        .map_or(null(), std::ptr::from_ref)
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_home_cover_retained(client: Option<&Client>, index: u32) -> i32 {
    i32::from(client.is_some_and(|c| c.reader.home_cover_retained(index as usize)))
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_home_status(client: Option<&Client>) -> i32 {
    client.map_or(0, |c| c.reader.home_status())
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_warm_home(client: Option<&mut Client>) {
    if let Some(c) = client {
        c.reader.warm_home();
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_request_thumbnail(
    client: Option<&mut Client>,
    id: *const c_char,
) -> u64 {
    client
        .and_then(|c| c.call(|r| r.request_thumbnail(unsafe { input(id)? })))
        .unwrap_or(0)
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_poll_thumbnail(
    client: Option<&mut Client>,
    token: u64,
    pending: Option<&mut i32>,
) -> *mut Image {
    let Some(pending) = pending else {
        return null_mut();
    };
    *pending = 0;
    match client.and_then(|c| c.call(|r| r.poll_thumbnail(token))) {
        Some(Some(png)) => Box::into_raw(Box::new(Image(png))),
        Some(None) => {
            *pending = 1;
            null_mut()
        }
        None => null_mut(),
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_transfer_cover(
    client: Option<&Client>,
    key: *const c_char,
) -> *mut Image {
    client
        .and_then(|c| c.reader.transfer_cover(unsafe { input(key).ok()? }))
        .map_or(null_mut(), |bytes| Box::into_raw(Box::new(Image(bytes))))
}
#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_thumbnail(
    client: Option<&mut Client>,
    id: *const c_char,
) -> *mut Image {
    client
        .and_then(|c| c.call(|r| r.thumbnail(unsafe { input(id)? })))
        .map_or(null_mut(), |bytes| Box::into_raw(Box::new(Image(bytes))))
}
#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_avatar_preview(
    client: Option<&mut Client>,
    key: *const c_char,
    bytes: *const u8,
    len: u32,
) -> *const c_char {
    let Some(c) = client else { return null() };
    let Some(data) = c.call(|r| {
        if len == 0 || len as usize > crate::reader::avatar::MAX_BYTES || bytes.is_null() {
            return Err("请选择不超过 16 MB 的图片");
        }
        r.avatar_prepare(unsafe { input(key)? }, unsafe {
            std::slice::from_raw_parts(bytes, len as usize)
        })
    }) else {
        return null();
    };
    c.panel = text(&data);
    c.panel.as_ptr()
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_poll_identity(
    client: Option<&mut Client>,
    pending: Option<&mut i32>,
) -> *const c_char {
    let Some(pending) = pending else {
        return null();
    };
    *pending = 0;
    let Some(c) = client else { return null() };
    // This passive read must not clear another command's error string.
    match c.reader.poll_identity() {
        Ok(Some(name)) => name.as_ptr(),
        Ok(None) => {
            *pending = 1;
            null()
        }
        Err(_) => null(),
    }
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_account_picture(client: Option<&Client>) -> *mut Image {
    client
        .and_then(|c| c.reader.account_picture())
        .map_or(null_mut(), |b| Box::into_raw(Box::new(Image(b))))
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_avatar(client: Option<&Client>) -> *mut Image {
    client
        .and_then(|c| c.reader.avatar_image())
        .map_or(null_mut(), |b| Box::into_raw(Box::new(Image(b))))
}

#[unsafe(no_mangle)]
extern "C" fn aud_image_size(image: Option<&Image>) -> u32 {
    image.map_or(0, |i| i.0.len() as u32)
}
#[unsafe(no_mangle)]
extern "C" fn aud_image_bytes(image: Option<&Image>) -> *const u8 {
    image.map_or(null(), |i| i.0.as_ptr())
}
#[unsafe(no_mangle)]
unsafe extern "C" fn aud_image_free(image: *mut Image) {
    if !image.is_null() {
        drop(unsafe { Box::from_raw(image) });
    }
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_play(client: Option<&mut Client>, at: i64, probe: i32) -> i32 {
    i32::from(
        client
            .and_then(|c| c.call(|r| r.start(at, probe != 0)))
            .is_some(),
    )
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_control(client: Option<&mut Client>, action: i32, at: i64) -> i32 {
    i32::from(
        client
            .and_then(|c| c.call(|r| r.control(action, at)))
            .is_some(),
    )
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_display(c: Option<&Client>) -> crate::reader::appearance::Display {
    c.map(|c| c.reader.display()).unwrap_or_default()
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_mini_options(c: Option<&Client>) -> u32 {
    c.map_or(6, |c| c.reader.mini_options())
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_timer_options(
    c: Option<&Client>,
) -> crate::reader::appearance::TimerOptions {
    c.map(|c| c.reader.timer_options()).unwrap_or_default()
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_remember_display(c: Option<&mut Client>, kind: i32, value: u32) -> i32 {
    i32::from(
        c.and_then(|c| c.call(|r| r.remember_display(kind, value)))
            .is_some(),
    )
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_delivery(client: Option<&Client>) -> crate::audio::Delivery {
    client.map(|c| c.reader.delivery()).unwrap_or_default()
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_can_stream(client: Option<&Client>) -> i32 {
    i32::from(client.is_some_and(|c| c.reader.can_stream()))
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_substituted(client: Option<&Client>) -> i32 {
    i32::from(client.is_some_and(|c| c.reader.substituted()))
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_status(client: Option<&mut Client>) -> crate::audio::Status {
    aud_reader_status_levels(client, None)
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_status_levels(
    client: Option<&mut Client>,
    levels: Option<&mut u64>,
) -> crate::audio::Status {
    let (status, history) = client
        .and_then(|c| c.call(Reader::playback_snapshot))
        .unwrap_or((
            crate::audio::Status {
                state: -1,
                ..Default::default()
            },
            0,
        ));
    if let Some(levels) = levels {
        *levels = history;
    }
    status
}

#[repr(C)]
struct BookmarkTimes {
    times: *const i64,
    count: u32,
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_bookmark_times(client: Option<&mut Client>) -> BookmarkTimes {
    let times = client.map_or(&[][..], |c| c.reader.bookmark_times());
    BookmarkTimes {
        times: if times.is_empty() {
            std::ptr::null()
        } else {
            times.as_ptr()
        },
        count: times.len() as u32,
    }
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_speed(client: Option<&mut Client>, percent: u32) -> i32 {
    i32::from(
        client
            .and_then(|c| c.call(|r| r.set_speed(percent)))
            .is_some(),
    )
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_progress(
    client: Option<&mut Client>,
    global: i32,
) -> crate::progress::Info {
    if let Some(c) = client
        && let Some((info, message)) = c.call(|r| r.sync_info(global != 0))
    {
        c.progress = text(&message);
        return info;
    }
    crate::progress::Info {
        state: -1,
        ..Default::default()
    }
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_progress_text(client: Option<&Client>) -> *const c_char {
    client.map_or(null(), |c| c.progress.as_ptr())
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_sync(client: Option<&mut Client>, choice: i32, token: u64) -> i32 {
    i32::from(
        client
            .and_then(|c| c.call(|r| r.sync_action(choice, token)))
            .is_some(),
    )
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_offline(client: Option<&mut Client>) -> i32 {
    i32::from(client.and_then(|c| c.call(Reader::open_offline)).is_some())
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_download_state(client: Option<&mut Client>) -> crate::downloads::Status {
    if let Some(c) = client
        && let Some(snapshot) = c.call(|r| r.download_state())
    {
        c.download = text(&snapshot.message);
        c.download_lines = [text(&snapshot.heading), text(&snapshot.caption)];
        return snapshot.status;
    }
    crate::downloads::Status {
        state: -1,
        ..Default::default()
    }
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_download_line(client: Option<&Client>, index: u32) -> *const c_char {
    client
        .and_then(|c| c.download_lines.get(index as usize))
        .map_or(null(), |s| s.as_ptr())
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_download_text(client: Option<&Client>) -> *const c_char {
    client.map_or(null(), |c| c.download.as_ptr())
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_download(client: Option<&mut Client>, action: i32) -> i32 {
    i32::from(
        client
            .and_then(|c| c.call(|r| r.download_action(action)))
            .is_some(),
    )
}

#[unsafe(no_mangle)]
extern "C" fn aud_skip_window(
    duration_ms: i64,
    intro: u32,
    outro: u32,
) -> crate::audio::assist::SkipWindow {
    crate::audio::assist::skip_window(duration_ms, intro, outro)
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_skip(client: Option<&mut Client>) -> crate::skip::Info {
    client
        .and_then(|c| c.call(|r| r.skip_info()))
        .unwrap_or(crate::skip::Info {
            state: -1,
            ..Default::default()
        })
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_set_skip(
    client: Option<&mut Client>,
    revision: i64,
    intro: u32,
    outro: u32,
) -> i32 {
    i32::from(
        client
            .and_then(|c| {
                c.call(|r| {
                    r.set_skip(audnext_site::skip::Rule {
                        revision,
                        intro_seconds: intro,
                        outro_seconds: outro,
                    })
                })
            })
            .is_some(),
    )
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_playing_skip(
    client: Option<&mut Client>,
    token: u64,
) -> crate::skip::Info {
    client
        .and_then(|c| c.call(|r| r.playing_skip(token)))
        .unwrap_or(crate::skip::Info {
            state: -1,
            ..Default::default()
        })
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_set_playing_skip(
    client: Option<&mut Client>,
    token: u64,
    revision: i64,
    intro: u32,
    outro: u32,
) -> i32 {
    i32::from(
        client
            .and_then(|c| {
                c.call(|r| {
                    r.set_playing_skip(
                        token,
                        audnext_site::skip::Rule {
                            revision,
                            intro_seconds: intro,
                            outro_seconds: outro,
                        },
                    )
                })
            })
            .is_some(),
    )
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_sleep(client: Option<&Client>) -> crate::audio::assist::Sleep {
    client.map(|c| c.reader.sleep()).unwrap_or_default()
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_set_sleep(
    client: Option<&mut Client>,
    mode: i32,
    value: u32,
    finish: i32,
    fade: u32,
) -> i32 {
    i32::from(
        client
            .and_then(|c| c.call(|r| r.set_sleep(mode, value, finish == 1, fade)))
            .is_some(),
    )
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_chapter(client: Option<&mut Client>, at: i64, probe: i32) -> i32 {
    i32::from(
        client
            .and_then(|c| c.call(|r| r.chapter(at, probe == 1)))
            .is_some(),
    )
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_seek_playing_chapter(
    client: Option<&mut Client>,
    key: *const c_char,
    index: u32,
) -> i32 {
    i32::from(
        client
            .and_then(|c| c.call(|r| r.seek_playing_chapter(unsafe { input(key)? }, index)))
            .is_some(),
    )
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_visit_panel(
    client: Option<&mut Client>,
    action: *const c_char,
    key: *const c_char,
    value: *const c_char,
    arg: i64,
    offset: i64,
) -> *const c_char {
    let Some(c) = client else { return null() };
    let Some(data) = c.call(|r| unsafe {
        r.visit_panel(input(action)?, input(key)?, input(value)?, arg, offset)
    }) else {
        return null();
    };
    c.panel = text(&data);
    c.panel.as_ptr()
}
/// Editors count the same trimmed Unicode scalars that the service validates.
/// This has no account handle or state, so the UI may call it while typing.
#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reading_length(value: *const c_char, name: u32) -> i32 {
    let Ok(value) = (unsafe { input(value) }) else {
        return -1;
    };
    let text = value.trim();
    if name != 0 && text.chars().any(char::is_control) {
        return -1;
    }
    i32::try_from(text.chars().count()).unwrap_or(-1)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_panel(
    client: Option<&mut Client>,
    action: *const c_char,
    key: *const c_char,
    value: *const c_char,
    arg: i64,
) -> *const c_char {
    let Some(c) = client else { return null() };
    let Some(data) =
        c.call(|r| unsafe { r.panel(input(action)?, input(key)?, input(value)?, arg) })
    else {
        return null();
    };
    c.panel = text(&data);
    c.panel.as_ptr()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_network_changed(addresses: *const c_char) {
    audnext_site::lan::update(unsafe { input(addresses) }.unwrap_or_default())
}
#[unsafe(no_mangle)]
extern "C" fn aud_network_cost(value: i32) {
    crate::downloads::network::update(value);
}
#[unsafe(no_mangle)]
extern "C" fn aud_network_generation() -> u64 {
    audnext_site::lan::generation()
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_queue(client: Option<&Client>) -> crate::reader::sequence::Queue {
    client.map(|c| c.reader.queue()).unwrap_or_default()
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_queue_has_more(client: Option<&Client>) -> i32 {
    i32::from(client.is_some_and(|c| c.reader.queue_has_more()))
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_advance(client: Option<&mut Client>) -> i32 {
    client
        .and_then(|c| c.call(Reader::advance))
        .map_or(-1, i32::from)
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_jacket_revision(client: Option<&Client>) -> u64 {
    client.map_or(0, |c| c.reader.jacket_revision)
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_playing(client: Option<&mut Client>) -> *mut Album {
    client
        .and_then(|c| c.call(|r| r.playing_album()))
        .map_or(null_mut(), export_album)
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_media_public(client: Option<&Client>) -> i32 {
    i32::from(client.is_some_and(|c| c.reader.active() && c.reader.media_public))
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_heart(client: Option<&Client>) -> crate::progress::hearts::Heart {
    client.map(|c| c.reader.heart()).unwrap_or_default()
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_like(client: Option<&mut Client>, token: u64, save: i32) -> i32 {
    i32::from(
        client
            .and_then(|c| c.call(|r| r.like_track(token, save == 1)))
            .is_some(),
    )
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_library(p: Option<&Page>) -> *const c_char {
    p.map_or(c"".as_ptr(), |p| p.2.as_ptr())
}
#[unsafe(no_mangle)]
extern "C" fn aud_page_counts(p: Option<&Page>) -> *const c_char {
    p.map_or(c"".as_ptr(), |p| p.3.as_ptr())
}
#[unsafe(no_mangle)]
extern "C" fn aud_page_recent_sort(p: Option<&Page>) -> i32 {
    i32::from(p.is_some_and(|p| p.4))
}
#[unsafe(no_mangle)]
extern "C" fn aud_page_grid(p: Option<&Page>) -> i32 {
    i32::from(p.is_some_and(|p| p.5))
}
#[unsafe(no_mangle)]
extern "C" fn aud_page_duration(p: Option<&Page>, i: u32) -> i64 {
    p.and_then(|p| p.0.get(i as usize))
        .map_or(0, |row| row.duration_ms)
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_home_group(p: Option<&Page>, i: u32) -> u32 {
    p.and_then(|p| p.0.get(i as usize))
        .map_or(0, |row| row.group)
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_quick_play(p: Option<&Page>, i: u32) -> i32 {
    i32::from(
        p.and_then(|p| p.0.get(i as usize))
            .is_some_and(|row| row.quick_play),
    )
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_completed(p: Option<&Page>, i: u32) -> i32 {
    i32::from(
        p.and_then(|p| p.0.get(i as usize))
            .is_some_and(|row| row.completed),
    )
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_progress(p: Option<&Page>, i: u32) -> i32 {
    p.and_then(|p| p.0.get(i as usize))
        .and_then(|r| r.resume)
        .and_then(|(ms, total)| crate::album::fraction(ms, total))
        .unwrap_or(-1)
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_track_support(c: Option<&Client>) -> i32 {
    i32::from(c.is_some_and(|c| c.reader.active() && c.reader.supports_tracks))
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_jump_seconds(c: Option<&Client>) -> u32 {
    c.map_or(15, |v| v.reader.jump_seconds())
}

#[repr(C)]
#[derive(Default)]
struct ListeningTools {
    effect: *const c_char,
    fast: i32,
    intro: u32,
    outro: u32,
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_listening_tools(c: Option<&Client>) -> ListeningTools {
    use crate::audio::sound::PRESETS;
    use std::sync::LazyLock;

    static NAMES: LazyLock<[CString; PRESETS.len()]> =
        LazyLock::new(|| PRESETS.map(|(_, name, _)| CString::new(name).unwrap()));
    let Some(client) = c.filter(|v| v.reader.active()) else {
        return ListeningTools::default();
    };
    let (sound, rule) = client.reader.listening_tools();
    ListeningTools {
        effect: if sound.choice == 0 {
            null()
        } else {
            NAMES[sound.choice].as_ptr()
        },
        fast: sound.fast.into(),
        intro: rule.intro_seconds,
        outro: rule.outro_seconds,
    }
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_volume(c: Option<&Client>) -> crate::audio::output::Volume {
    c.map(|v| v.reader.volume()).unwrap_or_default()
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_set_volume(c: Option<&mut Client>, percent: u32, muted: i32) -> i32 {
    i32::from(
        c.and_then(|v| v.call(|r| r.set_volume(percent, muted == 1)))
            .is_some(),
    )
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_repeat(c: Option<&Client>) -> crate::audio::repeat::Repeat {
    c.map(|v| v.reader.repeat()).unwrap_or_default()
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_set_repeat(
    c: Option<&mut Client>,
    start: i64,
    end: i64,
    count: u32,
) -> i32 {
    i32::from(
        c.and_then(|v| v.call(|r| r.set_repeat(start, end, count)))
            .is_some(),
    )
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_parse_timestamp(value: *const c_char) -> i64 {
    unsafe { input(value) }
        .ok()
        .and_then(crate::album::milliseconds)
        .filter(|v| *v <= 9_007_199_254_740_991)
        .unwrap_or(-1)
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_index(p: Option<&Page>) -> u32 {
    p.map_or(0, |v| v.6.index)
}
#[unsafe(no_mangle)]
extern "C" fn aud_page_order(p: Option<&Page>) -> u32 {
    p.map_or(0, |v| v.6.order)
}

#[unsafe(no_mangle)]
extern "C" fn aud_page_token(p: Option<&Page>) -> u64 {
    p.map_or(0, |p| p.6.token)
}
#[unsafe(no_mangle)]
extern "C" fn aud_page_people(p: Option<&Page>) -> u32 {
    p.map_or(0, |p| p.6.people)
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_rate(c: Option<&Client>, transport: i32) -> crate::reader::rates::Rate {
    c.filter(|v| v.reader.active())
        .map(|v| v.reader.rate(transport != 0))
        .unwrap_or_default()
}
#[unsafe(no_mangle)]
extern "C" fn aud_reader_apply_rate(
    c: Option<&mut Client>,
    transport: i32,
    token: u64,
    percent: u32,
    mode: i32,
) -> i32 {
    i32::from(
        c.and_then(|client| client.call(|r| r.apply_rate(transport != 0, token, percent, mode)))
            .is_some(),
    )
}
