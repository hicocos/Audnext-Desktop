//! The site determines task dates and final costs. A renewal confirmation
//! is bound to its displayed quote. Retries keep the same idempotency key.
use super::{
    inbox::when,
    library::clock,
    panels::{Command as Cmd, Entry, Panel},
    *,
};
use audnext_site::{
    membership::{
        DISABLED, EXPIRED_PREVIEW, INSUFFICIENT, Order, PERMANENT, PRICE_CHANGED, Receipt, Wallet,
    },
    verification::{CAPTCHA, Proof},
};

const STALE: &str = "会员信息已变化，请刷新后重新确认";
const PENDING: &str = "points.pending";

#[derive(Default)]
pub(super) struct Offers {
    prices: Vec<Order>,
    preview: Option<(Uuid, Uuid)>,
}

fn account() -> Cmd {
    Cmd::new("账号中心", "account")
}
fn refresh() -> Cmd {
    Cmd::new("积分与会员", "points")
}
fn expiry(date: Option<&str>) -> String {
    date.map(when)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "长期有效".into())
}
fn bill(r: &Receipt) -> Entry {
    let title = match r.kind.as_str() {
        "renew" => format!("续期 {} 天", r.days.unwrap_or_default()),
        "extend" => format!("会员延期 {} 天", r.days.unwrap_or_default()),
        "checkin" => "签到奖励".into(),
        "listening" => "听书奖励".into(),
        _ => "积分调整".into(),
    };
    Entry {
        title: format!("{title}  ·  {:+} 积分", r.delta),
        info: format!("{}  ·  余额 {}", when(&r.created_at), r.balance_after),
        detail: r.reason.clone().unwrap_or_default(),
        ..Default::default()
    }
}
fn purchase(order: Order, retry: bool) -> Cmd {
    let label = if retry {
        "重试同一笔续期".into()
    } else {
        format!("{} 天 · {} 积分", order.days, order.max_points)
    };
    Cmd::new(&label, "points.renew")
        .key(order.key)
        .confirm(&format!(
            "{}延长会员 {} 天，最多扣除 {} 积分。确认续期吗？",
            if retry {
                "将重用上次请求编号，不会重复扣分。"
            } else {
                ""
            },
            order.days,
            order.max_points
        ))
}
impl Reader {
    fn pending_order(&self) -> Result<Option<Order>> {
        let raw = self.preference(PENDING)?;
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(serde_json::from_str(&raw).map_err(|_| STORAGE)?))
    }
    fn save_order(&self, order: Order, start: bool) -> Result<()> {
        let raw = serde_json::to_string(&order).map_err(|_| STORAGE)?;
        let conn = self.sync.as_ref().ok_or(SIGN_IN)?.database();
        let db = conn.lock().unwrap();
        if start {
            let n = db
                .execute(
                    "INSERT INTO desktop_preferences(name,value) VALUES (?1,?2)
                ON CONFLICT(name) DO UPDATE SET value=excluded.value WHERE value=''",
                    [PENDING, &raw],
                )
                .map_err(|_| STORAGE)?;
            if n != 1 {
                return Err(STALE);
            }
        } else {
            db.execute(
                "DELETE FROM desktop_preferences WHERE name=?1 AND value=?2",
                [PENDING, &raw],
            )
            .map_err(|_| STORAGE)?;
        }
        Ok(())
    }
    fn submit_order(&mut self, key: &str) -> Result<Panel> {
        let id = library::id(key)?;
        let order = if let Some(pending) = self.pending_order()? {
            if pending.key != id {
                return Err(STALE);
            }
            pending
        } else {
            let order = self
                .offers
                .prices
                .iter()
                .find(|o| o.key == id)
                .copied()
                .ok_or(STALE)?;
            self.save_order(order, true)?;
            order
        };
        self.offers.prices.clear();
        match self.online(async |s| s.renew_points(order).await) {
            Ok(r) => {
                self.save_order(order, false)?;
                Ok(Panel {
                    title: "续期成功".into(),
                    note: format!(
                        "会员有效期至 {}",
                        expiry(r.membership_expires_at.as_deref())
                    ),
                    rows: vec![bill(&r)],
                    actions: vec![refresh(), account()],
                    ..Default::default()
                })
            }
            Err(e) if matches!(e, INSUFFICIENT | DISABLED | PRICE_CHANGED | PERMANENT) => {
                self.save_order(order, false)?;
                Err(e)
            }
            Err(e) if !self.active() => Err(e),
            Err(_) => Ok(Panel {
                title: "续期尚未确认".into(),
                note: "请刷新积分记录核对结果。重试将使用原请求编号。".into(),
                actions: vec![refresh(), purchase(order, true)],
                ..Default::default()
            }),
        }
    }
    fn wallet_panel(&mut self, w: Wallet) -> Result<Panel> {
        self.offers = Default::default();
        let status = match w.membership_status.as_str() {
            "permanent" => "长期会员",
            "active" => "会员有效",
            "grace" => "会员宽限期",
            "expired" => "会员已到期",
            _ => "会员状态未知",
        };
        let mut p = Panel {
            title: "积分与会员".into(),
            note: format!("{status}  ·  余额 {} 积分", w.balance),
            actions: vec![account(), Cmd::new("刷新", "points")],
            ..Default::default()
        };
        let finite = matches!(w.membership_status.as_str(), "active" | "grace")
            && w.membership_expires_at.is_some();
        let mut row = Entry {
            title: match w.membership_expires_at.as_deref() {
                Some(end) => format!("到期时间 {}", when(end)),
                None => status.into(),
            },
            info: if w.enabled {
                format!("续期基础价格为每天 {} 积分", w.points_per_day)
            } else {
                DISABLED.into()
            },
            ..Default::default()
        };
        if let Some(end) = w.grace_ends_at.as_deref()
            && w.membership_status == "grace"
        {
            row.detail = format!("请在 {} 前完成续期", when(end));
        }
        let mut pending = self.pending_order()?;
        if let Some(order) = pending
            && w.items.iter().any(|r| order.matches(r))
        {
            self.save_order(order, false)?;
            pending = None;
            row.detail = format!("已查到上次续期 {} 天的回执。", order.days);
        }
        if let Some(order) = pending {
            row.detail = format!(
                "上次续期 {} 天的结果尚未确认，请先核对积分记录。",
                order.days
            );
            if finite {
                row.actions.push(purchase(order, true));
            }
        } else if finite {
            row.actions
                .push(Cmd::new("使用续期码", "points.preview").prompt(
                    "输入以 R- 开头的续期码。先查看预计到期时间，确认兑换后才会使用。",
                    "",
                ));
        }
        p.rows.push(row);
        if w.enabled
            && let Some(day) = w.progress.as_ref()
        {
            tasks(&mut p, &w, day);
        }
        if w.enabled && finite && pending.is_none() {
            let mut options = Entry {
                title: "积分续期".into(),
                ..Default::default()
            };
            let mut shortages = vec![];
            for days in [7, 30, 365] {
                if let Some(price) = w.price(days) {
                    if price > w.balance {
                        shortages.push(format!("{days} 天还差 {} 积分", price - w.balance));
                    } else {
                        let order = Order {
                            key: Uuid::new_v4(),
                            days,
                            max_points: price,
                        };
                        self.offers.prices.push(order);
                        options.actions.push(purchase(order, false));
                    }
                }
            }
            options.info = shortages.join("  ·  ");
            if !options.info.is_empty() || !options.actions.is_empty() {
                p.rows.push(options);
            }
        }
        p.rows.push(Entry {
            title: if w.items.is_empty() {
                "暂无积分记录".into()
            } else {
                format!("最近 {} 笔积分记录", w.items.len())
            },
            ..Default::default()
        });
        p.rows.extend(w.items.iter().map(bill));
        Ok(p)
    }
    fn preview_renewal(&mut self, code: &str) -> Result<Panel> {
        if self.pending_order()?.is_some() {
            return Err(STALE);
        }
        self.offers = Default::default();
        let data = self.online(async |s| s.preview_code(code.trim()).await)?;
        let token = Uuid::new_v4();
        self.offers.preview = Some((token, data.preview_id));
        let title = data
            .days
            .map(|n| format!("延长 {n} 天"))
            .unwrap_or_else(|| "转为长期会员".into());
        let new = expiry(data.membership_expires_at.as_deref());
        Ok(Panel {
            title: "核对续期码".into(),
            note: format!("预览有效至 {}，尚未使用兑换次数。", when(&data.valid_until)),
            rows: vec![Entry {
                title: title.clone(),
                info: format!("原到期时间 {}", when(&data.previous_expiry)),
                detail: format!("预计新期限 {new}"),
                ..Default::default()
            }],
            actions: vec![
                Cmd::new("确认兑换", "points.confirm")
                    .key(token)
                    .confirm(&format!(
                        "将使用一次续期码，{title}，预计新期限为 {new}。确认兑换吗？"
                    )),
                Cmd::new("取消", "points"),
            ],
            ..Default::default()
        })
    }
    fn redeem(&mut self, key: &str) -> Result<Panel> {
        let (token, id) = self.offers.preview.ok_or(STALE)?;
        if library::id(key)? != token || self.pending_order()?.is_some() {
            return Err(STALE);
        }
        let data = match self.online(async |s| s.confirm_code(id).await) {
            Ok(data) => data,
            Err(e @ (EXPIRED_PREVIEW | PERMANENT)) => {
                self.offers.preview = None;
                return Err(e);
            }
            Err(e) => return Err(e),
        };
        self.offers.preview = None;
        Ok(Panel {
            title: "兑换成功".into(),
            note: format!("确认于 {}", when(&data.redeemed_at)),
            rows: vec![Entry {
                title: data
                    .days
                    .map(|d| format!("已延长 {d} 天"))
                    .unwrap_or_else(|| "已转为长期会员".into()),
                info: expiry(data.membership_expires_at.as_deref()),
                ..Default::default()
            }],
            actions: vec![refresh(), account()],
            ..Default::default()
        })
    }
    pub(super) fn points_panel(&mut self, op: &str, key: &str, value: &str) -> Result<Panel> {
        let w = match op {
            "points" => self.online(async |s| s.wallet().await)?,
            "points.renew" => return self.submit_order(key),
            "points.preview" => return self.preview_renewal(value),
            "points.confirm" => return self.redeem(key),
            "points.claim" | "points.listen" | "points.verified" => {
                let task = if op == "points.listen" {
                    "listening"
                } else {
                    "checkin"
                };
                let proof = (op == "points.verified")
                    .then(|| Proof::parse(value))
                    .transpose()?;
                match self.online(async |s| s.claim(key, task, proof.as_ref()).await) {
                    Ok(w) => w,
                    Err(CAPTCHA) if op == "points.claim" => {
                        return self.verify_action(
                            "checkin",
                            Cmd::new("签到", "points.verified").key(key),
                        );
                    }
                    Err(e) => return Err(e),
                }
            }
            _ => return Err(INVALID_PAGE),
        };
        self.wallet_panel(w)
    }
}

