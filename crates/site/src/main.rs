use audnext_site::Site;
use std::io::{IsTerminal, stdin};
use std::process::ExitCode;

const USAGE: &str = "用法：audnext-site https://books.example.org [--login]";

fn prompt(label: &str) -> Result<String, &'static str> {
    rpassword::prompt_password(label).map_err(|_| "无法从终端读取输入")
}

async fn run() -> Result<(), &'static str> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (origin, login) = match args.as_slice() {
        [origin] => (origin, false),
        [origin, flag] if flag == "--login" => (origin, true),
        _ => return Err(USAGE),
    };
    let site = Site::connect(origin).await?;
    let rules = &site.rules;
    println!(
        "初始化待完成={}  维护中={}  网页播放={}  网页下载={}",
        rules.setup_required,
        rules.maintenance,
        rules.web_playback,
        rules
            .web_download
            .map_or_else(|| "未声明".to_string(), |v| v.to_string())
    );
    if login {
        if rules.setup_required || rules.maintenance || !stdin().is_terminal() {
            return Err("请在站点可用时通过交互式终端登录");
        }
        let device = prompt("已有测试设备 UUID（输入隐藏）：")?;
        let id = device.trim().parse().map_err(|_| "设备 UUID 格式有误")?;
        let user = prompt("测试账号（输入隐藏）：")?;
        let password = prompt("密码（输入隐藏）：")?;
        let report = site.inspect(user.trim(), &password, id).await?;
        println!("含音频的书目首页返回 {} 条，已退出", report.page_size);
        if let Some(grants) = report.first_book {
            println!(
                "首项书目权限  播放={}  下载={}",
                grants.play, grants.download
            );
        }
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
