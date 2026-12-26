//! Self-service before sign-in. The panel binds a site and username once,
//! never opens a device file, and never serializes credentials into a command.
mod register;
use super::{
    inbox::when,
    panels::{Command as Cmd, Entry, Panel},
    *,
};
use audnext_site::{
    access::{Reply, Request},
    membership::{self, Order, Preview, Wallet},
    verification::{CAPTCHA, Proof},
};
use std::sync::Mutex as Lock;
use zeroize::Zeroizing;

const STALE: &str = "本次操作已结束，请重新打开「注册与账号服务」";
const SECRET_EXPIRED: &str = "本次验证已过期，请重新查询或预览";
const FLAGS: i32 = 41;

struct Secret {
    password: Zeroizing<String>,
    code: Zeroizing<String>,
}
impl Secret {
    fn new(password: &str, code: &str) -> Self {
        Self {
            password: Zeroizing::new(password.into()),
            code: Zeroizing::new(code.trim().into()),
        }
    }
}

#[derive(Clone, Copy)]
enum Step {
    Balance,
    Renew(Order),
    Preview,
    Confirm(Uuid),
    Recover,
    Mail,
    Register,
}
pub(super) struct Access {
    site: Site,
    username: Zeroizing<String>,
    ticket: i64,
    draft: Option<Arc<Lock<Option<audnext_site::registration::Draft>>>>,
    sent: Option<std::time::Instant>,
    prices: Vec<Order>,
    preview: Option<(Uuid, Preview)>,
    challenge: Option<(Uuid, Step)>,
    secret: Option<Arc<Lock<Option<Secret>>>>,
}

