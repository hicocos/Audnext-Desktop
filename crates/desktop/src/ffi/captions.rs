use super::*;
use crate::captions::{Document, MAX_BYTES};

struct Snapshot {
    token: CString,
    name: CString,
    scope: crate::captions::Scope,
    shift: i64,
    preview: bool,
    visible: Vec<(CString, i64, i64, u32)>,
}
impl From<&Document> for Snapshot {
    fn from(doc: &Document) -> Self {
        Self {
            token: text(&doc.token.to_string()),
            name: text(&doc.name),
            scope: doc.scope,
            shift: doc.shift,
            preview: doc.preview,
            visible: doc
                .cues
                .iter()
                .enumerate()
                .filter_map(|(index, c)| {
                    let (start, end) = doc.visible(index)?;
                    Some((text(&c.text), start, end, index as u32))
                })
                .collect(),
        }
    }
}
#[repr(C)]
#[derive(Default)]
struct Meta {
    token: *const c_char,
    filename: *const c_char,
    origin: i64,
    limit: i64,
    shift: i64,
    track: u32,
    tracks: u32,
    count: u32,
    preview: i32,
}
#[repr(C)]
#[derive(Default)]
struct Line {
    text: *const c_char,
    start: i64,
    end: i64,
    index: u32,
}

#[unsafe(no_mangle)]
unsafe extern "C" fn aud_reader_captions(
    client: Option<&mut Client>,
    key: *const c_char,
    op: i32,
    arg: i64,
    name: *const c_char,
    bytes: *const u8,
    len: u32,
) -> *mut Snapshot {
    let Some(c) = client else { return null_mut() };
    c.call(|r| {
        if len as usize > MAX_BYTES || (len != 0 && bytes.is_null()) {
            return Err("请选择不超过 4 MB 的字幕文件");
        }
        let data = if len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(bytes, len as usize) }
        };
        let key = unsafe { input(key)? };
        let filename = if op == 1 { unsafe { input(name)? } } else { "" };
        r.captions(key, op, arg, filename, data).map(Snapshot::from)
    })
    .map_or(null_mut(), |v| Box::into_raw(Box::new(v)))
}
#[unsafe(no_mangle)]
extern "C" fn aud_captions_meta(snapshot: Option<&Snapshot>) -> Meta {
    let Some(s) = snapshot else {
        return Meta::default();
    };
    Meta {
        token: s.token.as_ptr(),
        filename: s.name.as_ptr(),
        origin: s.scope.origin,
        limit: s.scope.limit,
        shift: s.shift,
        track: s.scope.number,
        tracks: s.scope.total,
        count: s.visible.len() as u32,
        preview: s.preview.into(),
    }
}
#[unsafe(no_mangle)]
extern "C" fn aud_captions_cue(snapshot: Option<&Snapshot>, row: u32) -> Line {
    snapshot
        .and_then(|s| s.visible.get(row as usize))
        .map(|v| Line {
            text: v.0.as_ptr(),
            start: v.1,
            end: v.2,
            index: v.3,
        })
        .unwrap_or_default()
}
#[unsafe(no_mangle)]
unsafe extern "C" fn aud_captions_free(snapshot: *mut Snapshot) {
    if !snapshot.is_null() {
        drop(unsafe { Box::from_raw(snapshot) });
    }
}
