//! Device-level presentation, shared by the sign-in screen, demo and all
//! profiles. Never part of /me or an export of the user's listening history.
use crate::reader::directory;
use audnext_site::Result;
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    sync::Mutex,
};

pub(crate) const CLASSIC: u32 = 1;
pub(crate) const OPAQUE: u32 = 2;
pub(crate) const STILL: u32 = 4;
const SUPPORTED: u32 = CLASSIC | OPAQUE | STILL;
const STORAGE: &str = "无法保存这台电脑的界面设置，请检查存储权限";

static PREFS: Mutex<Option<u32>> = Mutex::new(None);
// This applies before login as well as to every account. A separate byte
// keeps the historical material flags readable by older clients.
static BACKGROUND: Mutex<Option<bool>> = Mutex::new(None);

fn keep_running(path: &Path) -> bool {
    load(path) != Some(0)
}

pub(crate) fn background() -> bool {
    let Ok(mut state) = BACKGROUND.lock() else {
        return true;
    };
    *state.get_or_insert_with(|| match directory() {
        Ok(dir) => keep_running(&dir.with_file_name("background")),
        Err(_) => true,
    })
}

pub(crate) fn set_background(enabled: bool) -> Result<()> {
    let mut state = BACKGROUND.lock().map_err(|_| STORAGE)?;
    store(
        &directory()?.with_file_name("background"),
        u32::from(enabled),
    )
    .map_err(|_| STORAGE)?;
    *state = Some(enabled);
    Ok(())
}

#[unsafe(no_mangle)]
extern "C" fn aud_background_enabled() -> i32 {
    i32::from(background())
}

fn load(path: &Path) -> Option<u32> {
    let mut data = [0; 2];
    let n = fs::File::open(path).ok()?.read(&mut data).ok()?;
    let flags = u32::from(data[0].checked_sub(b'0')?);
    (n == 1 && flags <= SUPPORTED).then_some(flags)
}

// Publish one byte with an atomic rename. A crash during a change must not
// leave someone who needs reduced motion stuck with a partial setting.
fn store(path: &Path, value: u32) -> std::io::Result<()> {
    let temp = path.with_extension(uuid::Uuid::new_v4().to_string());
    fs::create_dir_all(path.parent().unwrap())?;
    let mut file = fs::File::create_new(&temp)?;
    let written = file.write_all(&[b'0' + value as u8]);
    drop(file);
    written
        .and_then(|_| fs::rename(&temp, path))
        .inspect_err(|_| {
            let _ = fs::remove_file(temp);
        })
}

fn preferences(edit: impl FnOnce(u32) -> Option<u32>) -> Result<u32> {
    let mut slot = PREFS.lock().map_err(|_| STORAGE)?;
    let old = *slot.get_or_insert_with(|| {
        directory()
            .ok()
            .and_then(|p| load(&p.with_file_name("material")))
            .unwrap_or(0)
    });
    let flags = edit(old).unwrap_or(old);
    if flags > SUPPORTED {
        return Err("界面选项无效");
    }
    if flags != old {
        store(&directory()?.with_file_name("material"), flags).map_err(|_| STORAGE)?;
        *slot = Some(flags);
    }
    Ok(flags)
}

pub(crate) fn flags() -> u32 {
    preferences(|_| None).unwrap_or(0)
}

pub(crate) fn set(mask: u32, value: u32) -> Result<u32> {
    if mask > SUPPORTED || value & !mask != 0 {
        return Err("界面选项无效");
    }
    preferences(|old| Some((old & !mask) | value))
}

#[unsafe(no_mangle)]
extern "C" fn aud_material_flags() -> u32 {
    flags()
}
#[unsafe(no_mangle)]
extern "C" fn aud_material_set(mask: u32, value: u32) -> i32 {
    i32::from(set(mask, value).is_ok())
}

#[test]
fn material_is_bounded_and_independent_of_accounts() {
    let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let path = base.join("material");
    assert_eq!(load(&path), None);
    store(&path, STILL | OPAQUE).unwrap();
    assert_eq!(load(&path), Some(STILL | OPAQUE));
    store(&path, CLASSIC).unwrap();
    assert_eq!(load(&path), Some(CLASSIC));
    fs::write(&path, b"78").unwrap();
    assert_eq!(load(&path), None);
    fs::remove_dir_all(base).unwrap();
    assert!(set(OPAQUE, CLASSIC).is_err());
    assert!(set(8, 8).is_err());
}

#[test]
fn closing_defaults_to_background_and_an_explicit_off_survives_restart() {
    let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let path = base.join("background");
    assert!(keep_running(&path));
    store(&path, 0).unwrap();
    assert!(!keep_running(&path));
    store(&path, 1).unwrap();
    assert!(keep_running(&path));
    fs::write(&path, b"bad").unwrap();
    assert!(keep_running(&path));
    fs::remove_dir_all(base).unwrap();
}