impl Access {
    fn base(&self, title: &str) -> Panel {
        Panel {
            title: title.into(),
            note: format!("{}  ·  {}", self.username.as_str(), self.site.origin()),
            flags: FLAGS,
            value: self.ticket,
            ..Default::default()
        }
    }
    fn home(&self) -> Panel {
        let mut p = self.base("注册与账号服务");
        p.rows = vec![
            Entry {
                title: "会员续期".into(),
                info: "到期后 7 天内可在这里办理。查询或预览不扣积分，也不消耗续期码。".into(),
                actions: vec![
                    Cmd::new("查询积分", "access.wallet").arg(self.ticket)
                        .prompt("输入当前站点密码，查看可用积分与续期方案。", ""),
                    Cmd::new("预览续期码", "access.preview").arg(self.ticket)
                        .prompt("输入当前站点密码和以 R- 开头的续期码，先核对预计到期时间。", ""),
                ],
                ..Default::default()
            },
            Entry {
                title: "忘记密码".into(),
                info: "请向站点管理员索取一次性恢复码。重置后，原登录会话会失效。".into(),
                actions: vec![Cmd::new("用恢复码重置密码", "access.recover").arg(self.ticket)
                    .prompt("填写 43 位密码恢复码和至少 9 个字符的新密码。提交后将更改此账号的密码并退出原有会话。", "")],
                ..Default::default()
            }
        ];
        self.registration_shortcut(&mut p);
        p
    }
    fn back(&self) -> Cmd {
        Cmd::new("返回账号服务", "access.home").arg(self.ticket)
    }
    fn temporary<T: Send + 'static>(rt: &Runtime, value: T, seconds: u64) -> Arc<Lock<Option<T>>> {
        // Erase even if the panel stays idle. Weak ownership also drops the
        // contents immediately when the user closes the panel or signs in.
        let slot = Arc::new(Lock::new(Some(value)));
        let weak = Arc::downgrade(&slot);
        rt.spawn(async move {
            tokio::time::sleep(Duration::from_secs(seconds)).await;
            if let Some(slot) = weak.upgrade() {
                slot.lock().unwrap().take();
            }
        });
        slot
    }
    fn retain(&mut self, rt: &Runtime, value: Secret) {
        self.secret = Some(Self::temporary(rt, value, 180));
    }
    fn take(&mut self) -> Result<Secret> {
        self.secret
            .take()
            .and_then(|slot| slot.lock().unwrap().take())
            .ok_or(SECRET_EXPIRED)
    }
    fn reset(&mut self) {
        self.draft = None;
        self.prices.clear();
        self.secret = None;
        self.preview = None;
        self.challenge = None;
    }
    fn wallet(&mut self, value: Wallet) -> Panel {
        let mut p = self.base("积分续期");
        let mut plan = Entry {
            title: format!("可用积分  {}", value.balance),
            ..Default::default()
        };
        if let Some(end) = value.membership_expires_at.as_deref() {
            plan.info = format!("原到期时间  {}", when(end));
        }
        if value.membership_status == "grace"
            && let Some(end) = value.grace_ends_at.as_deref()
        {
            plan.info.push_str(&format!("\n请在 {} 前续期", when(end)));
        }
        let mut shortages = Vec::new();
        for days in [7, 30, 365] {
            if let Some(price) = value.price(days) {
                if price > value.balance {
                    shortages.push(format!("{days} 天还差 {} 积分", price - value.balance));
                    continue;
                }
                let order = Order {
                    key: Uuid::new_v4(),
                    days,
                    max_points: price,
                };
                self.prices.push(order);
                plan.actions.push(
                    Cmd::new(&format!("{days} 天 · {price} 积分"), "access.renew")
                        .key(order.key)
                        .arg(self.ticket)
                        .confirm(&format!(
                            "为 {} 的账号「{}」续期 {days} 天，最多扣除 {price} 积分。确认续期？",
                            self.site.origin(),
                            self.username.as_str()
                        )),
                );
            }
        }
        plan.detail = if value.membership_status == "permanent" {
            membership::PERMANENT.into()
        } else if !value.enabled {
            membership::DISABLED.into()
        } else if self.prices.is_empty() && shortages.is_empty() {
            "当前没有可用的续期方案，请联系站点管理员。".into()
        } else {
            shortages.join("  ·  ")
        };
        p.rows.push(plan);
        p.actions.push(self.back());
        p
    }
    fn quote(&mut self, preview: Preview) -> Panel {
        let mut p = self.base("核对续期码");
        let token = Uuid::new_v4();
        let effect = match (preview.days, preview.membership_expires_at.as_deref()) {
            (Some(days), Some(end)) => format!("续期 {days} 天，预计到期时间为 {}", when(end)),
            _ => "转为长期会员".into(),
        };
        p.rows.push(Entry {
            title: effect.clone(),
            info: format!(
                "原到期时间  {}\n预览有效至  {}",
                when(&preview.previous_expiry),
                when(&preview.valid_until)
            ),
            detail: "到期账号从确认时起算，实际期限以站点回执为准。".into(),
            actions: vec![
                Cmd::new("确认兑换", "access.confirm")
                    .key(token)
                    .arg(self.ticket)
                    .confirm(&format!(
                        "为 {} 的账号「{}」{effect}。确认使用这次兑换机会？",
                        self.site.origin(),
                        self.username.as_str()
                    )),
            ],
            ..Default::default()
        });
        p.actions.push(self.back());
        self.preview = Some((token, preview));
        p
    }
    fn success(&mut self, title: &str, message: String) -> Panel {
        self.reset();
        let mut p = self.base(title);
        p.rows.push(Entry {
            title: message,
            detail: "请返回登录页，使用当前密码重新登录。".into(),
            actions: vec![Cmd::new("返回登录", "access.done").arg(self.ticket)],
            ..Default::default()
        });
        p
    }

    fn perform(&mut self, rt: &Runtime, op: &str, key: &str, value: &str) -> Result<Panel> {
        let mut proof = None;
        let (step, mut secret) = match op {
            "access.home" => {
                self.reset();
                return Ok(self.home());
            }
            "access.prepare" | "access.existing" => {
                return self.prepare_registration(rt, key, op == "access.prepare");
            }
            "access.register" => {
                self.challenge = None;
                self.secret = None;
                (Step::Register, Secret::new(value, key))
            }
            "access.wallet" | "access.preview" | "access.recover" => {
                self.reset();
                let step = match op {
                    "access.wallet" => Step::Balance,
                    "access.preview" => Step::Preview,
                    _ => Step::Recover,
                };
                (step, Secret::new(value, key))
            }
            "access.renew" => {
                let order = self
                    .prices
                    .iter()
                    .find(|o| o.key.to_string() == key)
                    .copied()
                    .ok_or(STALE)?;
                self.prices.retain(|o| *o == order);
                (Step::Renew(order), self.take()?)
            }
            "access.confirm" => {
                let (_, quote) = self
                    .preview
                    .as_ref()
                    .filter(|(id, _)| id.to_string() == key)
                    .ok_or(STALE)?;
                (Step::Confirm(quote.preview_id), self.take()?)
            }
            "access.verified" => {
                let (_, step) = self
                    .challenge
                    .filter(|(id, _)| id.to_string() == key)
                    .ok_or(STALE)?;
                proof = Some(Proof::parse(value)?);
                (step, self.take()?)
            }
            _ => return Err(STALE),
        };
        self.challenge = None;
        let request = match step {
            Step::Balance => Request::Balance,
            Step::Renew(order) => Request::Renew(order),
            Step::Preview => Request::Preview(&secret.code),
            Step::Confirm(id) => Request::Confirm(id),
            Step::Recover => Request::Recover(&secret.code),
            Step::Mail | Step::Register => {
                return self.submit_registration(rt, step, secret, proof.as_ref());
            }
        };
        let result = rt.block_on(self.site.account_service(
            &self.username,
            &secret.password,
            request,
            proof.as_ref(),
        ));
        match result {
            Ok(Reply::Balance(w)) => {
                let p = self.wallet(w);
                if !self.prices.is_empty() {
                    self.retain(rt, secret);
                }
                Ok(p)
            }
            Ok(Reply::Quote(quote)) => {
                secret.code = Zeroizing::default();
                self.retain(rt, secret);
                Ok(self.quote(quote))
            }
            Ok(Reply::Renewed(receipt)) => Ok(self.success(
                "续期成功",
                format!(
                    "已扣除 {} 积分，剩余 {} 积分。会员有效期至 {}",
                    -receipt.delta,
                    receipt.balance_after,
                    when(receipt.membership_expires_at.as_deref().ok_or(STALE)?)
                ),
            )),
            Ok(Reply::Redeemed(receipt)) => {
                if self
                    .preview
                    .as_ref()
                    .is_none_or(|(_, quote)| quote.days != receipt.days)
                {
                    self.reset();
                    return Err("兑换回执与预览不一致，请先登录核对");
                }
                Ok(self.success(
                    "兑换成功",
                    receipt
                        .membership_expires_at
                        .as_deref()
                        .map_or("已转为长期会员".to_owned(), |end| {
                            format!("会员有效期至 {}", when(end))
                        }),
                ))
            }
            Ok(Reply::Recovered) => {
                Ok(self.success("密码已重置", "请使用新密码登录，原登录会话已失效。".into()))
            }
            Err(CAPTCHA) if proof.is_none() => self.verification(rt, step, secret),
            Err(e)
                if matches!(step, Step::Renew(_) | Step::Confirm(_))
                    && !matches!(
                        e,
                        membership::PRICE_CHANGED
                            | membership::PERMANENT
                            | membership::EXPIRED_PREVIEW
                            | membership::INSUFFICIENT
                            | membership::DISABLED
                    ) =>
            {
                // Retry the very same order or preview, never issue another
                // renewal while an earlier response may have been lost.
                self.retain(rt, secret);
                if audnext_site::download::unavailable(e) {
                    Err("尚未收到回执。可重新确认同一方案，站点会按原编号核对，避免重复扣费。")
                } else {
                    Err(e)
                }
            }
            Err(e) => Err(e),
        }
    }
}

