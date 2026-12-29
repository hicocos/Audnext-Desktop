use super::{
    inbox::when,
    library::{id, revision},
    panels::{Command as Cmd, Entry, Panel},
    *,
};
use audnext_site::{
    account::{Email, Telegram},
    verification::bot_name,
};

fn back() -> Cmd {
    Cmd::new("账号中心", "account")
}
fn event_title(action: &str) -> &str {
    match action {
        "signed_in" => "登录成功",
        "signed_out" => "退出登录",
        "password_changed" => "修改密码",
        "device_revoked" => "撤销设备",
        "other_devices_revoked" => "撤销其他设备",
        "password_reset_issued" => "签发恢复码",
        "account_joined" => "新账号注册",
        "account_created" => "创建账号",
        "email_verified" => "邮箱已验证",
        "email_removed" => "移除邮箱",
        "email_challenge" => "申请邮箱验证",
        "membership_renewed_with_points" => "积分续期",
        "membership_reward_claimed" => "领取积分奖励",
        "membership_points_adjusted" => "调整积分",
        "membership_extended_by_administrator" => "管理员延期",
        "telegram_bound" => "绑定 Telegram",
        "telegram_unbound" => "解除 Telegram 绑定",
        "administrator_revoked_devices" => "管理员撤销设备",
        "library_grant_changed" => "书库权限更新",
        "download_group_changed" => "调整下载组",
        _ => action,
    }
}

