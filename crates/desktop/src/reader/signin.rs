//! Interactive login stays tied to one origin, selected account, LAN grant
//! and registered device. No user secret is passed to the widget.
use super::*;
use audnext_site::verification::{self, CAPTCHA, Proof, TELEGRAM};
use std::{ffi::CString, time::Instant};
use zeroize::Zeroizing;

const EXPIRED: &str = "这次验证已结束，请重新登录";
pub(super) struct Attempt {
    site: Site,
    username: Zeroizing<String>,
    password: Zeroizing<String>,
    telegram: Option<Zeroizing<String>>,
    vault: Option<Box<Vault>>,
    device: DeviceFile,
    saved: Option<Uuid>,
    remember: bool,
    recent: bool,
    started: Instant,
    step: i32,
    pub(super) prompt: CString,
}
pub(crate) fn widget(config: serde_json::Value) -> Result<CString> {
    let safe = config
        .to_string()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    CString::new(include_str!("verification.html").replace("__PUBLIC_OPTIONS__", &safe))
        .map_err(|_| "无法准备人机验证")
}
impl Reader {
    pub fn cancel_login(&mut self) {
        self.access = None;
        self.attempt = None;
    }
    pub fn prompt(&self) -> Option<&std::ffi::CStr> {
        self.attempt.as_ref().map(|v| v.prompt.as_c_str())
    }
    pub fn begin_login(
        &mut self,
        address: &str,
        username: &str,
        password: &str,
        remember: bool,
        recent: bool,
        network: u64,
    ) -> Result<i32> {
        self.cancel_login();
        if self.active() {
            return Err("请先退出当前账号");
        }
        self.discard_expired();
        let vault = Vault::open(remember)?;
        let site = if address.trim().starts_with("http://") {
            if remember {
                return Err("未加密的站点不能使用自动登录");
            }
            self.rt
                .block_on(Site::connect_local(address.trim(), network))?
        } else {
            self.rt.block_on(Site::connect(address.trim()))?
        };
        let mut device = DeviceFile::open(site.origin(), username)?;
        let saved = device.id()?;
        let attempt = Attempt {
            site,
            username: Zeroizing::new(username.into()),
            password: Zeroizing::new(password.into()),
            telegram: None,
            vault,
            device,
            saved,
            remember,
            recent,
            started: Instant::now(),
            step: 0,
            prompt: CString::default(),
        };
        self.submit_login(attempt, None)
    }
    pub fn verify_login(&mut self, step: i32, raw: &str) -> Result<i32> {
        let mut a = self.attempt.take().ok_or(EXPIRED)?;
        if a.step != step || a.started.elapsed() > Duration::from_secs(180) || self.active() {
            return Err(EXPIRED);
        }
        let proof = match step {
            2 => {
                verification::check_code(raw)?;
                a.telegram = Some(Zeroizing::new(raw.into()));
                None
            }
            3 => Some(Proof::parse(raw)?),
            _ => return Err(EXPIRED),
        };
        self.submit_login(a, proof.as_ref())
    }

    fn submit_login(&mut self, mut a: Attempt, proof: Option<&Proof>) -> Result<i32> {
        let reply = self.rt.block_on(a.site.login_verified(
            &a.username,
            &a.password,
            a.saved,
            a.telegram.as_ref().map(|s| s.as_str()),
            proof,
        ));
        let mut session = match reply {
            Err(DEVICE_CONFLICT) if a.saved.is_some() => {
                a.device.save(None)?;
                return Err(DEVICE_CONFLICT);
            }
            Err(TELEGRAM) if a.telegram.is_none() => {
                let who = a
                    .site
                    .telegram_bot()
                    .map(|v| format!("@{v}"))
                    .unwrap_or_else(|| "本站机器人".into());
                a.step = 2;
                a.prompt=CString::new(format!("请向 {who} 私聊获取 12 位绑定码。提交后会把该 Telegram 账号绑定到本次登录的站点账号，请只使用自己的绑定码。")).map_err(|_|EXPIRED)?;
                self.attempt = Some(a);
                return Ok(2);
            }
            Err(CAPTCHA) if proof.is_none() => {
                let options = self.rt.block_on(a.site.verification("login"))?;
                a.step = 3;
                a.prompt = widget(options)?;
                self.attempt = Some(a);
                return Ok(3);
            }
            Err("账号服务期已满") => {
                return Err("账号已到期。请点「续期与找回」，使用积分或续期码续期。");
            }
            Err(e) => return Err(e),
            Ok(s) => s,
        };
        if a.saved.is_none()
            && let Err(e) = a.device.save(Some(session.device_id()))
        {
            self.rt.block_on(session.logout())?;
            return Err(e);
        }
        if let Some(vault) = a.vault {
            let result = if a.remember {
                session.remember(vault)
            } else {
                vault.clear()
            };
            if let Err(e) = result {
                let _ = self.rt.block_on(session.logout());
                return Err(e);
            }
        }
        if a.recent
            && let Err(e) = panels::Account::remember(&session, &a.username)
        {
            let _ = self.rt.block_on(session.logout());
            return Err(e);
        }
        self.attach(session, false)?;
        Ok(1)
    }
}
