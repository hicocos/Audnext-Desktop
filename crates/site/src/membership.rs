//! Reader wallet, reward and explicit renewal requests.
use super::*;
use cookie::time::format_description::well_known::Rfc3339;
use reqwest::Method;
use serde::Serialize;

pub const INSUFFICIENT: &str = "当前积分不足";
pub const DISABLED: &str = "站点暂未开启积分";
pub const PRICE_CHANGED: &str = "积分价格已变化，请重新核对";
pub const PERMANENT: &str = "账号已是长期会员";
pub const EXPIRED_PREVIEW: &str = "预览已过期或条件变化，请重新预览并确认";

#[derive(Deserialize, Default)]
pub struct Rewards {
    pub checkin_points: u32,
    pub listen_minutes: u32,
    pub listen_points: u32,
    pub week_discount: u32,
    pub month_discount: u32,
    pub year_discount: u32,
    pub streak_bonus: u32,
    pub weekly_bonus: u32,
}
#[derive(Deserialize)]
pub struct Day {
    pub day: String,
    pub checked_in: bool,
    pub streak: u32,
    pub listened_ms: i64,
    pub listening_claimed: bool,
    #[serde(default)]
    pub week: Vec<u8>,
}
#[derive(Deserialize)]
pub struct Receipt {
    pub idempotency_key: Uuid,
    pub kind: String,
    pub delta: i64,
    pub balance_after: i64,
    pub days: Option<u32>,
    pub membership_expires_at: Option<String>,
    pub created_at: String,
    pub reason: Option<String>,
}
#[derive(Deserialize)]
pub struct Wallet {
    pub enabled: bool,
    pub points_per_day: u32,
    pub balance: i64,
    pub membership_status: String,
    pub membership_expires_at: Option<String>,
    pub grace_ends_at: Option<String>,
    #[serde(default)]
    pub rewards: Rewards,
    pub progress: Option<Day>,
    pub items: Vec<Receipt>,
}
impl Wallet {
    pub fn price(&self, days: u32) -> Option<i64> {
        if !self.enabled
            || !matches!(self.membership_status.as_str(), "active" | "grace")
            || self.membership_expires_at.is_none()
            || self.points_per_day == 0
        {
            return None;
        }
        let discount = match days {
            7 => self.rewards.week_discount,
            30 => self.rewards.month_discount,
            365 => self.rewards.year_discount,
            _ => return None,
        };
        if discount > 90 {
            return None;
        }
        Some(
            (i64::from(days) * i64::from(self.points_per_day) * i64::from(100 - discount) + 99)
                / 100,
        )
    }
}
#[derive(Serialize, Deserialize, Copy, Clone, PartialEq, Eq)]
pub struct Order {
    #[serde(rename = "id")]
    pub key: Uuid,
    pub days: u32,
    pub max_points: i64,
}
impl Order {
    pub fn matches(self, r: &Receipt) -> bool {
        self.key == r.idempotency_key
            && r.days == Some(self.days)
            && r.kind == "renew"
            && self.max_points > 0
            && (-self.max_points..0).contains(&r.delta)
            && valid_expiry(r.days, r.membership_expires_at.as_deref())
    }
}
#[derive(Deserialize)]
pub struct Preview {
    pub preview_id: Uuid,
    pub valid_until: String,
    pub previous_expiry: String,
    pub days: Option<u32>,
    pub membership_expires_at: Option<String>,
}
#[derive(Deserialize)]
pub struct Redeemed {
    pub days: Option<u32>,
    pub membership_expires_at: Option<String>,
    pub redeemed_at: String,
}
fn valid_expiry(days: Option<u32>, end: Option<&str>) -> bool {
    match (days, end) {
        (None, None) => true,
        (Some(n), Some(end)) if n > 0 => OffsetDateTime::parse(end, &Rfc3339).is_ok(),
        _ => false,
    }
}
impl Preview {
    pub(crate) fn validated(self) -> Result<Self> {
        if self.preview_id.is_nil()
            || !valid_expiry(self.days, self.membership_expires_at.as_deref())
            || OffsetDateTime::parse(&self.valid_until, &Rfc3339).is_err()
            || OffsetDateTime::parse(&self.previous_expiry, &Rfc3339).is_err()
        {
            return Err(INVALID_RESPONSE);
        }
        Ok(self)
    }
}
impl Redeemed {
    pub(crate) fn validated(self) -> Result<Self> {
        if !valid_expiry(self.days, self.membership_expires_at.as_deref())
            || OffsetDateTime::parse(&self.redeemed_at, &Rfc3339).is_err()
        {
            return Err(INVALID_RESPONSE);
        }
        Ok(self)
    }
}
impl Session {
    pub async fn wallet(&mut self) -> Result<Wallet> {
        self.get("me/membership-points", &[]).await
    }
    pub async fn claim(
        &mut self,
        day: &str,
        task: &str,
        proof: Option<&verification::Proof>,
    ) -> Result<Wallet> {
        if !matches!(task, "checkin" | "listening")
            || day.len() != 10
            || !day.bytes().all(|n| n.is_ascii_digit() || n == b'-')
        {
            return Err("请刷新今日任务");
        }
        #[derive(Serialize)]
        struct Claim<'a> {
            day: &'a str,
            task: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            geetest: Option<&'a verification::Proof>,
        }
        let body = Claim {
            day,
            task,
            geetest: proof,
        };
        read(
            self.authorized(
                Method::POST,
                "me/membership-points/claim",
                StatusCode::OK,
                |r| r.json(&body),
            )
            .await?,
        )
        .await
    }

    pub async fn renew_points(&mut self, order: Order) -> Result<Receipt> {
        if order.key.is_nil() || !matches!(order.days, 7 | 30 | 365) || order.max_points <= 0 {
            return Err(INVALID_RESPONSE);
        }
        let body = serde_json::json!({"days":order.days,"max_points":order.max_points});
        let r: Receipt = read(
            self.authorized(Method::POST, "me/renew-membership", StatusCode::OK, |r| {
                r.header("Idempotency-Key", order.key.to_string())
                    .json(&body)
            })
            .await?,
        )
        .await?;
        if !order.matches(&r) {
            return Err("续期回执不匹配，请先核对余额和期限");
        }
        Ok(r)
    }
    pub async fn preview_code(&mut self, code: &str) -> Result<Preview> {
        #[derive(Serialize)]
        struct Enter<'a> {
            code: &'a str,
        }
        if code.len() > 64 || !code.to_ascii_uppercase().starts_with("R-") {
            return Err("请输入以 R- 开头的完整续期码");
        }
        let data: Preview = read(
            self.authorized(
                Method::POST,
                "me/renewal-code/preview",
                StatusCode::OK,
                |r| r.json(&Enter { code }),
            )
            .await?,
        )
        .await?;
        data.validated()
    }
    pub async fn confirm_code(&mut self, preview: Uuid) -> Result<Redeemed> {
        let body = serde_json::json!({"preview_id":preview});
        let data: Redeemed = read(
            self.authorized(
                Method::POST,
                "me/renewal-code/confirm",
                StatusCode::OK,
                |r| r.json(&body),
            )
            .await?,
        )
        .await?;
        data.validated()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renewals_round_up_and_bind_receipts_to_the_quote() {
        let mut w:Wallet=serde_json::from_value(serde_json::json!({"enabled":true,"points_per_day":2,"balance":42,
            "membership_status":"active","membership_expires_at":"2027-01-01T00:00:00Z","items":[]})).unwrap();
        w.rewards.week_discount = 5;
        w.rewards.month_discount = 10;
        assert_eq!(w.price(7), Some(14));
        assert_eq!(w.price(30), Some(54));
        assert_eq!(w.price(365), Some(730));
        assert_eq!(w.price(31), None);
        w.membership_status = "permanent".into();
        assert_eq!(w.price(30), None);

        let order = Order {
            key: Uuid::new_v4(),
            days: 7,
            max_points: 14,
        };
        let mut receipt:Receipt=serde_json::from_value(serde_json::json!({"kind":"renew","delta":-14,
            "idempotency_key":order.key,"days":7,"balance_after":28,"membership_expires_at":"2027-01-08T00:00:00Z",
            "created_at":"2026-10-01T00:00:00Z"})).unwrap();
        assert!(order.matches(&receipt));
        receipt.delta = -15;
        assert!(!order.matches(&receipt));
        receipt.delta = -12;
        assert!(order.matches(&receipt));
        receipt.idempotency_key = Uuid::new_v4();
        assert!(!order.matches(&receipt));
        assert!(valid_expiry(None, None));
        assert!(!valid_expiry(Some(7), None));
    }
}