fn tasks(p: &mut Panel, w: &Wallet, d: &audnext_site::membership::Day) {
    let r = &w.rewards;
    if r.checkin_points > 0 {
        let mut row = Entry {
            title: format!(
                "{}  ·  {}  ·  已连续签到 {} 天",
                d.day,
                if d.checked_in {
                    "今日已签到"
                } else {
                    "今日待签到"
                },
                d.streak
            ),
            info: format!("每日签到可领 {} 积分", r.checkin_points),
            ..Default::default()
        };
        if r.streak_bonus > 0 {
            row.info
                .push_str(&format!("，连续每满 7 天加 {} 积分", r.streak_bonus));
        }
        if !d.checked_in {
            row.actions
                .push(Cmd::new("签到", "points.claim").key(&d.day));
        }
        p.rows.push(row);
    }
    if r.listen_points > 0 && r.listen_minutes > 0 {
        let achieved = d.listened_ms >= i64::from(r.listen_minutes) * 60_000;
        let state = if d.listening_claimed {
            "已领取"
        } else if achieved {
            "已达标"
        } else {
            "进行中"
        };
        let mut row = Entry {
            title: format!("今日已同步 {}  ·  {state}", clock(d.listened_ms)),
            info: format!(
                "听满 {} 分钟可领 {} 积分，本周已领取 {} 天",
                r.listen_minutes,
                r.listen_points,
                d.week.len()
            ),
            ..Default::default()
        };
        if r.weekly_bonus > 0 {
            row.info
                .push_str(&format!("，第 5 天加 {} 积分", r.weekly_bonus));
        }
        if achieved && !d.listening_claimed {
            row.actions
                .push(Cmd::new("领取听书积分", "points.listen").key(&d.day));
        }
        p.rows.push(row);
    }
}