impl Reader {
    pub(super) fn account_panel(
        &mut self,
        op: &str,
        key: &str,
        value: &str,
        arg: i64,
    ) -> Result<Panel> {
        match op {
            "account" => self.profile(),
            "account.password" => {
                let request = audnext_site::PasswordChange::new(key, value)?;
                if self.offline {
                    return Err("请联网登录站点后再修改密码");
                }
                self.stop_and_flush()?;
                self.online(async |s| s.change_password(&request).await)?;
                Ok(Panel {
                    navigate: "reauth".into(),
                    note: "密码已更新，请使用新密码重新登录".into(),
                    ..Default::default()
                })
            }
            "account.devices" | "account.revoked" | "account.revoke" | "account.others" => {
                self.device_panel(op, key)
            }
            "account.security" => self.security_panel(arg),
            "account.email"
            | "account.email.change"
            | "account.email.clear"
            | "account.email.verify"
            | "account.email.resend"
            | "account.email.toggle" => self.email_panel(op, key, value),
            "account.telegram" | "account.telegram.bind" | "account.telegram.set" => {
                self.telegram_panel(op, key, value, arg)
            }
            _ => Err(INVALID_PAGE),
        }
    }
    pub(super) fn profile(&mut self) -> Result<Panel> {
        let (a, site, origin) = self.online(async |s| {
            Ok((
                s.account().await?,
                s.rules().name.clone().unwrap_or_default(),
                s.identity().0.to_owned(),
            ))
        })?;
        let mut p = Panel {
            title: "账号中心".into(),
            flags: 21,
            note: format!("{site}  ·  {origin}"),
            actions: vec![Cmd::new("刷新", "account")],
            ..Default::default()
        };
        self.identity.set_name(&a.username)?;
        p.actions.extend(self.avatar_commands(a.avatar_id)?);
        let role = if a.administrator {
            "站点管理员"
        } else {
            "读者"
        };
        let l = a.limits;
        let mut quota = format!(
            "设备上限 {} 台  ·  同时播放 {} 路  ·  同时下载 {} 项",
            l.device_limit, l.playback_limit, l.download_limit
        );
        if l.download_seconds > 0 {
            quota.push_str(&format!("  ·  下载名额保留 {} 秒", l.download_seconds));
        }
        p.rows.push(Entry {
            title: a.username,
            info: role.into(),
            flags: 21,
            ..Default::default()
        });
        p.rows.push(Entry {
            title: "会员与安全".into(),
            emblem: "user-round",
            info: quota,
            actions: vec![
                Cmd::new("积分与会员", "points"),
                Cmd::new("管理设备", "account.devices"),
                Cmd::new("安全记录", "account.security"),
                Cmd::new("修改密码", "account.password").prompt(
                    if origin.starts_with("http://") {
                        "当前连接未加密，建议先换用 HTTPS。新密码为 12 至 1024 个字符，不能包含汉字或换行。提交将停止播放，修改后所有设备都需要重新登录。"
                    } else {
                        "新密码为 12 至 1024 个字符，不能包含汉字或换行。提交将停止播放，修改后所有设备都需要重新登录。"
                    }, "",
                ),
                Cmd::new("导出个人记录", "export"),
            ],
            ..Default::default()
        });
        let mut actions = vec![Cmd::new("消息中心", "inbox")];
        if !a.administrator {
            actions.push(Cmd::new("邮箱绑定与提醒", "account.email"));
        }
        actions.push(Cmd::new("Telegram", "account.telegram"));
        p.rows.push(Entry {
            title: "通知与绑定".into(),
            emblem: "bell",
            actions,
            ..Default::default()
        });
        p.rows.push(Entry {
            title: "偏好与支持".into(),
            emblem: "sliders",
            actions: vec![
                Cmd::new("外观与阅读", "appearance"),
                Cmd::new("播放设置", "playback"),
                Cmd::new("意见反馈", "feedback"),
            ],
            ..Default::default()
        });
        self.bedtime_shortcut(&mut p);
        Ok(p)
    }
    fn device_panel(&mut self, op: &str, key: &str) -> Result<Panel> {
        let revoked = op == "account.revoked";
        let mut p = Panel {
            title: "登录设备".into(),
            note: "撤销设备会使它的登录凭据失效并释放设备名额。".into(),
            actions: vec![
                back(),
                Cmd::new("已登记", "account.devices"),
                Cmd::new("已撤销", "account.revoked"),
            ],
            ..Default::default()
        };
        let cursor = match op {
            "account.revoke" => {
                let device = id(key)?;
                self.online(async |s| s.revoke_device(device).await)?;
                p.note = "已撤销该设备的登录凭据。".into();
                ""
            }
            "account.others" => {
                self.online(async |s| s.revoke_others().await)?;
                p.note = "已撤销其他设备，当前设备保留。".into();
                ""
            }
            _ => key,
        };
        let (current, devices) =
            self.online(async |s| Ok((s.device_id(), s.devices(revoked, cursor).await?)))?;
        let mut others = false;
        for d in devices.items {
            let here = d.device_id == current;
            let name = if d.name.is_empty() {
                "未命名设备"
            } else {
                &d.name
            };
            let mut row = Entry {
                title: if here {
                    format!("{name}  ·  当前设备")
                } else {
                    name.into()
                },
                info: format!("登记于 {}", when(&d.created_at)),
                flags: here.into(),
                ..Default::default()
            };
            if let Some(stamp) = d.revoked_at {
                row.detail = format!("撤销于 {}", when(&stamp));
            } else if !here {
                others = true;
                row.actions.push(
                    Cmd::new("撤销此设备", "account.revoke")
                        .key(d.device_id)
                        .confirm(&format!(
                            "撤销「{name}」的登录凭据并释放设备名额？这台设备需要重新登录。"
                        )),
                );
            }
            p.rows.push(row);
        }
        if others {
            p.actions.push(
                Cmd::new("退出其他设备", "account.others")
                    .confirm("撤销当前账号在其他所有设备上的凭据和登记？仅保留本机设备。"),
            );
        }
        if let Some(next) = devices.next_cursor {
            p.actions.push(
                Cmd::new(
                    "下一页",
                    if revoked {
                        "account.revoked"
                    } else {
                        "account.devices"
                    },
                )
                .key(next),
            );
        }
        if p.rows.is_empty() {
            p.note = "暂无设备记录".into();
        }
        Ok(p)
    }
    fn security_panel(&mut self, before: i64) -> Result<Panel> {
        let page = self.online(async |s| s.security_events(before).await)?;
        let mut p = Panel {
            title: "安全记录".into(),
            actions: vec![back(), Cmd::new("最新记录", "account.security")],
            ..Default::default()
        };
        if page.len() == 50
            && let Some(last) = page.last()
        {
            p.actions
                .push(Cmd::new("更早记录", "account.security").arg(last.event_id));
        }
        p.rows = page
            .into_iter()
            .map(|e| Entry {
                title: event_title(&e.action).into(),
                info: when(&e.occurred_at),
                ..Default::default()
            })
            .collect();
        if p.rows.is_empty() {
            p.note = "没有更多安全记录".into();
        }
        Ok(p)
    }
    fn email_panel(&mut self, op: &str, key: &str, value: &str) -> Result<Panel> {
        fn identity(v: &Email) -> String {
            let parts = format!(
                "{}\0{}\0{}",
                v.email.as_deref().unwrap_or(""),
                v.pending_email.as_deref().unwrap_or(""),
                v.enabled
            );
            digest(&SHA256, parts.as_bytes())
                .as_ref()
                .iter()
                .map(|v| format!("{v:02x}"))
                .collect()
        }
        let info = self.online(async |s| {
            let current = s.email().await?;
            if op != "account.email" && identity(&current) != key {
                return Err("邮箱状态已变化，请刷新后重新操作");
            }
            match op {
                "account.email.change" => {
                    s.update_email(
                        Some(value.trim()),
                        current.enabled || current.email.is_none(),
                    )
                    .await
                }
                "account.email.clear" => s.update_email(None, false).await,
                "account.email.toggle"
                    if current.pending_email.is_none() && current.email.is_some() =>
                {
                    s.update_email(current.email.as_deref(), !current.enabled)
                        .await
                }
                "account.email.verify" | "account.email.resend"
                    if current.pending_email.is_some() =>
                {
                    s.verify_email((op == "account.email.verify").then_some(value.trim()))
                        .await?;
                    s.email().await
                }
                "account.email" => Ok(current),
                _ => Err(INVALID_PAGE),
            }
        })?;
        let token = identity(&info);
        let mut panel = Panel {
            title: "邮箱绑定与提醒".into(),
            actions: vec![back(), Cmd::new("刷新", "account.email")],
            note: if !info.delivery_available {
                "站点暂未开启邮件发送。"
            } else if op == "account.email.resend" {
                "已请求重新发送，请检查收件箱。"
            } else {
                "更换邮箱后，验证成功前原地址仍然有效。"
            }
            .into(),
            ..Default::default()
        };
        let mut actions = vec![];
        if info.delivery_available {
            actions.push(
                Cmd::new(
                    if info.email.is_some() {
                        "更换邮箱"
                    } else {
                        "绑定邮箱"
                    },
                    "account.email.change",
                )
                .key(&token)
                .prompt("输入本人邮箱，确认后站点会发送验证码。", ""),
            );
        }
        if info.email.is_some() || info.pending_email.is_some() {
            if info.pending_email.is_none() {
                actions.push(
                    Cmd::new(
                        if info.enabled {
                            "暂停邮件"
                        } else {
                            "开启邮件"
                        },
                        "account.email.toggle",
                    )
                    .key(&token),
                );
            }
            actions.push(
                Cmd::new("解除绑定", "account.email.clear")
                    .key(&token)
                    .confirm("移除已验证与待验证邮箱，并停止站点邮件提醒？"),
            );
        }
        panel.rows.push(Entry {
            title: info.email.unwrap_or_else(|| "尚未绑定邮箱".into()),
            info: if info.enabled {
                "邮件提醒已开启"
            } else {
                "邮件提醒已关闭"
            }
            .into(),
            actions,
            ..Default::default()
        });
        if let Some(pending) = info.pending_email {
            panel.rows.push(Entry {
                title: pending,
                info: "待验证  ·  验证码有效期 15 分钟".into(),
                actions: vec![
                    Cmd::new("填写验证码", "account.email.verify")
                        .key(&token)
                        .prompt("输入邮件中的 6 位数字验证码", ""),
                    Cmd::new("重新发送", "account.email.resend")
                        .key(&token)
                        .confirm("向待验证邮箱重新发送验证码？与上次发送需间隔至少 60 秒。"),
                ],
                ..Default::default()
            });
        }
        Ok(panel)
    }

