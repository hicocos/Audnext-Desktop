use super::*;
use cookie::time::format_description::well_known::Rfc3339;
use reqwest::Method;
use zeroize::Zeroizing;

/// Implementations keep an exclusive lock for the lifetime of a remembered
/// session. The serialized bytes contain a one-use secret, never log them.
pub trait LoginStore: Send + Sync {
    fn load(&self) -> Result<Zeroizing<Vec<u8>>>;
    fn save(&self, bytes: &[u8]) -> Result<()>;
    fn clear(&self) -> Result<()>;
}

#[derive(serde::Serialize, Deserialize)]
struct Saved<'a> {
    origin: &'a str,
    user: Uuid,
    device: Uuid,
    until: i64,
    refresh: &'a str,
}

const ROTATION_FAILED: &str = "会话续期失败，请重新登录";

#[derive(Deserialize)]
struct Identity {
    transport: String,
    user_id: Uuid,
    device: Device,
    access_expires_at: String,
    refresh_expires_at: String,
}

#[derive(Deserialize)]
struct Device {
    device_id: Uuid,
}

struct Tokens {
    user: Uuid,
    device: Uuid,
    access: HeaderValue,
    refresh: HeaderValue,
    expires: OffsetDateTime,
    until: i64,
}

/// Only the owner of this session can send or rotate credentials. The native
/// callers keep it on one serialized background queue. No shared cookie jar.
pub struct Session {
    pub(super) library: Option<Uuid>,
    pub(super) no_totals: bool,
    pub(super) sync_hint: Option<usize>,
    pub(super) site: Site,
    tokens: Tokens,
    live: bool,
    store: Option<Box<dyn LoginStore>>,
}

/// Keep the form borrowed and validate before interrupting playback.
#[derive(serde::Serialize)]
pub struct PasswordChange<'a> {
    current_password: &'a str,
    new_password: &'a str,
}

impl<'a> PasswordChange<'a> {
    pub fn new(current_password: &'a str, new_password: &'a str) -> Result<Self> {
        use icu_properties::{CodePointMapData, props::Script};
        if !(1..=1024).contains(&current_password.chars().count())
            || current_password.contains('\0')
        {
            return Err("请输入当前密码");
        }
        if !(12..=1024).contains(&new_password.chars().count()) {
            return Err("新密码应为 12 至 1024 个字符");
        }
        if new_password == current_password {
            return Err("请使用与当前密码不同的新密码");
        }
        let scripts = CodePointMapData::<Script>::new();
        if new_password.contains(['\r', '\n', '\0'])
            || new_password.chars().any(|c| scripts.get(c) == Script::Han)
        {
            return Err("新密码不能包含汉字、换行或空字符");
        }
        Ok(Self {
            current_password,
            new_password,
        })
    }
}