impl Reader {
    pub(super) fn access_panel(
        &mut self,
        op: &str,
        key: &str,
        value: &str,
        arg: i64,
    ) -> Result<Panel> {
        if self.active() {
            return Err("请在登录页面使用账号服务");
        }
        if op == "access.open" {
            self.cancel_login();
            let username = value.trim();
            if username.is_empty()
                || username.chars().count() > 128
                || username.contains(['\0', '\r', '\n'])
            {
                return Err("请先填写站点地址和账号");
            }
            let site = if key.trim().starts_with("http://") {
                self.rt.block_on(Site::connect_local(
                    key.trim(),
                    arg.try_into().map_err(|_| STALE)?,
                ))?
            } else {
                self.rt.block_on(Site::connect(key.trim()))?
            };
            let access = Access {
                site,
                username: Zeroizing::new(username.into()),
                ticket: ((Uuid::new_v4().as_u128() & ((1 << 52) - 1)) as i64).max(1),
                secret: None,
                draft: None,
                sent: None,
                prices: vec![],
                preview: None,
                challenge: None,
            };
            let p = access.home();
            self.access = Some(access);
            return Ok(p);
        }
        let access = self
            .access
            .as_mut()
            .filter(|a| a.ticket == arg)
            .ok_or(STALE)?;
        if matches!(op, "access.done" | "access.cancel") {
            self.access = None;
            return Ok(Panel {
                navigate: "close".into(),
                ..Default::default()
            });
        }
        access.perform(&self.rt, op, key, value)
    }
}
