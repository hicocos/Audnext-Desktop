//! HTTPS site sessions shared by both native clients and the diagnostic CLI.
pub mod access;
pub mod account;
mod books;
pub mod collections;
pub mod download;
pub mod export;
pub mod inbox;
pub mod lan;
pub mod library;
pub mod media;
pub mod membership;
pub mod presence;
pub mod records;
pub mod registration;
pub mod releases;
mod session;
pub mod share;
pub mod skip;
pub mod sync;
pub mod verification;
pub use books::{Book, Books, Contributor, Entity, Home, HomeGroup, Library, Section};
use cookie::{Cookie, time::OffsetDateTime};
use reqwest::{
    Client, Response, StatusCode, Url,
    header::{COOKIE, HeaderMap, HeaderValue, ORIGIN, SET_COOKIE},
};
use serde::{Deserialize, de::DeserializeOwned};
pub use session::{LoginStore, PasswordChange, Session};
use std::time::Duration;
use uuid::Uuid;

const ACCESS: &str = "__Secure-audiobook-access";
const REFRESH: &str = "__Secure-audiobook-refresh";
const BAD_SESSION: &str = "站点返回的会话不匹配";
const NETWORK: &str = "HTTPS 请求失败，请检查站点地址、证书和网络";
const TRANSPORT: &str = "站点连接中断，请检查网络";
const INCOMPLETE_RESPONSE: &str = "站点响应不完整，请稍后重试";
const TEMPORARY: &str = "站点暂时不可用，请稍后重试";
fn transport_error(error: reqwest::Error) -> &'static str {
    use std::{error::Error, io::ErrorKind as Kind};
    // Only definite network outages can authorize an offline substitution.
    // TLS negotiation and certificate errors are deliberately not inferred
    // from a generic reqwest connection failure or a server message.
    let mut unavailable = error.is_timeout();
    let mut src = error.source();
    while let Some(cause) = src {
        // The peer may disappear after accepting the request but before
        // finishing its headers. A TLS close_notify yields IncompleteMessage,
        // an abrupt socket close yields UnexpectedEof. Neither is evidence
        // for offline access, or a reason to retry a failed TLS handshake.
        if !error.is_connect()
            && cause
                .downcast_ref::<hyper::Error>()
                .is_some_and(hyper::Error::is_incomplete_message)
        {
            return INCOMPLETE_RESPONSE;
        }
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            match io.kind() {
                Kind::InvalidData | Kind::PermissionDenied | Kind::InvalidInput => return NETWORK,
                Kind::UnexpectedEof if !error.is_connect() => return INCOMPLETE_RESPONSE,
                Kind::ConnectionRefused
                | Kind::NetworkUnreachable
                | Kind::NotConnected
                | Kind::HostUnreachable
                | Kind::TimedOut => unavailable = true,
                Kind::ConnectionReset | Kind::BrokenPipe | Kind::ConnectionAborted
                    if !error.is_connect() =>
                {
                    unavailable = true
                }
                _ => {}
            }
        }
        src = cause.source();
    }
    if unavailable { TRANSPORT } else { NETWORK }
}
pub const BAD_QUERY: &str = "查询无效或分页已变更，请从首页重试";
const INVALID_RESPONSE: &str = "站点返回的数据不符合协议";
const INVALID_ORIGIN: &str = "请输入 HTTPS 站点源地址，仅含协议、主机和可选端口";
pub type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Default, Deserialize)]
pub struct Rules {
    #[serde(default)]
    pub announcement: String,
    pub name: Option<String>,
    #[serde(default)]
    pub site_messages: bool,
    #[serde(default)]
    pub presence_state: bool,
    #[serde(default)]
    pub recent_item_sort: bool,
    #[serde(default)]
    pub track_favorites: bool,
    #[serde(default)]
    pub collection_tracks: bool,
    #[serde(default)]
    pub collection_group_moves: bool,
    #[serde(default)]
    pub book_requests: bool,
    pub setup_required: bool,
    pub maintenance: bool,
    pub web_playback: bool,
    pub web_download: Option<bool>,
    pub telegram_service: Option<String>,
    pub telegram_bot: Option<String>,
    pub registration: Option<String>,
    #[serde(default)]
    pub registration_email_required: bool,
    pub geetest: Option<serde_json::Value>,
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
#[derive(Clone, Deserialize, serde::Serialize)]
pub struct Permissions {
    pub play: bool,
    pub download: bool,
}

pub struct Report {
    pub page_size: usize,
    pub first_book: Option<Permissions>,
}

#[derive(Clone)]
pub struct Site {
    origin: String,
    http: Client,
    lan: Option<lan::Grant>,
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

fn valid_token(token: &str) -> bool {
    token.len() == 43
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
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
            || cookie.secure().unwrap_or(false) != name.starts_with("__Secure-")
            || cookie.http_only() != Some(true)
            || cookie.path() != Some(path)
            || !live
            || !valid_token(token)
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
async fn read<T: DeserializeOwned>(response: Response) -> Result<T> {
    let data = bytes(response, 16 * 1024 * 1024).await?;
    serde_json::from_slice(&data).map_err(|_| INVALID_RESPONSE)
}

async fn bytes(mut response: Response, limit: usize) -> Result<Vec<u8>> {
    if response.content_length().is_some_and(|n| n > limit as u64) {
        return Err(INVALID_RESPONSE);
    }
    let mut data = Vec::new();
    let guard = response.extensions().get::<lan::Grant>().cloned();
    let idle = response.extensions().get::<media::ReadIdle>().copied();
    loop {
        // Restart the idle timer after each chunk. A large HLS segment
        // can take longer than this to arrive even on a healthy stream.
        let next = response.chunk();
        let result = match idle {
            Some(limit) => tokio::time::timeout(limit.0, next)
                .await
                .map_err(|_| INCOMPLETE_RESPONSE)?,
            None => next.await,
        };
        // An authenticated response may end mid-body without exposing a
        // socket error. This never authorizes an offline substitution.
        let Some(chunk) = result.map_err(|e| {
            if e.is_body() || e.is_decode() {
                INCOMPLETE_RESPONSE
            } else {
                transport_error(e)
            }
        })?
        else {
            break;
        };
        if let Some(g) = &guard {
            g.check()?;
        }
        if data.len() + chunk.len() > limit {
            return Err("站点返回的数据过大");
        }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

const NEED_LOGIN: &str = "登录已失效，请重新登录";
pub const DEVICE_CONFLICT: &str = "已登记的设备不可用，请再次登录以登记新设备";
const LOGOUT_FAILED: &str = "未能确认站点退出，已清除本机登录信息，请检查站点会话";

async fn checked(response: Response, expected: StatusCode) -> Result<Response> {
    #[derive(Deserialize)]
    struct Problem {
        code: String,
        details: Option<Details>,
    }
    #[derive(Deserialize)]
    struct Details {
        reason: Option<String>,
    }
    let status = response.status();
    if status == expected {
        return Ok(response);
    }
    if status.is_redirection() {
        return Err("站点要求重定向，请直接使用最终的 HTTPS 源地址");
    }
    let retry_after = response
        .headers()
        .contains_key(reqwest::header::RETRY_AFTER);
    let problem = read::<Problem>(response).await.ok();
    let reason = problem
        .as_ref()
        .and_then(|p| p.details.as_ref())
        .and_then(|d| d.reason.as_deref());
    Err(match problem.as_ref().map(|p| p.code.as_str()) {
        Some("GEETEST_REQUIRED") if status == StatusCode::FORBIDDEN => verification::CAPTCHA,
        Some("INVALID_REGISTRATION") => "用户名须为 6 至 128 个字符，密码须为 6 至 1024 个字符",
        Some("REGISTRATION_CLOSED") => "站点已关闭注册",
        Some("REGISTRATION_EMAIL_FAILED") => "注册邮件未能送达，请稍后重试或联系管理员",
        Some("INVITE_REQUIRED") => "此站点需要邀请码",
        Some("INVITE_INVALID") => "邀请码无效，请核对后重试",
        Some("INVITE_USED") => "邀请码已使用。如已完成注册，请直接登录",
        Some("INVITE_REVOKED") => "邀请码已失效，请联系管理员",
        Some("INVITE_DESIGNATED") => "此邀请码仅限指定用户名",
        Some("USERNAME_TAKEN") => "用户名已被使用，请使用已有账号登录或更换用户名",
        Some("EMAIL_CODE_REQUIRED") => "请填写邮箱和验证码",
        Some("INVALID_AVATAR") => "头像图片未通过校验，请重新选择",
        Some("AVATAR_CHANGED") => "头像已变化，请刷新后重试",
        Some("BODY_TOO_LARGE") => "文件或输入内容过大",
        Some("GEETEST_FAILED") => "人机验证失败或已过期，请重新验证",
        Some("GEETEST_UNAVAILABLE" | "GEETEST_CONFIGURATION") => "站点人机验证暂不可用，请稍后再试",
        Some("TELEGRAM_BINDING_REQUIRED") if status == StatusCode::FORBIDDEN => {
            verification::TELEGRAM
        }
        Some("TELEGRAM_PROOF_INVALID") => "Telegram 绑定码无效或已过期，请重新获取",
        Some("TELEGRAM_COMMUNITY_REQUIRED") => "请按站点机器人提示加入指定社群，再重新登录",
        Some("TELEGRAM_COMMUNITY_UNAVAILABLE") => "暂时无法确认社群状态，请稍后再试",
        Some("TELEGRAM_ALREADY_BOUND") => "账号已绑定，请刷新状态",
        Some("TELEGRAM_CONFLICT") => "这个 Telegram 账号已有其他绑定",
        Some("HAN_CHARACTERS_NOT_ALLOWED") => "用户名和密码不能包含汉字",
        Some("CURRENT_PASSWORD_INCORRECT") => "当前密码不正确",
        Some("EMAIL_VERIFICATION_INVALID" | "EMAIL_CODE_INVALID") => "邮箱验证码无效或已过期",
        Some("EMAIL_RESTRICTED") => "站点不接受这个邮箱地址",
        Some("SMTP_DISABLED" | "EMAIL_VERIFICATION_DISABLED") => "站点暂未开启邮件验证",
        Some("REQUEST_DUPLICATE") => "已提交过这本书的求书请求，请查看反馈记录",
        Some("REQUEST_LIMIT") => "有 3 条求书请求尚未处理，请稍后再提交",
        Some("REQUEST_INVALID") => "请核对求书内容与站点要求",
        Some("TELEGRAM_CHANGED") => "Telegram 设置已更新，请刷新后再确认",
        Some("APP_PLAYBACK_REQUIRED" | "MEDIA_CHANNEL_RESTRICTED") => {
            "站点未开放此登录方式的播放权限"
        }
        Some("DIRECT_UNSUPPORTED") => "这本书有音轨无法直放，请在播放设置中改为自动或优先转码",
        Some("PLAYBACK_TARGET_CHANGED") => media::TARGET_CHANGED,
        Some("INVALID_POSITION") => "书签坐标无效或已过期",
        Some("MEDIA_VERSION_CHANGED") => "专辑版本已更新，请重新打开详情",
        Some("SESSION_CLOSED" | "SESSION_SUSPENDED") => "播放会话已结束，请重新播放",
        Some("MEDIA_UNAVAILABLE" | "PREPARATION_FAILED") => "音频暂不可用，请稍后重试",
        Some("RESUME_POSITION_REQUIRED") => "原进度无法映射，请选择章节播放",
        Some("QUOTA_EXCEEDED") if reason == Some("playback") => {
            "播放名额已满，请先停止其他设备播放"
        }
        Some("SYNC_RECEIPT_EXPIRED" | "SYNC_WINDOW_EXPIRED") => sync::ARCHIVED,
        Some("REVISION_MISMATCH" | "CONFLICT_RESOLVED") if status == StatusCode::CONFLICT => {
            sync::CHANGED
        }
        _ if status == StatusCode::NOT_FOUND => sync::MISSING,
        Some("DOWNLOAD_NOT_READY") => {
            "整本下载尚未就绪，可在网页下载已就绪的单集，或联系书库管理员"
        }
        Some("MEDIA_GONE") => "下载文件已失效",
        Some("QUOTA_EXCEEDED") if reason == Some("export_queue") => "站点导出队列已满，请稍后再试",
        Some("QUOTA_EXCEEDED") if reason == Some("active_downloads") => "下载名额已满，请稍后重试",
        Some("REWARD_DAY_CHANGED") => "站点日期已更新，请刷新今日任务",
        Some("REWARD_UNAVAILABLE") => "这项积分奖励暂不可用",
        Some("LISTENING_GOAL_NOT_MET") => "今日已同步听时尚未达标，请稍后刷新",
        Some("INSUFFICIENT_POINTS") => membership::INSUFFICIENT,
        Some("POINTS_BALANCE_LIMIT") => "积分余额已达站点上限",
        Some("POINTS_DISABLED") => membership::DISABLED,
        Some("POINTS_PRICE_CHANGED") => membership::PRICE_CHANGED,
        Some("RENEWAL_CODE_FORMAT") => "续期码格式不正确",
        Some("RENEWAL_CODE_INVALID") => "此续期码不可用或不适用于本账号",
        Some("RENEWAL_USER_LIMIT") => "此账号已达兑换次数上限",
        Some("RENEWAL_PREVIEW_CHANGED") => membership::EXPIRED_PREVIEW,
        Some("MEMBERSHIP_PERMANENT") => membership::PERMANENT,
        Some("MEMBERSHIP_EXPIRED") => "账号服务期已满",
        Some("QUOTA_EXCEEDED") if reason == Some("devices") => {
            "设备名额已满，请在网页登录页替换已退出的设备，或联系管理员"
        }
        Some("STATE_CONFLICT") if status == StatusCode::CONFLICT => DEVICE_CONFLICT,
        _ if status == StatusCode::UNAUTHORIZED => NEED_LOGIN,
        _ if status == StatusCode::FORBIDDEN => "站点拒绝访问",
        _ if status == StatusCode::TOO_MANY_REQUESTS => "请求过于频繁，请稍后再试",
        _ if status == StatusCode::BAD_REQUEST => BAD_QUERY,
        Some("SITE_MAINTENANCE") => "站点维护中，请稍后重试",
        _ if matches!(status.as_u16(), 408 | 502 | 503 | 504) && !retry_after => TEMPORARY,
        _ if status.is_server_error() => "站点服务异常，请稍后再试",
        _ => "站点请求未成功，请核对站点和设备信息",
    })
}

async fn send(request: reqwest::RequestBuilder) -> Result<Response> {
    checked(request.send().await.map_err(|_| NETWORK)?, StatusCode::OK).await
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
            lan: None,
            rules,
        })
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// The original one-shot CLI keeps requiring an explicitly registered device.
    pub async fn inspect(&self, username: &str, password: &str, device_id: Uuid) -> Result<Report> {
        let mut session = self.login(username, password, Some(device_id)).await?;
        let result = session.inspect().await;
        session.logout().await?;
        result
    }
}

impl Session {
    async fn inspect(&mut self) -> Result<Report> {
        let page: Page = self.get("items?limit=20&has_audio=true", &[]).await?;
        let first_book = if let Some(first) = page.items.first() {
            let detail: Detail = self.get(&format!("items/{}", first.item_id), &[]).await?;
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