impl Site {
    pub async fn login(
        &self,
        username: &str,
        password: &str,
        device: Option<Uuid>,
    ) -> Result<Session> {
        self.login_verified(username, password, device, None, None)
            .await
    }
    pub async fn login_verified(
        &self,
        username: &str,
        password: &str,
        device: Option<Uuid>,
        code: Option<&str>,
        proof: Option<&verification::Proof>,
    ) -> Result<Session> {
        if self.rules.setup_required || self.rules.maintenance {
            return Err("站点正在初始化或维护");
        }
        let username = username.trim();
        if !(1..=128).contains(&username.chars().count())
            || !(1..=1024).contains(&password.chars().count())
            || username.contains('\0')
            || password.contains('\0')
        {
            return Err("请输入有效的账号和密码");
        }
        #[derive(serde::Serialize)]
        struct Code<'a> {
            code: &'a str,
        }
        #[derive(serde::Serialize)]
        struct Login<'a> {
            transport: &'static str,
            device_name: &'static str,
            username: &'a str,
            password: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            device_id: Option<Uuid>,
            #[serde(skip_serializing_if = "Option::is_none")]
            telegram: Option<Code<'a>>,
            #[serde(skip_serializing_if = "Option::is_none")]
            geetest: Option<&'a verification::Proof>,
        }
        if let Some(c) = code {
            verification::check_code(c)?;
        }
        let body = Login {
            transport: "web",
            device_name: "Audnext Desktop",
            username,
            password,
            device_id: device,
            telegram: code.map(|code| Code { code }),
            geetest: proof,
        };
        let response = self
            .send(
                self.http
                    .post(format!("{}/api/v1/auth/login", self.origin))
                    .header(ORIGIN, &self.origin)
                    .json(&body),
            )
            .await
            .map_err(|e| {
                if e == NEED_LOGIN {
                    "登录失败，请核对账号和密码"
                } else {
                    e
                }
            })?;
        let tokens = self.tokens(response, None, device).await?;
        Ok(Session {
            site: self.clone(),
            tokens,
            live: true,
            library: None,
            no_totals: false,
            sync_hint: None,
            store: None,
        })
    }

    async fn tokens(
        &self,
        response: Response,
        user: Option<Uuid>,
        device: Option<Uuid>,
    ) -> Result<Tokens> {
        let name = |s: &'static str| {
            if self.lan.is_some() {
                s.trim_start_matches("__Secure-")
            } else {
                s
            }
        };
        let access = credential(response.headers(), name(ACCESS), "/api/v1")?;
        let parsed = async {
            let refresh = credential(response.headers(), name(REFRESH), "/api/v1/auth/refresh")?;
            let identity: Identity = read(response).await?;
            let expires = OffsetDateTime::parse(&identity.access_expires_at, &Rfc3339)
                .map_err(|_| BAD_SESSION)?;
            let until = OffsetDateTime::parse(&identity.refresh_expires_at, &Rfc3339)
                .map_err(|_| BAD_SESSION)?;
            if identity.transport != "web"
                || user.is_some_and(|id| id != identity.user_id)
                || device.is_some_and(|id| id != identity.device.device_id)
                || identity.user_id.is_nil()
                || identity.device.device_id.is_nil()
                || expires <= OffsetDateTime::now_utc()
                || until <= OffsetDateTime::now_utc()
            {
                return Err(BAD_SESSION);
            }
            Ok(Tokens {
                user: identity.user_id,
                device: identity.device.device_id,
                access: access.clone(),
                refresh,
                expires,
                until: until.unix_timestamp(),
            })
        }
        .await;
        // The server may have issued usable credentials even if its JSON is malformed.
        if parsed.is_err() {
            self.end(&access).await?;
        }
        parsed
    }

    async fn end(&self, access: &HeaderValue) -> Result<()> {
        let response = self
            .execute(
                self.http
                    .post(format!("{}/api/v1/auth/logout", self.origin))
                    .header(ORIGIN, &self.origin)
                    .header(COOKIE, access)
                    .timeout(Duration::from_secs(5)),
            )
            .await;
        if response.is_ok_and(|r| r.status() == StatusCode::NO_CONTENT) {
            Ok(())
        } else {
            Err(LOGOUT_FAILED)
        }
    }
}

impl Session {
    fn write_credential(&self, store: &dyn LoginStore) -> Result<()> {
        let refresh = self
            .tokens
            .refresh
            .to_str()
            .ok()
            .and_then(|s| s.strip_prefix(REFRESH))
            .and_then(|s| s.strip_prefix('='))
            .filter(|s| valid_token(s))
            .ok_or(BAD_SESSION)?;
        let saved = Saved {
            origin: self.site.origin(),
            user: self.tokens.user,
            device: self.tokens.device,
            until: self.tokens.until,
            refresh,
        };
        let bytes = Zeroizing::new(serde_json::to_vec(&saved).map_err(|_| BAD_SESSION)?);
        store.save(&bytes)
    }

    /// Called before handing the session to any download, audio or sync worker.
    pub fn remember(&mut self, store: Box<dyn LoginStore>) -> Result<()> {
        if !self.live || self.store.is_some() || self.site.lan.is_some() {
            return Err(BAD_SESSION);
        }
        store.clear()?;
        self.write_credential(store.as_ref())?;
        self.store = Some(store);
        Ok(())
    }

    pub fn remembered(&self) -> bool {
        self.live && self.store.is_some()
    }

    /// Compare the identity without consuming or exposing a one-time refresh token.
    pub fn saved_for(
        store: &dyn LoginStore,
        origin: &str,
        user: Uuid,
        device: Uuid,
    ) -> Result<bool> {
        let data = store.load()?;
        let saved: Saved<'_> = serde_json::from_slice(&data).map_err(|_| BAD_SESSION)?;
        Ok(saved.origin == origin && saved.user == user && saved.device == device)
    }

    pub async fn restore(store: Box<dyn LoginStore>) -> Result<Self> {
        let data = store.load()?;
        let saved: Saved<'_> = match serde_json::from_slice::<Saved<'_>>(&data) {
            Ok(value)
                if !value.device.is_nil()
                    && !value.user.is_nil()
                    && valid_token(value.refresh)
                    && value.until > OffsetDateTime::now_utc().unix_timestamp()
                    && origin(value.origin).is_ok_and(|o| o == value.origin) =>
            {
                value
            }
            _ => {
                store.clear()?;
                return Err(NEED_LOGIN);
            }
        };
        // A cold start without connectivity can still use the offline library.
        // Check the site before consuming a saved, single-use refresh token.
        let site = Site::connect(saved.origin).await?;
        if site.rules.setup_required || site.rules.maintenance {
            return Err("站点正在初始化或维护");
        }
        let mut refresh = HeaderValue::from_str(&format!("{REFRESH}={}", saved.refresh))
            .map_err(|_| BAD_SESSION)?;
        refresh.set_sensitive(true);
        store.clear()?;
        let tokens = site
            .refresh(&refresh, saved.user, saved.device, saved.until)
            .await?;
        let mut session = Self {
            site,
            tokens,
            live: true,
            library: None,
            no_totals: false,
            sync_hint: None,
            store: None,
        };
        if let Err(e) = session.write_credential(store.as_ref()) {
            let _ = session.logout().await;
            return Err(e);
        }
        session.store = Some(store);
        Ok(session)
    }

