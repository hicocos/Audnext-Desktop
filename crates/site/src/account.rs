//! Reader-only account routes. Paths are fixed or use validated UUIDs.
//! Never forward arbitrary response text or credentials to the UI.
use super::*;
use reqwest::Method;
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Clone, Copy, Default, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}
#[derive(Clone, Copy, Serialize, Deserialize, Eq, PartialEq)]
pub struct Appearance {
    pub theme: Theme,
    pub font_size: u32,
}

#[derive(Deserialize)]
pub struct Account {
    pub username: String,
    pub administrator: bool,
    pub limits: Limits,
    pub avatar_id: Option<Uuid>,
}
#[derive(Deserialize)]
pub struct Limits {
    pub device_limit: u32,
    pub playback_limit: u32,
    pub download_limit: u32,
    #[serde(default)]
    pub download_seconds: u64,
}
#[derive(Deserialize)]
pub struct Device {
    pub device_id: Uuid,
    pub name: String,
    pub created_at: String,
    pub revoked_at: Option<String>,
}
#[derive(Deserialize)]
pub struct Devices {
    pub items: Vec<Device>,
    pub next_cursor: Option<String>,
}
#[derive(Deserialize)]
pub struct Event {
    pub event_id: i64,
    pub action: String,
    pub occurred_at: String,
}
#[derive(Deserialize)]
pub struct Email {
    pub email: Option<String>,
    pub pending_email: Option<String>,
    pub enabled: bool,
    pub delivery_available: bool,
}
#[derive(Deserialize)]
pub struct Pair {
    pub bound: bool,
    pub running: bool,
    pub username: Option<String>,
}
#[derive(Deserialize)]
pub struct Telegram {
    pub revision: i64,
    pub username: Option<String>,
    pub registered_at: String,
    pub subscribed: bool,
    pub schedule: Option<Schedule>,
    #[serde(default)]
    pub series: bool,
    #[serde(default)]
    pub announcements: bool,
    #[serde(default)]
    pub announcements_available: bool,
    #[serde(default)]
    pub leaderboard: bool,
    #[serde(default)]
    pub leaderboard_available: bool,
    pub auto_renew_limit: Option<i64>,
}
#[derive(Deserialize)]
pub struct Schedule {
    pub lead_days: u32,
    pub hour: u32,
    pub end_hour: u32,
    #[serde(default)]
    pub days: Vec<u32>,
}

impl Session {
    pub async fn appearance(&mut self, save: Option<Appearance>) -> Result<Appearance> {
        let prefs = if let Some(value) = save {
            if !(80..=150).contains(&value.font_size) {
                return Err(INVALID_RESPONSE);
            }
            let returned: Appearance = read(
                self.authorized(Method::PUT, "me/preferences", StatusCode::OK, |r| {
                    r.json(&value)
                })
                .await?,
            )
            .await?;
            if returned != value {
                return Err("站点返回的外观与提交内容不一致，请重新读取");
            }
            returned
        } else {
            #[derive(Deserialize)]
            struct Profile {
                preferences: Option<Appearance>,
            }
            self.get::<Profile>("me", &[])
                .await?
                .preferences
                .ok_or("此站点尚未提供外观偏好")?
        };
        if !(80..=150).contains(&prefs.font_size) {
            return Err("站点返回的字号超出范围");
        }
        Ok(prefs)
    }