    fn telegram_panel(&mut self, op: &str, key: &str, value: &str, rev: i64) -> Result<Panel> {
        let mut panel = Panel {
            title: "Telegram".into(),
            actions: vec![back(), Cmd::new("刷新", "account.telegram")],
            ..Default::default()
        };
        let status = self.online(async |s| s.telegram_pair().await)?;
        if !status.bound && op != "account.telegram.bind" {
            if op == "account.telegram.set" {
                return Err("绑定信息已变化，请刷新");
            }
            if let Some(name) = status
                .username
                .as_deref()
                .filter(|v| status.running && bot_name(v))
            {
                panel.rows.push(Entry {
                    title: format!("尚未绑定  ·  @{name}"),
                    info: "向站点机器人私聊获取 12 位绑定码，仅使用本人账号。".into(),
                    actions: vec![
                        Cmd::new("绑定 Telegram", "account.telegram.bind")
                            .prompt("请填写当前站点密码和机器人私聊提供的绑定码。", ""),
                    ],
                    ..Default::default()
                });
            } else {
                panel.note = "站点暂未开放 Telegram 绑定。".into();
            }
            return Ok(panel);
        }
        if op == "account.telegram.bind" {
            if status.bound || !status.running {
                return Err("绑定状态已变化，请刷新");
            }
            self.online(async |s| s.bind_telegram(key, value).await)?;
            panel.note = "绑定成功".into();
        }
        let profile = if op == "account.telegram.set" {
            self.online(async |s| s.telegram_setting(rev, key).await)
                .map_err(revision)?
        } else {
            self.online(async |s| s.telegram_profile().await)?
        };
        telegram_rows(&mut panel, profile);
        Ok(panel)
    }
}