    pub fn download_channel(&self) -> bool {
        self.site.rules.web_download != Some(false)
            && self.site.rules.web_playback
            && !self.site.rules.setup_required
            && !self.site.rules.maintenance
    }
    pub fn web_playback(&self) -> bool {
        self.site.rules.web_playback
    }
    pub fn identity(&self) -> (&str, Uuid, Uuid) {
        (self.site.origin(), self.tokens.user, self.tokens.device)
    }

    pub fn device_id(&self) -> Uuid {
        self.tokens.device
    }
    pub fn is_active(&self) -> bool {
        self.live
    }

    async fn rotate(&mut self) -> Result<()> {
        // A timed-out rotation may already have consumed the old cookie.
        // Never replay it, or mix an old device with a new identity.
        self.live = false;
        if let Some(store) = &self.store {
            store.clear()?;
        }
        self.tokens = self
            .site
            .refresh(
                &self.tokens.refresh,
                self.tokens.user,
                self.tokens.device,
                self.tokens.until,
            )
            .await?;
        if let Some(store) = &self.store
            && let Err(e) = self.write_credential(store.as_ref())
        {
            let _ = self.site.end(&self.tokens.access).await;
            return Err(e);
        }
        self.live = true;
        Ok(())
    }

    // Refresh cookies are single use. Many read-only media GETs can observe
    // the same expired access cookie. Only the first rejection of that exact
    // cookie may rotate the session, even when replies arrive out of order.
    async fn authorize(&mut self, rejected: Option<&HeaderValue>, retried: bool) -> Result<bool> {
        if !self.live {
            return Err(NEED_LOGIN);
        }
        if self.network_state() < 0 {
            return Err(lan::PAUSED);
        }
        if let Some(access) = rejected {
            if access != self.tokens.access {
                return Ok(true);
            }
            if retried {
                self.live = false;
                if let Some(store) = self.store.take() {
                    store.clear()?;
                }
                return Err(NEED_LOGIN);
            }
        } else if self.tokens.expires > OffsetDateTime::now_utc() + Duration::from_secs(45) {
            return Ok(false);
        }
        self.rotate().await?;
        Ok(true)
    }

