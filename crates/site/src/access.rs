//! Password-based account services before authentication. These requests
//! have no session, device registration, bearer token, or cookie jar.
use super::{
    membership::{Order, Preview, Receipt, Redeemed, Wallet},
    verification::{Proof, TELEGRAM},
    *,
};
use serde::Serialize;

pub enum Request<'a> {
    Balance,
    Renew(Order),
    Preview(&'a str),
    Confirm(Uuid),
    Recover(&'a str),
}
pub enum Reply {
    Balance(Wallet),
    Renewed(Receipt),
    Quote(Preview),
    Redeemed(Redeemed),
    Recovered,
}

#[derive(Serialize)]
struct Body<'a> {
    username: &'a str,
    password: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    geetest: Option<&'a Proof>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    days: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_points: Option<i64>,
}

impl Site {
    pub async fn account_service(
        &self,
        username: &str,
        password: &str,
        action: Request<'_>,
        geetest: Option<&Proof>,
    ) -> Result<Reply> {
        if self.rules.setup_required || self.rules.maintenance {
            return Err("站点正在初始化或维护");
        }
        let username = username.trim();
        if !(1..=128).contains(&username.chars().count())
            || !(1..=1024).contains(&password.chars().count())
            || username.contains(['\0', '\r', '\n'])
            || password.contains('\0')
        {
            return Err("请输入有效的账号和密码");
        }
        let mut body = Body {
            username,
            password,
            geetest,
            code: None,
            preview_id: None,
            days: None,
            max_points: None,
        };
        let mut expected = StatusCode::OK;
        let mut key = None;
        let path = match action {
            Request::Balance => "membership-points",
            Request::Renew(order) => {
                if order.key.is_nil()
                    || !matches!(order.days, 7 | 30 | 365)
                    || !(1..=9_007_199_254_740_991).contains(&order.max_points)
                {
                    return Err("续期方案已失效，请重新查询");
                }
                key = Some(order.key);
                body.days = Some(order.days);
                body.max_points = Some(order.max_points);
                "renew-membership"
            }
            Request::Preview(code) => {
                let code = code.trim();
                if code.len() > 64 || !code.to_ascii_uppercase().starts_with("R-") {
                    return Err("请输入以 R- 开头的完整续期码");
                }
                body.code = Some(code);
                "renewal-code/preview"
            }
            Request::Confirm(preview) => {
                if preview.is_nil() {
                    return Err(membership::EXPIRED_PREVIEW);
                }
                body.preview_id = Some(preview);
                "renewal-code/confirm"
            }
            Request::Recover(code) => {
                if password.chars().count() < 9 || password.contains(['\r', '\n']) {
                    return Err("新密码至少需要 9 个字符，不能含换行");
                }
                let code = code.trim();
                if code.len() != 43
                    || !code
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
                {
                    return Err("请填写管理员提供的 43 位密码恢复码");
                }
                body.code = Some(code);
                expected = StatusCode::NO_CONTENT;
                "recover"
            }
        };
        let mut request = self
            .http
            .post(format!("{}/api/v1/auth/{path}", self.origin))
            .header(ORIGIN, &self.origin)
            .json(&body);
        if let Some(id) = key {
            request = request.header("Idempotency-Key", id.to_string());
        }
        let response = checked(self.execute(request).await?, expected)
            .await
            .map_err(|e| match e {
                NEED_LOGIN if matches!(action, Request::Recover(_)) => {
                    "账号或恢复码无效、已使用或已过期"
                }
                NEED_LOGIN => "账号或密码不正确，或已超出站点允许的续期时间",
                TELEGRAM => "请先按站点要求完成 Telegram 绑定后再续期",
                sync::MISSING if matches!(action, Request::Recover(_)) => {
                    "账号或恢复码无效，请联系管理员"
                }
                sync::MISSING => "此站点暂不支持该登录前服务",
                _ => e,
            })?;
        match action {
            Request::Balance => Ok(Reply::Balance(read(response).await?)),
            Request::Renew(order) => {
                let receipt = read(response).await?;
                if !order.matches(&receipt) {
                    return Err("续期回执不匹配，请先核对余额和期限");
                }
                Ok(Reply::Renewed(receipt))
            }
            Request::Preview(_) => Ok(Reply::Quote(read::<Preview>(response).await?.validated()?)),
            Request::Confirm(_) => Ok(Reply::Redeemed(
                read::<Redeemed>(response).await?.validated()?,
            )),
            Request::Recover(_) => Ok(Reply::Recovered),
        }
    }
}
