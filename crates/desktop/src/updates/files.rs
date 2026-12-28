//! Only a complete, size-checked, SHA-256 verified download can acquire its
//! final name. Never derive a path from a remote URL or persisted user input.
use audnext_site::{Result, releases::Package};
use ring::digest::{Context, SHA256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub(super) const DISK: &str = "无法写入更新目录，请检查剩余空间和文件权限";
const INVALID: &str = "更新包校验失败，请重新下载";

/// Owned by one transfer. Dropping the HTTP future on cancellation also
/// removes the private partial file. Windows needs the handle closed first.
struct Pending(PathBuf);
impl Drop for Pending {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn matches(hash: Context, total: u64, package: &Package) -> bool {
    total == package.size
        && hash
            .finish()
            .as_ref()
            .iter()
            .map(|v| format!("{v:02x}"))
            .collect::<String>()
            == package.sha256
}

pub(super) fn verify(root: &Path, package: &Package) -> Result<(PathBuf, File)> {
    if !package.valid() {
        return Err(INVALID);
    }
    let path = root.join(package.filename());
    if !path
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() == package.size)
    {
        return Err(INVALID);
    }
    let mut open = File::options();
    open.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ only. No replacement between rehash and ShellExecuteEx.
        open.share_mode(1);
    }
    let mut file = open.open(&path).map_err(|_| DISK)?;
    let mut hash = Context::new(&SHA256);
    let mut data = [0; 65536];
    let mut received = 0;
    loop {
        let n = file.read(&mut data).map_err(|_| DISK)?;
        if n == 0 {
            break;
        }
        received += n as u64;
        if received > package.size {
            return Err(INVALID);
        }
        hash.update(&data[..n]);
    }
    if !matches(hash, received, package) {
        return Err(INVALID);
    }
    Ok((path, file))
}

pub(super) async fn download(
    root: &Path,
    package: &Package,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    if !package.valid() {
        return Err(INVALID);
    }
    fs::create_dir_all(root).map_err(|_| DISK)?;
    if fs4::available_space(root).is_ok_and(|n| n < package.size + 8 * 1024 * 1024) {
        return Err("可用空间不足，请清理后重试");
    }
    let part = Pending(root.join(format!("{}.part", Uuid::new_v4())));
    let mut file = File::create_new(&part.0).map_err(|_| DISK)?;
    let mut hash = Context::new(&SHA256);
    let mut total = 0;
    let mut last = 0;
    package
        .download(|chunk| {
            file.write_all(chunk).map_err(|_| DISK)?;
            total += chunk.len() as u64;
            hash.update(chunk);
            let percent = total * 100 / package.size;
            if percent != last {
                progress(percent);
                last = percent;
            }
            Ok(())
        })
        .await?;
    if !matches(hash, total, package) {
        return Err(INVALID);
    }
    file.sync_all().map_err(|_| DISK)?;
    drop(file);
    // Propagate the Internet zone so Attachment Manager/SmartScreen can
    // evaluate downloaded files when opened via the system shell.
    #[cfg(windows)]
    {
        let mut zone = part.0.as_os_str().to_owned();
        zone.push(":Zone.Identifier");
        fs::write(zone, b"[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://github.com/hicocos/Audnext-Desktop/releases\r\n")
            .map_err(|_| DISK)?;
    }
    fs::rename(&part.0, root.join(package.filename())).map_err(|_| DISK)
}

pub(super) fn store(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path.parent().ok_or(DISK)?;
    fs::create_dir_all(parent).map_err(|_| DISK)?;
    let part = Pending(parent.join(format!("{}.part", Uuid::new_v4())));
    let mut file = File::create_new(&part.0).map_err(|_| DISK)?;
    file.write_all(data).map_err(|_| DISK)?;
    drop(file);
    fs::rename(&part.0, path).map_err(|_| DISK)
}

pub(super) fn cleanup(root: &Path, installed: &str) {
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let abandoned = name
            .strip_suffix(".part")
            .is_some_and(|id| Uuid::parse_str(id).is_ok())
            && entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age.as_secs() > 86400);
        let obsolete = name
            .strip_prefix("Audnext-Desktop-")
            .and_then(|s| s.split_once('-'))
            .is_some_and(|(version, ending)| {
                matches!(
                    ending,
                    "Windows-x64-Setup.exe" | "Windows-x64.zip" | "macOS-arm64.zip"
                ) && audnext_site::releases::is_newer(version, installed) == Some(false)
            });
        if abandoned || obsolete {
            let _ = fs::remove_file(entry.path());
        }
    }
}
