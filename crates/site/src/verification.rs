//! The only values allowed across the embedded verification boundary are
//! public widget options and the four fields of a fresh provider result.
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const CAPTCHA: &str = "需要完成人机验证";
pub const TELEGRAM: &str = "请填写机器人私聊提供的 Telegram 绑定码";
pub const BAD_CODE: &str = "请输入机器人提供的 12 位绑定码";
const CONFIG: &str = "站点验证设置已变更，请刷新后重试";
const PROOF: &str = "人机验证结果无效，请重新验证";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Proof {
    lot_number: String,
    captcha_output: String,
    pass_token: String,
    gen_time: String,
}

impl Proof {
    pub fn parse(raw: &str) -> Result<Self> {
        if raw.len() > 32768 {
            return Err(PROOF);
        }
        let v: Self = serde_json::from_str(raw).map_err(|_| PROOF)?;
        for (field, max) in [
            (&v.lot_number, 128),
            (&v.captcha_output, 16384),
            (&v.pass_token, 2048),
        ] {
            if field.trim().is_empty() || field.len() > max || field.chars().any(char::is_control) {
                return Err(PROOF);
            }
        }
        if v.gen_time.len() != 10 || !v.gen_time.bytes().all(|c| c.is_ascii_digit()) {
            return Err(PROOF);
        }
        Ok(v)
    }
}
impl Drop for Proof {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.lot_number.zeroize();
        self.captcha_output.zeroize();
        self.pass_token.zeroize();
        self.gen_time.zeroize();
    }
}

pub fn bot_name(raw: &str) -> bool {
    (1..=64).contains(&raw.len()) && raw.bytes().all(|v| v.is_ascii_alphanumeric() || v == b'_')
}
pub fn check_code(raw: &str) -> Result<()> {
    if raw.len() > 32
        || !raw.is_ascii()
        || raw
            .bytes()
            .filter(|v| !v.is_ascii_whitespace() && *v != b'-')
            .count()
            != 12
        || raw
            .bytes()
            .any(|v| !v.is_ascii_whitespace() && v != b'-' && !v.is_ascii_alphanumeric())
    {
        return Err(BAD_CODE);
    }
    Ok(())
}
#[derive(Deserialize)]
struct Config {
    timeout_ms: u32,
    language: String,
    hide_success: bool,
    outside_close: bool,
    scenes: std::collections::HashMap<String, Scene>,
}
#[derive(Deserialize)]
struct Scene {
    mode: String,
    captcha_id: String,
    risk_type: Option<String>,
}

impl Site {
    pub fn telegram_bot(&self) -> Option<&str> {
        self.rules
            .telegram_service
            .as_deref()
            .or(self.rules.telegram_bot.as_deref())
            .filter(|v| bot_name(v))
    }

    pub async fn verification(&self, scene: &str) -> Result<Value> {
        if !matches!(
            scene,
            "login" | "avatar" | "checkin" | "recover" | "registration_code" | "join"
        ) {
            return Err(CONFIG);
        }
        let site: Rules = read(
            self.send(self.http.get(format!("{}/api/v1/site", self.origin)))
                .await?,
        )
        .await?;
        let config: Config =
            serde_json::from_value(site.geetest.ok_or(CONFIG)?).map_err(|_| CONFIG)?;
        let setup = config.scenes.get(scene).ok_or(CONFIG)?;
        if !(3000..=15000).contains(&config.timeout_ms)
            || !matches!(
                config.language.as_str(),
                "auto" | "zho" | "zho-tw" | "zho-hk" | "eng" | "jpn" | "kor"
            )
            || setup.captcha_id.len() != 32
            || !setup.captcha_id.bytes().all(|n| n.is_ascii_hexdigit())
        {
            return Err(CONFIG);
        }
        let mut options = json!({
            "captchaId":setup.captcha_id, "product":"bind", "protocol":"https://",
            "timeout":config.timeout_ms,"hideSuccess":setup.mode=="invisible"||config.hide_success,
            "mask":{"outside":config.outside_close},
        });
        if config.language != "auto" {
            options["language"] = config.language.into();
        }
        match setup.mode.as_str() {
            "smart" => (),
            "slide" | "invisible" => {
                let challenge: Scene = read(
                    self.send(
                        self.http
                            .post(format!("{}/api/v1/geetest/challenge", self.origin))
                            .header(ORIGIN, &self.origin)
                            .json(&json!({"scene":scene})),
                    )
                    .await?,
                )
                .await?;
                let risk = challenge
                    .risk_type
                    .filter(|v| !v.trim().is_empty() && v.len() <= 4096)
                    .ok_or(CONFIG)?;
                if challenge.mode != setup.mode || challenge.captcha_id != setup.captcha_id {
                    return Err(CONFIG);
                }
                options["riskType"] = risk.into();
            }
            _ => return Err(CONFIG),
        }
        Ok(json!({"options":options,"mode":setup.mode}))
    }
}