    pub async fn account(&mut self) -> Result<Account> {
        let value: Account = self.get("me", &[]).await?;
        if !valid_name(&value.username) || value.avatar_id.is_some_and(|v| v.is_nil()) {
            return Err(INVALID_RESPONSE);
        }
        Ok(value)
    }
    pub async fn devices(&mut self, revoked: bool, cursor: &str) -> Result<Devices> {
        if cursor.len() > 2048 {
            return Err(INVALID_RESPONSE);
        }
        let mut params = vec![
            ("limit", "50"),
            ("state", if revoked { "revoked" } else { "active" }),
        ];
        if !cursor.is_empty() {
            params.push(("cursor", cursor));
        }
        let list: Devices = self.get("devices", &params).await?;
        if list.items.len() > 50
            || list
                .items
                .iter()
                .any(|d| d.device_id.is_nil() || d.revoked_at.is_some() != revoked)
            || list
                .next_cursor
                .as_ref()
                .is_some_and(|v| v.is_empty() || v == cursor || v.len() > 2048)
        {
            return Err(INVALID_RESPONSE);
        }
        Ok(list)
    }
    pub async fn revoke_device(&mut self, device: Uuid) -> Result<()> {
        if device.is_nil() || device == self.device_id() {
            return Err("请使用退出登录结束本机会话");
        }
        let reply: Device = read(
            self.change(
                Method::POST,
                &format!("devices/{device}/revoke"),
                StatusCode::OK,
            )
            .await?,
        )
        .await?;
        if reply.device_id != device || reply.revoked_at.is_none() {
            return Err(INVALID_RESPONSE);
        }
        Ok(())
    }
    pub async fn revoke_others(&mut self) -> Result<()> {
        self.change(Method::POST, "me/logout-others", StatusCode::NO_CONTENT)
            .await?;
        Ok(())
    }
    pub async fn security_events(&mut self, before: i64) -> Result<Vec<Event>> {
        let cursor = before.to_string();
        let mut query = Vec::new();
        if before > 0 {
            query.push(("before", cursor.as_str()));
        }
        let page: Vec<Event> = self.get("me/security-events", &query).await?;
        if page.len() > 50
            || page
                .iter()
                .any(|e| e.event_id < 1 || (before > 0 && e.event_id >= before))
        {
            return Err(INVALID_RESPONSE);
        }
        Ok(page)
    }

    pub async fn email(&mut self) -> Result<Email> {
        self.get("me/email", &[]).await
    }
    pub async fn update_email(&mut self, email: Option<&str>, enabled: bool) -> Result<Email> {
        if let Some(s) = email
            && (s.len() > 254 || !s.contains('@') || s.chars().any(char::is_whitespace))
        {
            return Err("请输入有效的邮箱地址");
        }
        let payload = json!({"email":email,"enabled":enabled});
        read(
            self.authorized(Method::PUT, "me/email", StatusCode::OK, |r| {
                r.json(&payload)
            })
            .await?,
        )
        .await
    }
    pub async fn verify_email(&mut self, code: Option<&str>) -> Result<()> {
        if let Some(code) = code {
            if code.len() != 6 || !code.bytes().all(|v| v.is_ascii_digit()) {
                return Err("请输入邮件中的 6 位数字验证码");
            }
            self.authorized(
                Method::POST,
                "me/email/verify",
                StatusCode::NO_CONTENT,
                |r| r.json(&json!({"code":code})),
            )
            .await?;
        } else {
            self.change(Method::POST, "me/email/resend", StatusCode::NO_CONTENT)
                .await?;
        }
        Ok(())
    }
    pub async fn telegram_pair(&mut self) -> Result<Pair> {
        self.get("me/telegram/pair", &[]).await
    }
    pub async fn bind_telegram(&mut self, code: &str, password: &str) -> Result<()> {
        verification::check_code(code)?;
        if password.is_empty() || password.chars().count() > 1024 {
            return Err("请填写站点密码");
        }
        #[derive(Serialize)]
        struct Bind<'a> {
            action: &'static str,
            code: &'a str,
            password: &'a str,
        }
        let payload = Bind {
            action: "bind",
            code,
            password,
        };
        let reply: Value = read(
            self.authorized(Method::POST, "me/telegram/pair", StatusCode::OK, |r| {
                r.json(&payload)
            })
            .await?,
        )
        .await?;
        if reply["bound"] != true {
            return Err(INVALID_RESPONSE);
        }
        Ok(())
    }
    pub async fn telegram_profile(&mut self) -> Result<Telegram> {
        self.get("me/telegram", &[]).await
    }
    pub async fn telegram_setting(&mut self, rev: i64, choice: &str) -> Result<Telegram> {
        let mut body = match choice {
            "off" => json!({"subscribed":false}),
            "once" => json!({"subscribed":true}),
            "series" => json!({"subscribed":true,"series":true}),
            "announce" | "quiet" => json!({"announcements":choice=="announce"}),
            "join" | "leave" => json!({"leaderboard":choice=="join"}),
            "stop" => json!({"auto_renew":false}),
            _ => return Err("未知的订阅选项"),
        };
        body["revision"] = rev.into();
        read(
            self.authorized(Method::PUT, "me/telegram", StatusCode::OK, |r| {
                r.json(&body)
            })
            .await?,
        )
        .await
    }
}

