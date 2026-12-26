//! Register a reader without creating a device, accepting a cookie or signing
//! in. A subsequent sign-in follows the site's full normal login protocol.
use super::{
    verification::{self, Proof},
    *,
};
use icu_properties::{CodePointMapData, props::Script};
use serde::Serialize;
use zeroize::Zeroize;

const CLOSED: &str = "站点未开放注册或注册设置已变化，请重新打开账号服务";

pub struct Policy<'a> {
    pub invite: bool,
    pub email: bool,
    pub bot: Option<&'a str>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub email: String,
    pub invite: String,
    pub telegram: String,
}
impl Drop for Draft {
    fn drop(&mut self) {
        self.email.zeroize();
        self.invite.zeroize();
        self.telegram.zeroize();
    }
}

#[derive(Serialize)]
struct Code<'a> {
    code: &'a str,
}
#[derive(Serialize)]
struct Fields<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    email: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    invite: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    telegram: Option<Code<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    geetest: Option<&'a Proof>,
}
#[derive(Serialize)]
struct Join<'a> {
    #[serde(flatten)]
    fields: Fields<'a>,
    username: &'a str,
    password: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    email_code: Option<&'a str>,
}

fn valid_invite(code: &str) -> bool {
    if code.len() == 43 {
        return code
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'));
    }
    if code.len() > 32 {
        return false;
    }
    let mut count = 0;
    for c in code.bytes() {
        if c == b'-' || c.is_ascii_whitespace() {
            continue;
        }
        if !matches!(c.to_ascii_uppercase(),b'2'..=b'9'|b'A'..=b'H'|b'J'..=b'N'|b'P'..=b'Z') {
            return false;
        }
        count += 1;
    }
    matches!(count, 10 | 12)
}

pub fn validate_username(username: &str) -> Result<()> {
    if username.trim() != username
        || !(6..=128).contains(&username.chars().count())
        || username.contains(['\0', '\n', '\r'])
    {
        return Err("请在登录页填写 6 至 128 个字符的用户名");
    }
    if has_han(username) {
        return Err("注册用户名不能包含汉字");
    }
    Ok(())
}
fn has_han(value: &str) -> bool {
    let scripts = CodePointMapData::<Script>::new();
    value.chars().any(|c| scripts.get(c) == Script::Han)
}

impl Site {
    pub fn registration(&self) -> Option<Policy<'_>> {
        if self.rules.maintenance || self.rules.setup_required {
            return None;
        }
        let invite = match self.rules.registration.as_deref()? {
            "open" => false,
            "invite" => true,
            _ => return None,
        };
        let bot = self.rules.telegram_bot.as_deref();
        if bot.is_some_and(|name| !verification::bot_name(name)) {
            return None;
        }
        Some(Policy {
            invite,
            email: self.rules.registration_email_required,
            bot,
        })
    }
    pub fn check_registration(&self, username: &str, draft: &Draft) -> Result<()> {
        let policy = self.registration().ok_or(CLOSED)?;
        validate_username(username)?;
        let invite = draft.invite.trim();
        if policy.invite && invite.is_empty() {
            return Err("请输入站点邀请码");
        }
        if !invite.is_empty() && !valid_invite(invite) {
            return Err("请输入完整的 12 位、10 位或旧版 43 位邀请码");
        }
        let email = draft.email.trim();
        if policy.email {
            if email.len() > 254
                || !email.split_once('@').is_some_and(|(user, domain)| {
                    !user.is_empty() && !domain.is_empty() && !domain.contains('@')
                })
                || email.chars().any(|c| c.is_control() || c.is_whitespace())
            {
                return Err("请填写有效的邮箱地址");
            }
        } else if !email.is_empty() {
            return Err(CLOSED);
        }
        if policy.bot.is_some() {
            verification::check_code(draft.telegram.trim())?
        } else if !draft.telegram.trim().is_empty() {
            return Err(CLOSED);
        }
        Ok(())
    }
    pub async fn register_reader(
        &self,
        username: &str,
        draft: &Draft,
        credentials: Option<(&str, &str)>,
        proof: Option<&Proof>,
    ) -> Result<()> {
        self.check_registration(username, draft)?;
        let policy = self.registration().ok_or(CLOSED)?;
        let fields = Fields {
            email: policy.email.then(|| draft.email.trim()),
            invite: (!draft.invite.trim().is_empty()).then(|| draft.invite.trim()),
            telegram: policy.bot.map(|_| Code {
                code: draft.telegram.trim(),
            }),
            geetest: proof,
        };
        let post = |path: &str| {
            self.http
                .post(format!("{}/api/v1/auth/{path}", self.origin))
                .header(ORIGIN, &self.origin)
        };
        let (request, status) = if let Some((password, code)) = credentials {
            if !(6..=1024).contains(&password.chars().count())
                || password.contains(['\0', '\n', '\r'])
                || has_han(password)
            {
                return Err("密码须为 6 至 1024 个字符，不能包含汉字或换行");
            }
            if policy.email && (code.len() != 6 || !code.bytes().all(|v| v.is_ascii_digit())) {
                return Err("请输入邮件中的 6 位验证码");
            }
            if !policy.email && !code.is_empty() {
                return Err(CLOSED);
            }
            let join = Join {
                fields,
                username,
                password,
                email_code: policy.email.then_some(code),
            };
            (post("join").json(&join), StatusCode::CREATED)
        } else {
            if !policy.email {
                return Err(CLOSED);
            }
            (
                post("registration-code").json(&fields),
                StatusCode::NO_CONTENT,
            )
        };
        let response = checked(self.execute(request).await?, status)
            .await
            .map_err(|e| match e {
                sync::MISSING => "此站点暂不支持注册",
                NEED_LOGIN => "注册信息校验失败，请重新核对",
                _ => e,
            })?;
        if credentials.is_some() {
            #[derive(Deserialize)]
            struct Created {
                user_id: Uuid,
            }
            let created: Created = read(response).await?;
            if created.user_id.is_nil() {
                return Err(INVALID_RESPONSE);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registration_limits_follow_the_site() {
        assert!(validate_username("reader").is_ok());
        assert!(validate_username("abcde").is_err());
        assert!(validate_username("reader汉字").is_err());
        assert!(valid_invite("ABCD-EF23-gh45"));
        assert!(valid_invite("22-3333-4444"));
        assert!(valid_invite(&"Z".repeat(43)));
        assert!(!valid_invite("0000-1234-ABCD"));
        assert!(!valid_invite("12345"));
    }
}
