//! Short-lived HTTPS probe of the same Web session used by Audnext for Android.
use cookie::{Cookie, time::OffsetDateTime};
use reqwest::{
    Client, Response, StatusCode, Url,
    header::{COOKIE, HeaderMap, HeaderValue, ORIGIN, SET_COOKIE},
};
use serde::{Deserialize, de::DeserializeOwned};
use std::time::Duration;
use uuid::Uuid;

const ACCESS: &str = "__Secure-audiobook-access";
const REFRESH: &str = "__Secure-audiobook-refresh";
const BAD_SESSION: &str = "站点返回的会话不匹配";
const NETWORK: &str = "HTTPS 请求失败，请检查站点地址、证书和网络";
const INVALID_RESPONSE: &str = "站点返回的数据不符合协议";
const INVALID_ORIGIN: &str = "请输入 HTTPS 站点源地址，仅含协议、主机和可选端口";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Deserialize)]
pub struct Rules {
    pub setup_required: bool,
    pub maintenance: bool,
    pub web_playback: bool,
    pub web_download: Option<bool>,
}

#[derive(Deserialize)]
struct Identity {
    transport: String,
    device: Device,
}

#[derive(Deserialize)]
struct Device {
    device_id: Uuid,
}

#[derive(Deserialize)]
struct Page {
    items: Vec<Summary>,
}

#[derive(Deserialize)]
struct Summary {
    item_id: Uuid,
}

#[derive(Deserialize)]
struct Detail {
    item_id: Uuid,
    permissions: Permissions,
}

/// Reports raw book grants. Availability and site rules are separate checks.
#[derive(Deserialize)]
pub struct Permissions {
    pub play: bool,
    pub download: bool,
}

pub struct Report {
    pub page_size: usize,
    pub first_book: Option<Permissions>,
}

pub struct Site {
    origin: String,
    http: Client,
    pub rules: Rules,
}

fn origin(input: &str) -> Result<String> {
    let url = Url::parse(input).map_err(|_| INVALID_ORIGIN)?;
    let authority = input.strip_prefix("https://").ok_or(INVALID_ORIGIN)?;
    if url.host().is_none()
        || authority
            .strip_suffix('/')
            .unwrap_or(authority)
            .contains(['/', '@', '\\', '?', '#'])
        || input.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(INVALID_ORIGIN);
    }
    Ok(url.origin().ascii_serialization())
}

fn credential(headers: &HeaderMap, name: &str, path: &str) -> Result<HeaderValue> {
    let mut value = None;
    for line in headers.get_all(SET_COOKIE) {
        let cookie =
            Cookie::parse(line.to_str().map_err(|_| BAD_SESSION)?).map_err(|_| BAD_SESSION)?;
        if cookie.name() != name {
            continue;
        }
        let live = match cookie.max_age() {
            Some(age) => age.is_positive(),
            None => cookie
                .expires_datetime()
                .is_some_and(|end| end > OffsetDateTime::now_utc()),
        };
        let token = cookie.value();
        if value.is_some()
            || cookie.domain().is_some()
            || cookie.secure() != Some(true)
            || cookie.http_only() != Some(true)
            || cookie.path() != Some(path)
            || !live
            || token.len() != 43
            || !token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(BAD_SESSION);
        }
        let mut header =
            HeaderValue::from_str(&format!("{name}={token}")).map_err(|_| BAD_SESSION)?;
        header.set_sensitive(true);
        value = Some(header);
    }
    value.ok_or(BAD_SESSION)
}

// Bound memory even for chunked responses. Do not expose server messages,
// malformed JSON, request URLs, or credential values through error output.
async fn read<T: DeserializeOwned>(mut response: Response) -> Result<T> {
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| NETWORK)? {
        if data.len() + chunk.len() > 8 * 1024 * 1024 {
            return Err("站点返回的数据超过探测上限");
        }
        data.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&data).map_err(|_| INVALID_RESPONSE)
}