impl Session {
    pub async fn widget(&self, scene: &str) -> Result<Value> {
        self.site.verification(scene).await
    }
    pub async fn avatar(&mut self, id: Uuid) -> Result<Vec<u8>> {
        let r = self
            .change(Method::GET, &format!("me/avatar/{id}"), StatusCode::OK)
            .await?;
        avatar_bytes(r).await
    }
    pub async fn remove_avatar(&mut self) -> Result<()> {
        self.change(Method::DELETE, "me/avatar", StatusCode::NO_CONTENT)
            .await?;
        Ok(())
    }
    pub async fn save_avatar(
        &mut self,
        jpeg: &[u8],
        captcha: Option<&verification::Proof>,
    ) -> Result<Uuid> {
        #[derive(Serialize)]
        struct Permit<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            geetest: Option<&'a verification::Proof>,
        }
        let body = Permit { geetest: captcha };
        let reply: Value = read(
            self.authorized(Method::POST, "me/avatar/authorize", StatusCode::OK, |r| {
                r.json(&body)
            })
            .await?,
        )
        .await?;
        let permit = match reply.get("upload_token") {
            Some(Value::Null) => None,
            Some(Value::String(token)) if valid_token(token) => {
                let mut h = HeaderValue::from_str(token).map_err(|_| INVALID_RESPONSE)?;
                h.set_sensitive(true);
                Some(h)
            }
            _ => return Err("无法确认头像上传权限，请重新验证"),
        };
        if jpeg.is_empty() || jpeg.len() > 128 * 1024 {
            return Err("头像文件大小不符合要求");
        }
        #[derive(Deserialize)]
        struct Uploaded {
            avatar_id: Uuid,
        }
        let result: Uploaded = read(
            self.authorized(Method::PUT, "me/avatar", StatusCode::OK, |r| {
                let r = r.header(reqwest::header::CONTENT_TYPE, "image/jpeg");
                let r = if let Some(header) = &permit {
                    r.header("X-Avatar-Upload", header.clone())
                } else {
                    r
                };
                r.body(jpeg.to_vec())
            })
            .await?,
        )
        .await?;
        if result.avatar_id.is_nil() {
            return Err(INVALID_RESPONSE);
        }
        Ok(result.avatar_id)
    }
}

/// A small read for the navigation rail. Older sites need not expose the
/// account-management limits for the signed-in name to be usable.
#[derive(Deserialize)]
pub struct Identity {
    pub username: String,
    pub avatar_id: Option<Uuid>,
}

impl media::MediaReader<'_> {
    pub async fn identity(&self) -> Result<Identity> {
        let response = self
            .media_get("me", StatusCode::OK, false, |r| {
                r.timeout(Duration::from_secs(4))
            })
            .await?;
        let data: Value = self.wait(read(response)).await?;
        let hint = sync::batch_limit(&data).ok();
        let identity: Identity = serde_json::from_value(data).map_err(|_| INVALID_RESPONSE)?;
        if !valid_name(&identity.username) || identity.avatar_id.is_some_and(|id| id.is_nil()) {
            return Err(INVALID_RESPONSE);
        }
        if hint.is_some()
            && let Ok(mut s) = self.account.try_lock()
            && s.is_active()
        {
            s.sync_hint = hint;
        }
        Ok(identity)
    }
    pub async fn avatar(&self, id: Uuid) -> Result<Vec<u8>> {
        if id.is_nil() {
            return Err(INVALID_RESPONSE);
        }
        let response = self
            .media_get(&format!("me/avatar/{id}"), StatusCode::OK, false, |r| {
                r.timeout(Duration::from_secs(4))
            })
            .await?;
        self.wait(avatar_bytes(response)).await
    }
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 128 && !name.chars().any(char::is_control)
}
async fn avatar_bytes(response: Response) -> Result<Vec<u8>> {
    if !response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("image/jpeg"))
    {
        return Err(INVALID_RESPONSE);
    }
    bytes(response, 128 * 1024).await
}
