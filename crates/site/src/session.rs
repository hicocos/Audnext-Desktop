use super::*;
use cookie::time::format_description::well_known::Rfc3339;
use reqwest::Method;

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
}

/// Only the owner of this session can send or rotate credentials. The native
/// callers keep it on one serialized background queue. No shared cookie jar.
pub struct Session {
    site: Site,
    tokens: Tokens,
    live: bool,
}

impl Site {
    pub async fn login(
        &self,
        username: &str,
        password: &str,
        device: Option<Uuid>,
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
        let mut body = serde_json::json!({
            "transport":"web", "device_name":"Audnext Desktop",
            "username": username, "password": password,
        });
        if let Some(id) = device {
            body["device_id"] = id.to_string().into();
        }
        let response = send(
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
        })
    }

    async fn tokens(
        &self,
        response: Response,
        user: Option<Uuid>,
        device: Option<Uuid>,
    ) -> Result<Tokens> {
        let access = credential(response.headers(), ACCESS, "/api/v1")?;
        let parsed = async {
            let refresh = credential(response.headers(), REFRESH, "/api/v1/auth/refresh")?;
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
            .http
            .post(format!("{}/api/v1/auth/logout", self.origin))
            .header(ORIGIN, &self.origin)
            .header(COOKIE, access)
            .timeout(Duration::from_secs(5))
            .send()
            .await;
        if response.is_ok_and(|r| r.status() == StatusCode::NO_CONTENT) {
            Ok(())
        } else {
            Err(LOGOUT_FAILED)
        }
    }
}

impl Session {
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
        let response = send(
            self.site
                .http
                .post(format!("{}/api/v1/auth/refresh", self.site.origin))
                .header(ORIGIN, &self.site.origin)
                .header(COOKIE, &self.tokens.refresh),
        )
        .await
        .map_err(|_| "会话续期失败，请重新登录")?;
        self.tokens = self
            .site
            .tokens(response, Some(self.tokens.user), Some(self.tokens.device))
            .await?;
        self.live = true;
        Ok(())
    }

    pub(super) async fn authorized(
        &mut self,
        method: Method,
        path: &str,
        expected: StatusCode,
        configure: impl Fn(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
    ) -> Result<Response> {
        if !self.live {
            return Err(NEED_LOGIN);
        }
        let mut rotated =
            self.tokens.expires <= OffsetDateTime::now_utc() + Duration::from_secs(45);
        if rotated {
            self.rotate().await?;
        }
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
            let response = configure(req).send().await.map_err(|_| NETWORK)?;
            if response.status() == StatusCode::UNAUTHORIZED {
                if rotated {
                    self.live = false;
                    return Err(NEED_LOGIN);
                }
                self.rotate().await?;
                rotated = true;
                continue;
            }
            if expected == StatusCode::PARTIAL_CONTENT
                && response.status() == StatusCode::OK
                && path.starts_with("media/")
                && path.contains("/downloads/")
            {
                return Ok(response);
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

    /// Consumes both cookies even when the site is unreachable.
    pub async fn logout(mut self) -> Result<()> {
        if self.live && self.tokens.expires <= OffsetDateTime::now_utc() {
            self.rotate().await.map_err(|_| LOGOUT_FAILED)?;
        }
        self.site.end(&self.tokens.access).await
    }
}