async fn send(request: reqwest::RequestBuilder) -> Result<Response> {
    #[derive(Deserialize)]
    struct Problem {
        code: String,
    }
    let response = request.send().await.map_err(|_| NETWORK)?;
    let status = response.status();
    if status == StatusCode::OK {
        return Ok(response);
    }
    if status.is_redirection() {
        return Err("站点要求重定向，请直接使用最终的 HTTPS 源地址");
    }
    Err(
        match read::<Problem>(response)
            .await
            .ok()
            .as_ref()
            .map(|p| p.code.as_str())
        {
            Some("GEETEST_REQUIRED") => "站点要求完成极验，当前探测工具不支持",
            Some("TELEGRAM_BINDING_REQUIRED" | "TELEGRAM_COMMUNITY_REQUIRED") => {
                "请先在网页完成 Telegram 验证"
            }
            Some("MEMBERSHIP_EXPIRED") => "账号服务期已满",
            _ if status == StatusCode::UNAUTHORIZED => "凭据无效或已过期",
            _ if status == StatusCode::FORBIDDEN => "站点拒绝访问",
            _ if status == StatusCode::TOO_MANY_REQUESTS => "请求过于频繁，请稍后再试",
            _ => "站点请求未成功，请核对站点和设备信息",
        },
    )
}

impl Site {
    pub async fn connect(input: &str) -> Result<Self> {
        let origin = origin(input)?;
        let http = Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|_| NETWORK)?;
        let rules = read(send(http.get(format!("{origin}/api/v1/site"))).await?).await?;
        Ok(Self {
            origin,
            http,
            rules,
        })
    }

    /// Reuses an existing device. A valid access cookie is used to attempt
    /// logout even if the remaining login response or a later read fails.
    pub async fn inspect(&self, username: &str, password: &str, device_id: Uuid) -> Result<Report> {
        if self.rules.setup_required || self.rules.maintenance {
            return Err("站点正在初始化或维护");
        }
        let response = send(
            self.http
                .post(format!("{}/api/v1/auth/login", self.origin))
                .header(ORIGIN, &self.origin)
                .json(&serde_json::json!({
                    "transport": "web",
                    "device_name": "Audnext Desktop",
                    "device_id": device_id,
                    "username": username,
                    "password": password
                })),
        )
        .await?;
        let access = credential(response.headers(), ACCESS, "/api/v1")?;
        let result = self.books(response, device_id, &access).await;
        let logout = self
            .http
            .post(format!("{}/api/v1/auth/logout", self.origin))
            .header(ORIGIN, &self.origin)
            .header(COOKIE, access)
            .send()
            .await;
        if !logout.is_ok_and(|r| r.status() == StatusCode::NO_CONTENT) {
            return Err("未能确认退出，请在站点检查测试设备会话");
        }
        result
    }

    async fn books(
        &self,
        response: Response,
        device_id: Uuid,
        access: &HeaderValue,
    ) -> Result<Report> {
        // There is no cookie jar or automatic refresh in this one-shot client.
        credential(response.headers(), REFRESH, "/api/v1/auth/refresh")?;
        let identity: Identity = read(response).await?;
        if identity.transport != "web" || identity.device.device_id != device_id {
            return Err(BAD_SESSION);
        }
        let items = format!("{}/api/v1/items", self.origin);
        let page: Page = read(
            send(
                self.http
                    .get(format!("{items}?limit=20&has_audio=true"))
                    .header(COOKIE, access),
            )
            .await?,
        )
        .await?;
        let first_book = if let Some(first) = page.items.first() {
            let detail: Detail = read(
                send(
                    self.http
                        .get(format!("{items}/{}", first.item_id))
                        .header(COOKIE, access),
                )
                .await?,
            )
            .await?;
            if detail.item_id != first.item_id {
                return Err(INVALID_RESPONSE);
            }
            Some(detail.permissions)
        } else {
            None
        };
        Ok(Report {
            page_size: page.items.len(),
            first_book,
        })
    }
}

#[cfg(test)]
mod tests;