    pub(super) async fn authorized(
        &mut self,
        method: Method,
        path: &str,
        expected: StatusCode,
        configure: impl Fn(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
    ) -> Result<Response> {
        let mut rotated = self.authorize(None, false).await?;
        loop {
            let mut req = self
                .site
                .http
                .request(
                    method.clone(),
                    format!("{}/api/v1/{path}", self.site.origin),
                )
                .header(COOKIE, &self.tokens.access);
            if method != Method::GET {
                req = req.header(ORIGIN, &self.site.origin);
            }
            let response = self.site.execute(configure(req)).await?;
            if response.status() == StatusCode::UNAUTHORIZED {
                let access = self.tokens.access.clone();
                rotated = self.authorize(Some(&access), rotated).await?;
                continue;
            }
            return checked(response, expected).await;
        }
    }

    pub(super) async fn get<T: DeserializeOwned>(
        &mut self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T> {
        read(
            self.authorized(Method::GET, path, StatusCode::OK, |r| {
                if query.is_empty() { r } else { r.query(query) }
            })
            .await?,
        )
        .await
    }

    pub(super) async fn change(
        &mut self,
        method: Method,
        path: &str,
        status: StatusCode,
    ) -> Result<Response> {
        self.authorized(method, path, status, |r| r).await
    }

    /// A successful change invalidates every session on the server. Do not
    /// attempt a second logout or remove the device registration.
    pub async fn change_password(&mut self, change: &PasswordChange<'_>) -> Result<()> {
        self.authorized(Method::POST, "me/password", StatusCode::NO_CONTENT, |r| {
            r.json(change)
        })
        .await
        .map_err(|e| match e {
            NETWORK | TRANSPORT | INCOMPLETE_RESPONSE | TEMPORARY => {
                "无法确认密码是否已修改，请先检查网络并尝试用新密码登录"
            }
            _ => e,
        })?;
        self.live = false;
        if let Some(store) = self.store.take() {
            store
                .clear()
                .map_err(|_| "密码已修改，但本机自动登录凭据清除失败，请使用新密码重新登录")?;
        }
        Ok(())
    }

    /// Consumes both cookies even when the site is unreachable.
    pub async fn logout(mut self) -> Result<()> {
        let cleared = self.store.take().map(|s| s.clear()).transpose();
        if self.live && self.tokens.expires <= OffsetDateTime::now_utc() {
            self.rotate().await.map_err(|_| LOGOUT_FAILED)?;
        }
        let ended = self.site.end(&self.tokens.access).await;
        cleared?;
        ended
    }
}

impl media::MediaReader<'_> {
    // Interactive reads can overlap media transfers. Only authentication,
    // including persistence of a replacement cookie, needs the session lock.
    pub(super) async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T> {
        let response = self
            .media_get(path, StatusCode::OK, false, |r| {
                if query.is_empty() { r } else { r.query(query) }
            })
            .await?;
        self.wait(read(response)).await
    }

    // Keep the refresh credential and login store behind the session mutex.
    // A slow thumbnail or audio body should never serialize other requests.
    pub(super) async fn media_get(
        &self,
        path: &str,
        expected: StatusCode,
        conditional: bool,
        configure: impl Fn(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
    ) -> Result<Response> {
        self.shared_request(Method::GET, path, expected, conditional, configure)
            .await
    }

    // Background writes are serialized by their own journal. They need the
    // account mutex for cookie rotation, never for a whole HTTP round trip.
    pub(super) async fn shared_request(
        &self,
        method: Method,
        path: &str,
        expected: StatusCode,
        conditional: bool,
        configure: impl Fn(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
    ) -> Result<Response> {
        let download = expected == StatusCode::PARTIAL_CONTENT
            && path.starts_with("media/")
            && path.contains("/downloads/");
        let mut rejected = None;
        let mut rotated = false;
        loop {
            let (site, access) = {
                let mut session = self.wait(async { Ok(self.account.lock().await) }).await?;
                if download && !session.download_channel() {
                    return Err(download::DENIED);
                }
                // Once rotation begins it must finish and persist the replacement.
                // Never pass this future to wait().
                rotated = session.authorize(rejected.as_ref(), rotated).await?;
                (session.site.clone(), session.tokens.access.clone())
            };
            let mut request = site
                .http
                .request(method.clone(), format!("{}/api/v1/{path}", site.origin))
                .header(COOKIE, &access);
            if method != Method::GET {
                request = request.header(ORIGIN, &site.origin);
            }
            let response = self.response(site.execute(configure(request))).await?;
            if response.status() == StatusCode::UNAUTHORIZED {
                rejected = Some(access);
                continue;
            }
            // A cover denial takes effect at the headers. A stalled error
            // body must not turn it into a timeout with a visible fallback.
            if path.starts_with("media/") && path.contains("/covers/") {
                match response.status() {
                    StatusCode::FORBIDDEN => return Err("站点拒绝访问"),
                    StatusCode::NOT_FOUND => return Err(sync::MISSING),
                    _ => (),
                }
            }
            // Only an If-Range download may return a full representation.
            // Its caller still verifies offset, complete size and ETag.
            if (download && response.status() == StatusCode::OK)
                || (conditional && response.status() == StatusCode::NOT_MODIFIED)
            {
                return Ok(response);
            }
            return self.wait(checked(response, expected)).await;
        }
    }
}

impl Site {
    async fn refresh(
        &self,
        refresh: &HeaderValue,
        user: Uuid,
        device: Uuid,
        until: i64,
    ) -> Result<Tokens> {
        let reply = self
            .send(
                self.http
                    .post(format!("{}/api/v1/auth/refresh", self.origin))
                    .header(ORIGIN, &self.origin)
                    .header(COOKIE, refresh),
            )
            .await
            .map_err(|_| ROTATION_FAILED)?;
        let tokens = self.tokens(reply, Some(user), Some(device)).await?;
        if tokens.until > until {
            let _ = self.end(&tokens.access).await;
            return Err(BAD_SESSION);
        }
        Ok(tokens)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_change_checks_code_points_without_altering_input() {
        let current = "a".repeat(12);
        let valid = "🎧".repeat(12);
        assert!(PasswordChange::new(&current, &valid).is_ok());
        assert!(PasswordChange::new(&current, &"🎧".repeat(11)).is_err());
        assert!(PasswordChange::new(&current, &current).is_err());
        assert!(PasswordChange::new("", &valid).is_err());
        assert!(PasswordChange::new(&current, &"b".repeat(1025)).is_err());
        for bad in ["\0", "\r", "\n", "中", "𠀀"] {
            assert!(PasswordChange::new(&current, &format!("{valid}{bad}")).is_err());
        }
        let spaced = format!(" {valid} ");
        let request = PasswordChange::new(&current, &spaced).unwrap();
        assert_eq!(request.new_password, spaced);
    }
}
