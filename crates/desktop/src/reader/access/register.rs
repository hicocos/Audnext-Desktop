use super::*;
use audnext_site::registration::Draft;
use std::time::Instant;

const EXPIRED: &str = "本次注册信息已过期，请返回账号服务重新填写";

impl Access {
    pub(super) fn registration_shortcut(&self, p: &mut Panel) {
        let Some(policy) = self.site.registration() else {
            p.note.push_str("  ·  当前站点未开放注册");
            return;
        };
        let mut bits = 0;
        let mut hints = vec![
            if policy.invite {
                "需要邀请码"
            } else {
                "开放注册，可选填邀请码"
            }
            .to_string(),
        ];
        if policy.invite {
            bits |= 1;
        }
        if policy.email {
            bits |= 2;
            hints.push("需验证邮箱".into());
        }
        if let Some(bot) = policy.bot {
            bits |= 4;
            hints.push(format!("需绑定 Telegram，请私聊 @{bot} 获取绑定码"));
        }
        let mut row = Entry {
            title: "注册读者账号".into(),
            info: hints.join("  ·  "),
            ..Default::default()
        };
        let prompt = if policy.email {
            "请输入注册信息。发送验证码时不会提交用户名或密码。"
        } else {
            "请核对站点和用户名，再填写注册信息。下一步设置密码。"
        };
        row.actions.push(
            Cmd::new(
                if policy.email {
                    "发送注册验证码"
                } else {
                    "填写注册信息"
                },
                "access.prepare",
            )
            .key(bits)
            .arg(self.ticket)
            .prompt(prompt, ""),
        );
        if policy.email {
            row.actions.push(
                Cmd::new("已有验证码", "access.existing")
                    .key(bits)
                    .arg(self.ticket)
                    .prompt("请填写收到验证码的邮箱和对应注册信息。不会再次发信。", ""),
            );
        }
        p.rows.insert(0, row);
    }

    pub(super) fn prepare_registration(
        &mut self,
        rt: &Runtime,
        input: &str,
        send: bool,
    ) -> Result<Panel> {
        let draft: Draft = serde_json::from_str(input).map_err(|_| "请核对注册信息")?;
        self.site.check_registration(&self.username, &draft)?;
        let mail = self.site.registration().ok_or(STALE)?.email;
        if !send && !mail {
            return Err(STALE);
        }
        if mail
            && send
            && self
                .sent
                .is_some_and(|at| at.elapsed() < Duration::from_secs(60))
        {
            return Err("验证码已发送，请稍后再试或选择「已有验证码」");
        }
        self.reset();
        self.draft = Some(Self::temporary(rt, draft, 600));
        if mail && send {
            self.submit_registration(rt, Step::Mail, Secret::new("", ""), None)
        } else {
            self.password_step(false)
        }
    }

    fn password_step(&self, sent: bool) -> Result<Panel> {
        let policy = self.site.registration().ok_or(STALE)?;
        let mut p = self.base("注册读者账号");
        let mut detail = if sent {
            "验证码已发送，请查收邮件。\n".to_string()
        } else {
            String::new()
        };
        detail.push_str("密码须为 6 至 1024 个字符，不能包含汉字。创建账号后需单独登录。");
        if policy.invite {
            detail.push_str("注册成功将使用邀请码。")
        }
        if policy.bot.is_some() {
            detail.push_str("此账号将与所填绑定码对应的 Telegram 账号关联。")
        }
        p.actions.push(self.back());
        p.rows.push(Entry {
            title: format!("新账号  ·  {}", self.username.as_str()),
            info: detail,
            actions: vec![
                Cmd::new("设置密码并注册", "access.register")
                    .arg(self.ticket)
                    .key(if policy.email { "email" } else { "password" })
                    .prompt(
                        &format!(
                            "在 {} 创建账号 {}。请使用与其他站点不同的密码。",
                            self.site.origin(),
                            self.username.as_str()
                        ),
                        "",
                    ),
            ],
            ..Default::default()
        });
        Ok(p)
    }
    pub(super) fn submit_registration(
        &mut self,
        rt: &Runtime,
        step: Step,
        secret: Secret,
        proof: Option<&Proof>,
    ) -> Result<Panel> {
        let mail = matches!(step, Step::Mail);
        let draft = self
            .draft
            .as_ref()
            .and_then(|slot| slot.lock().unwrap().clone())
            .ok_or(EXPIRED)?;
        let credentials = (!mail).then_some((secret.password.as_str(), secret.code.as_str()));
        let result =
            rt.block_on(
                self.site
                    .register_reader(&self.username, &draft, credentials, proof),
            );
        match result {
            Ok(()) if mail => {
                self.sent = Some(Instant::now());
                self.password_step(true)
            }
            Ok(()) => Ok(self.success("注册成功", "读者账号已创建。".into())),
            Err(CAPTCHA) if proof.is_none() => self.verification(rt, step, secret),
            Err(e) if !mail && audnext_site::download::unavailable(e) => {
                self.reset();
                Err("未收到注册回执。请先返回登录页尝试登录，避免重复提交。")
            }
            Err(e) => Err(e),
        }
    }

    pub(super) fn verification(
        &mut self,
        rt: &Runtime,
        step: Step,
        secret: Secret,
    ) -> Result<Panel> {
        let scene = match step {
            Step::Recover => "recover",
            Step::Mail => "registration_code",
            Step::Register => "join",
            _ => "login",
        };
        let data = rt.block_on(self.site.verification(scene))?;
        let prompt = signin::widget(data)?;
        let ticket = Uuid::new_v4();
        self.challenge = Some((ticket, step));
        self.retain(rt, secret);
        Ok(Panel {
            navigate: "verify".into(),
            next: prompt.to_string_lossy().into_owned(),
            actions: vec![
                Cmd::new("完成验证", "access.verified")
                    .key(ticket)
                    .arg(self.ticket),
            ],
            ..Default::default()
        })
    }
}
