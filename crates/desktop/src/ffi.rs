//! C ABI for include/audnext.h. All pointer lifetimes are specified there.
use crate::{Shelf, reader::Reader};
use audnext_site::{Result, Section};
use std::ffi::{CStr, CString, c_char};
use std::ptr::{null, null_mut};

struct Row {
    id: u32,
    title: CString,
    author: CString,
    item_id: Option<CString>,
    favorite: Option<bool>,
}
struct Page(Vec<Row>, bool);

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
    let rows: Option<Vec<_>> = books
        .into_iter()
        .map(|book| {
            Some(Row {
                id: book.id,
                title: CString::new(book.title).ok()?,
                author: CString::new(book.author).ok()?,
                item_id: None,
                favorite: None,
            })
        })
        .collect();
    rows.map_or(null_mut(), |rows| {
        Box::into_raw(Box::new(Page(rows, false)))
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
    error: CString,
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
            error: CString::default(),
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
    i32::from(
        client
            .and_then(|c| {
                c.call(|r| unsafe { r.login(input(site)?, input(user)?, input(password)?) })
            })
            .is_some(),
    )
}

#[unsafe(no_mangle)]
extern "C" fn aud_reader_active(client: Option<&Client>) -> i32 {
    i32::from(client.is_some_and(|c| c.reader.active()))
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
    let page = client.and_then(|c| {
        c.call(|r| {
            let section = match section {
                0 => Section::Shelf,
                1 => Section::Listening,
                2 => Section::Catalog,
                _ => return Err("未知的书架栏目"),
            };
            let books = r.page(section, unsafe { input(query)? }, index as usize)?;
            let rows = books
                .items
                .into_iter()
                .map(|b| {
                    Ok(Row {
                        id: 0,
                        title: CString::new(b.title).map_err(|_| "书名无效")?,
                        author: CString::new(b.subtitle).map_err(|_| "书目信息无效")?,
                        item_id: Some(CString::new(b.id.to_string()).map_err(|_| "书目编号无效")?),
                        favorite: b.favorite,
                    })
                })
                .collect::<Result<_>>()?;
            Ok(Page(rows, books.next.is_some()))
        })
    });
    page.map_or(null_mut(), |p| Box::into_raw(Box::new(p)))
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
