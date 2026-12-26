//! C ABI for include/audnext.h. All pointer lifetimes are specified there.
use crate::Shelf;
use std::ffi::{CStr, CString, c_char};
use std::ptr::{null, null_mut};

struct Row {
    id: u32,
    title: CString,
    author: CString,
}
struct Page(Vec<Row>);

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
            })
        })
        .collect();
    rows.map_or(null_mut(), |rows| Box::into_raw(Box::new(Page(rows))))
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