fn telegram_rows(p: &mut Panel, v: Telegram) {
    let command = |label: &str, choice: &str| {
        Cmd::new(label, "account.telegram.set")
            .key(choice)
            .arg(v.revision)
    };
    let state = |on| if on { "已开启" } else { "已关闭" };
    let bot = v
        .username
        .as_deref()
        .filter(|v| bot_name(v))
        .map(|v| format!("@{v}"))
        .unwrap_or_default();
    let mut row = Entry {
        title: format!(
            "到期提醒  ·  {}",
            if v.subscribed {
                if v.series { "多次" } else { "单次" }
            } else {
                "已关闭"
            }
        ),
        info: format!("{bot}  ·  绑定于 {}", when(&v.registered_at)),
        ..Default::default()
    };
    if let Some(s) = v.schedule {
        row.detail = format!(
            "提前 {} 天  ·  北京时间 {:02}:00–{:02}:00",
            s.lead_days, s.hour, s.end_hour
        );
        if !v.subscribed || v.series {
            row.actions.push(command("单次提醒", "once"));
        }
        if !s.days.is_empty() {
            let dates = s
                .days
                .iter()
                .map(|n| {
                    if *n == 0 {
                        "到期后 24 小时内".into()
                    } else {
                        format!("提前 {n} 天")
                    }
                })
                .collect::<Vec<String>>()
                .join("、");
            row.detail.push_str(&format!("\n多次提醒  ·  {dates}"));
            if !v.series || !v.subscribed {
                row.actions.push(command("多次提醒", "series"));
            }
        }
    } else {
        row.detail = "到期提醒服务当前未开放".into();
    }
    if v.subscribed {
        row.actions.push(command("关闭提醒", "off"));
    }
    p.rows.push(row);
    for (name, on, available, yes, no) in [
        (
            "站点公告",
            v.announcements,
            v.announcements_available,
            "announce",
            "quiet",
        ),
        (
            "匿名榜",
            v.leaderboard,
            v.leaderboard_available,
            "join",
            "leave",
        ),
    ] {
        if !available && !on {
            continue;
        }
        p.rows.push(Entry {
            title: format!("{name}  ·  {}", state(on)),
            info: if available {
                String::new()
            } else {
                "服务暂停，仍可关闭。".into()
            },
            actions: vec![command(
                if on { "关闭" } else { "开启" },
                if on { no } else { yes },
            )],
            ..Default::default()
        });
    }
    if let Some(limit) = v.auto_renew_limit {
        p.rows.push(Entry {
            title: "自动续期".into(),
            info: format!("授权上限 {limit} 积分  ·  开启或提高限额请在私聊中确认"),
            actions: vec![
                command("撤销自动续期授权", "stop")
                    .confirm("关闭 Telegram 自动续期？今后需要在私聊中重新确认报价。"),
            ],
            ..Default::default()
        });
    }
}
