//! One auto-login slot per OS profile. The lock spans every rotation, including
//! those from the media and sync threads. No unprotected secret goes to disk.
use audnext_site::{LoginStore, Result};
use std::{
    fs::{self, File},
    io::Write,
    path::PathBuf,
};
use zeroize::Zeroizing;

const STORAGE: &str = "无法访问系统凭据存储，请检查权限或取消勾选自动登录";
const BUSY: &str = "另一窗口正在使用自动登录，请先关闭该窗口";

pub(crate) struct Vault {
    path: PathBuf,
    _lock: File,
}

impl Vault {
    pub fn open(create: bool) -> Result<Option<Box<Self>>> {
        Self::open_slot("login", create)
    }

    pub fn history(create: bool) -> Result<Option<Box<Self>>> {
        Self::open_slot("accounts", create)
    }

    fn open_slot(name: &str, create: bool) -> Result<Option<Box<Self>>> {
        let dir = crate::reader::directory()?.with_file_name(name);
        let path = dir.join("active");
        if !create && !dir.try_exists().map_err(|_| STORAGE)? {
            return Ok(None);
        }
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(&dir).map_err(|_| STORAGE)?;
        if dir.is_symlink() || path.is_symlink() || dir.join(".lock").is_symlink() {
            return Err(STORAGE);
        }
        let lock = File::options()
            .read(true)
            .write(true)
            .truncate(false)
            .create(true)
            .open(dir.join(".lock"))
            .map_err(|_| STORAGE)?;
        lock.try_lock().map_err(|_| BUSY)?;
        if !create && !path.try_exists().map_err(|_| STORAGE)? {
            return Ok(None);
        }
        Ok(Some(Box::new(Self { path, _lock: lock })))
    }

    pub fn present(&self) -> bool {
        self.path.exists()
    }

    fn record(&self) -> Result<Vec<u8>> {
        let meta = fs::symlink_metadata(&self.path).map_err(|_| STORAGE)?;
        if !meta.is_file() || meta.len() > 16384 {
            return Err(STORAGE);
        }
        fs::read(&self.path).map_err(|_| STORAGE)
    }

    fn commit(&self, protected: &[u8]) -> Result<()> {
        let staging = self.path.with_extension("writing");
        if staging.is_symlink() {
            return Err(STORAGE);
        }
        if staging.exists() {
            fs::remove_file(&staging).map_err(|_| STORAGE)?;
        }
        let mut opts = File::options();
        opts.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&staging).map_err(|_| STORAGE)?;
        f.write_all(protected)
            .and_then(|()| f.sync_all())
            .map_err(|_| STORAGE)?;
        drop(f);
        fs::rename(staging, &self.path).map_err(|_| STORAGE)
    }
}

impl LoginStore for Vault {
    fn load(&self) -> Result<Zeroizing<Vec<u8>>> {
        native::unseal(&self.record()?)
    }
    fn save(&self, bytes: &[u8]) -> Result<()> {
        let previous = self.record().ok();
        let protected = native::seal(bytes)?;
        if let Err(e) = self.commit(&protected) {
            let _ = native::erase(&protected);
            return Err(e);
        }
        if let Some(old) = previous {
            let _ = native::erase(&old);
        }
        Ok(())
    }
    fn clear(&self) -> Result<()> {
        if !self.path.try_exists().map_err(|_| STORAGE)? {
            return Ok(());
        }
        let record = self.record();
        fs::remove_file(&self.path).map_err(|_| STORAGE)?;
        native::erase(&record?)
    }
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use security_framework::os::macos::keychain::SecKeychain;
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };
    use uuid::Uuid;
    const SERVICE: &str = "com.audnext.desktop.login.v1";
    fn keychain_error(e: security_framework::base::Error) -> &'static str {
        if std::env::var_os("AUDNEXT_FIXTURE_HOME").is_some() {
            eprintln!("Keychain test OSStatus {}", e.code());
        }
        STORAGE
    }
    fn key(id: &[u8]) -> Result<String> {
        Ok(Uuid::from_slice(id).map_err(|_| STORAGE)?.to_string())
    }
    pub fn seal(bytes: &[u8]) -> Result<Vec<u8>> {
        let _guard = SecKeychain::disable_user_interaction().map_err(keychain_error)?;
        let id = Uuid::new_v4();
        set_generic_password(SERVICE, &id.to_string(), bytes).map_err(keychain_error)?;
        Ok(id.as_bytes().to_vec())
    }
    pub fn unseal(id: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        let _guard = SecKeychain::disable_user_interaction().map_err(keychain_error)?;
        get_generic_password(SERVICE, &key(id)?)
            .map(Zeroizing::new)
            .map_err(keychain_error)
    }
    pub fn erase(id: &[u8]) -> Result<()> {
        let _guard = SecKeychain::disable_user_interaction().map_err(keychain_error)?;
        match delete_generic_password(SERVICE, &key(id)?) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == -25300 => Ok(()), // errSecItemNotFound
            Err(e) => Err(keychain_error(e)),
        }
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    use zeroize::Zeroize;

    fn dpapi(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: bytes.len().try_into().map_err(|_| STORAGE)?,
            pbData: bytes.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };
        // DPAPI uses the current Windows user. Both calls read input synchronously
        // and return a separate allocation owned by the caller on success.
        let ok = unsafe {
            if encrypt {
                CryptProtectData(
                    &input,
                    null(),
                    null(),
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            } else {
                CryptUnprotectData(
                    &input,
                    null_mut(),
                    null(),
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            }
        };
        if ok == 0 || output.pbData.is_null() {
            return Err(STORAGE);
        }
        // SAFETY: cbData is the byte length returned by DPAPI for this allocation.
        let result = unsafe {
            let slice = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
            let owned = slice.to_vec();
            slice.zeroize();
            LocalFree(output.pbData.cast());
            owned
        };
        Ok(result)
    }
    pub fn seal(bytes: &[u8]) -> Result<Vec<u8>> {
        dpapi(bytes, true)
    }
    pub fn unseal(bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        dpapi(bytes, false).map(Zeroizing::new)
    }
    pub fn erase(_: &[u8]) -> Result<()> {
        Ok(())
    }
}

// Diagnostic Linux builds have no native credential provider.
#[cfg(not(any(windows, target_os = "macos")))]
mod native {
    use super::*;
    pub fn seal(_: &[u8]) -> Result<Vec<u8>> {
        Err(STORAGE)
    }
    pub fn unseal(_: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        Err(STORAGE)
    }
    pub fn erase(_: &[u8]) -> Result<()> {
        Ok(())
    }
}
