use super::{
    panels::{Command as Cmd, Entry, Panel},
    *,
};
const VERSION: &str = env!("CARGO_PKG_VERSION");
// A zero patch is implicit in the public release name (e.g. v0.2).
fn display_version() -> &'static str {
    VERSION.strip_suffix(".0").unwrap_or(VERSION)
}
fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}
fn help(offline: bool) -> Panel {
    let (key, alt, help) = if cfg!(target_os = "macos") {
        ("⌘", "⌘⌥", "⌘?")
    } else {
        ("Ctrl+", "Ctrl+Alt+", "F1")
    };
    let back = if cfg!(target_os = "macos") {
        "⌘["
    } else {
        "Alt+←"
    };
    let topic = |title: &str, detail: &str| Entry {
        title: title.into(),
        detail: detail.into(),
        ..Default::default()
    };
    let mut p = Panel {
        title: "使用帮助与快捷键".into(),
        note: format!("在书架或专辑页按 {help} 打开帮助。离线时也可以查看。"),
        actions: vec![
            Cmd::new("我的收听", "tools"),
            Cmd::new("关于与更新", "about"),
        ],
        rows: vec![
            topic(
                "查找与播放",
                &format!(
                    "{key}F  搜索书目、章节、书单、书签或下载    {key}K  查找设置和功能\n↓  进入搜索结果    Enter  打开选中的书或定位章节\n{key}Enter  在书架播放选中的书    空格或 {key}P  播放或暂停\n{key}L  打开底栏目录或定位当前章节    {key}J  跳到指定时间\n{key}B  打开书签    {alt}B  在播放处加书签\n{back}  返回上一层面板    Esc  结束搜索或关闭面板"
                ),
            ),
            topic(
                "书库与搜索",
                &format!(
                    "{key}1 至 {key}4  切换书目、作者、演播者和本机下载\n点空搜索框看最近搜索。用 ↑ ↓ 选词，回车重搜，点 × 移除一条。输入关键词后按 ↓ 进入结果，第一项按 ↑ 回到搜索框。\n打开人物作品后可在其中搜索。按 Esc 逐层返回。点页码重访前面的页面，点底栏封面查看选中书的详情。书库里的爱心收藏整本专辑。"
                ),
            ),
            topic(
                "正在收听",
                &format!(
                    "{alt}← / →  快退或快进    {alt}↑ / ↓  上一章或下一章\n{alt}V  音量与设备    {alt}R  片段复听    {alt}M  迷你播放器\n{key}I  专注收听    Esc  退出专注或字幕    {back}  返回\n{alt}0  播放倍速    {alt}1 / 2  减速或加速 0.05 倍\n{alt}S  片头片尾    {alt}E  音效与快节奏    {alt}T  定时关闭"
                ),
            ),
            Entry {
                actions: vec![Cmd::new("迷你播放器设置", "mini")],
                ..topic(
                    "迷你播放器",
                    &format!(
                        "{alt}M  切换主窗口与迷你播放器    {alt}C  在小窗中展开或收为单行\n{key}L  查看正在收听的目录或队列    {key}K  全部设置\n单行模式里，点调节图标打开倍速、片头片尾、音效、定时和音量。在调节图标上滚动可改变音量，右键切换静音。点封面或书名回到专辑。布局、置顶和声音光效按账号保存在本机。"
                    ),
                )
            },
            topic(
                "快速查找设置",
                &format!(
                    "按 {key}K 后输入关键词，如“跳过片头”或“封面 缓存”。只剩一个可直接打开的结果时按回车进入。按 Esc 先清空搜索。用上下方向键换分类，向右进入选项，向左回到分类。按 {back} 返回上一级。从小窗打开设置后，点“回到小窗”继续收听。"
                ),
            ),
            Entry {
                actions: vec![Cmd::new("外观与阅读", "appearance")],
                ..topic(
                    "液态玻璃与经典界面",
                    &format!(
                        "在书架点太阳图标，或按 {key}, 打开外观。登录前点左下角「界面材质」。可以切换到经典，也可以单独降低透明度、减弱动效。拖动字号滑杆预览中文样例，松手保存。材质在这台电脑上共用，系统辅助功能优先。"
                    ),
                )
            },
            topic(
                "在书架上听",
                "首页「接着听」可横向拖动预览上一本或下一本，看到「松开切换」后松手，也可使用左右箭头。点封面右下角的播放键可以直接听，左下角可以打开详情或更多操作。双击书目打开专辑。书库与搜索结果可分别选择网格或列表。点视图图标旁的箭头切换封面大小。窗口收窄后侧栏只显示图标，点左上角菜单可展开。",
            ),
            topic(
                "专辑详情与目录",
                "点封面或「简介」查看、选择和复制介绍。切回目录会保留筛选和顺序。点封面右下角可以播放或暂停，外圈显示全书进度。目录可搜章名、序号或范围（如 5-12）。从底栏选章会保留播放或暂停状态，书单和收藏连播会打开队列。",
            ),
            topic(
                "跳到指定时间",
                &format!(
                    "点目录里一章的时长，或按 {key}J。可以输入秒数、分:秒或时:分:秒，支持毫秒。拖动滑块或用左右箭头预览其他章节，切换「全书」和「章内」会保留预览位置。点「确认定位」才会跳转。"
                ),
            ),
            topic(
                "专注收听",
                &format!(
                    "{key}I  进入或退出专注    {key}L  回到当前\n↑ / ↓  逐行浏览    Page Up / Down  翻页    Home / End  到首尾\n拖动文字或滚动查看前后文。蓝色表示浏览位置，点击一行或按回车定位。绿色行下方的小滑块可在句内或章内定位。拖动时按 Esc 可以取消。"
                ),
            ),
            topic(
                "回听本章的一小段",
                "点时间切到「本章」，整条进度条都用来定位当前章。单集队列只能在本集内定位。玻璃进度条两端的斜纹表示自动跳过的片头片尾，手动拖入仍可听。按住 Shift 拖动可从当前位置精调，松手确认，按 Esc 取消。",
            ),
            Entry {
                actions: vec![
                    Cmd::new("播放设置", "playback"),
                    Cmd::new("音频输出", "output"),
                ],
                ..topic(
                    "继续收听",
                    "在播放设置里选择自动、原音直放或 HLS 转码，以及是否优先本机下载。点倍速可查看预计用时，也可单独记住本书的速度。鼠标停在音量图标上，滚轮调节应用音量，右键切换静音。耳机断开后，选好输出设备再点继续。",
                )
            },
            Entry {
                actions: vec![Cmd::new("音效与快节奏", "sound")],
                ..topic(
                    "在底栏和小窗调整播放",
                    "打开另一本专辑时，底栏和小窗的「片头片尾」和独立倍速仍作用于正在听的书。只改一本书的倍速时，先打开「本书单独记忆倍速」。音效按账号保存。点「恢复原声」后可切回刚才的音效，快节奏独立保留。倍速和音效面板内，把焦点移到预设按钮，用方向键切换。",
                )
            },
            topic(
                "定时与夜间播放器",
                "片头片尾可选常用秒数，也可取打开面板时的已播或剩余秒数。点「还原」撤回本次未保存的修改。拖动区间条左端调片头、右端调片尾，竖线标记打开面板时的进度。过短的章节完整播放。点「保存设置」后生效。定时面板会记住上次的分钟数和章节数。倒计时可延长 5、10 或 15 分钟，最多 6 小时。单独开启夜间播放器后，专辑、字幕和迷你窗口使用深色，返回书架时仍沿用原来的主题。",
            ),
            Entry {
                actions: vec![
                    Cmd::new("下载管理", "transfers"),
                    Cmd::new("存储管理", "storage"),
                ],
                ..topic(
                    "离线前先做什么",
                    "在专辑页点「下载专辑」，等整本下载完。在「本机下载」筛选「可离线」，核对许可后直接关闭应用。下次从登录页打开「离线书架」，在续听卡片继续播放。主动退出账号或改密后，需要重新登录才能打开。",
                )
            },
            Entry {
                actions: vec![Cmd::new("管理下载任务", "transfers")],
                ..topic(
                    "找下载、更新许可和清理空间",
                    &format!(
                        "点专辑页的「下载管理」，也可在专注收听时点封面上的本机标识。按 {key}F 搜索下载，Esc 清空搜索。点「许可提醒」查看已失效或 3 天内到期的许可。完整副本可联网复核。右上角「…」可设置仅非计费下载，或选「整理下载空间」核对后移除本机副本。"
                    ),
                )
            },
            Entry {
                actions: vec![Cmd::new("本机字幕", "subtitles")],
                ..topic(
                    "字幕跟读",
                    "在专辑页打开「字幕跟读」，选整本书或当前音轨，拖入 SRT、VTT 或 LRC 文件，也可点「导入字幕」。预览后点「使用这份字幕」。选中一句可对齐当前播放位置，在「句子操作」里可另存校时后的 SRT。",
                )
            },
            topic(
                "书单和选集",
                "打开「我的书单」搜索书单、书名或单集。用「添加专辑」跨页选书，核对后按选择顺序加入。在专辑「更多」里还可按集数或范围选集，例如 1,5-12。清空搜索并切到「全部」，拖动序号调整本页顺序，或点击序号跨页移动。选集整组移动，组内按集序排列。",
            ),
            topic(
                "书签与笔记",
                "点播放栏的书签按钮标记当前时间，右键点击可回听附近的书签。玻璃进度条用小旗标出书签，靠近时显示时间。在「全部书签」搜索本机保存或已同步的备注，按书籍筛选，点时间按钮回听。长备注可以展开，点「多选」跨页勾选后导出。离线编辑会在原账号联网后同步。点「需核对」比较两边的内容，符合条件时可保留两份。",
            ),
        ],
        ..Default::default()
    };
    if !offline {
        p.rows.push(Entry {
            actions: vec![Cmd::new("进度同步", "sync.center")],
            ..topic("续听位置不同", "打开「进度同步」，核对每台设备的进度。可保留设备或站点位置，也可指定整本书中的时间。确认前会显示目标位置。")
        });
        p.rows.push(Entry {
            actions: vec![Cmd::new("账号中心", "account"), Cmd::new("意见反馈", "feedback")],
            ..topic("账号与站点", "在账号中心管理设备、积分和通知。找不到书可提交求书请求，单本书有问题可从专辑页的「更多」反馈。消息中心可查看回复。")
        });
    }
    p
}

/// The login screen and the sample library must never load an account,
/// even if the system credential store or the network is unavailable.
pub(super) fn start_help() -> Panel {
    let mut p = help(true);
    p.actions.clear();
    for row in &mut p.rows {
        row.actions.clear();
    }
    p.note = format!(
        "Audnext Desktop {}  ·  在本机查看，不会连接站点",
        display_version()
    );
    let intro = [
        (
            "第一次使用",
            "输入站点的 HTTPS 地址、账号和密码。只填站点首页地址，不要填书目链接或 API 路径。也可先浏览示例书架，示例仅用于体验检索，没有音频。",
        ),
        (
            "注册、续期与找回密码",
            "填好站点和用户名后打开「注册·续期·找回」。可按站点要求注册，或用密码查询积分、预览续期码。忘记密码时，请向管理员索取一次性恢复码。",
        ),
        (
            "登录与安全",
            "请核对站点域名。站点要求验证时，在弹窗完成极验或输入本人从站点机器人私聊取得的绑定码。不要向他人发送密码或验证码。",
        ),
        (
            "这台电脑上会保留什么",
            "「记住账号」便于下次填写站点和用户名。「下次自动登录」会使用系统保护的续期凭据，建议只在个人电脑开启。退出登录会停止播放，保留本机下载和设备登记。",
        ),
    ];
    p.rows.splice(
        0..0,
        intro.into_iter().map(|(title, detail)| Entry {
            title: title.into(),
            detail: detail.into(),
            ..Default::default()
        }),
    );
    p.rows.push(changelog());
    p
}

fn changelog() -> Entry {
    Entry {
        title: "更新日志".into(),
        detail: include_str!("../../../../CHANGELOG.md")
            .lines()
            .skip(2)
            .map(|l| l.trim_start_matches('#').trim())
            .collect::<Vec<_>>()
            .join("\n"),
        ..Default::default()
    }
}

impl Reader {
    fn check_version(&self) -> Result<String> {
        if self.offline {
            return Err("离线模式下无法检查更新");
        }
        self.prefer("update.last", &now().to_string())?;
        let latest = self
            .rt
            .block_on(audnext_site::releases::newer(VERSION))?
            .unwrap_or_default();
        self.prefer("update.available", &latest)?;
        Ok(latest)
    }
    // The saved result can outlive the previous installation by six hours.
    fn available_update(&self) -> Result<String> {
        let saved = self.preference("update.available")?;
        if audnext_site::releases::is_newer(&saved, VERSION) == Some(true) {
            Ok(saved)
        } else {
            Ok(String::new())
        }
    }
    pub(super) fn update_reminder(&self) -> String {
        if self.preference("update.auto").unwrap_or_default() != "1" || self.offline {
            return String::new();
        }
        let last = self
            .preference("update.last")
            .unwrap_or_default()
            .parse::<i64>()
            .unwrap_or_default();
        if now() - last >= 6 * 3600 {
            let _ = self.check_version();
        }
        let version = self.available_update().unwrap_or_default();
        let later = self.preference("update.later").unwrap_or_default();
        if later
            .split_once('/')
            .is_some_and(|(v, until)| v == version && until.parse::<i64>().unwrap_or(0) > now())
        {
            String::new()
        } else {
            version
        }
    }
    pub(super) fn about(&self, op: &str, key: &str, arg: i64) -> Result<Panel> {
        let mut note = "Windows 与 macOS · 仅检查公开仓库的桌面正式版".to_string();
        match op {
            "about.help" => return Ok(help(self.offline)),
            "about.auto" => self.prefer("update.auto", if arg == 1 { "1" } else { "0" })?,
            "about.later" => {
                self.prefer("update.later", &format!("{key}/{}", now() + 86400))?;
                note = "此版本将在 24 小时后再次提醒".into();
            }
            "about.check" => {
                let v = self.check_version()?;
                note = if v.is_empty() {
                    "目前没有更新的桌面正式版".into()
                } else {
                    format!("发现新版本 {v}")
                };
            }
            "about.open" => {
                return Ok(Panel {
                    navigate: "releases".into(),
                    ..Default::default()
                });
            }
            _ => {}
        }
        let mut p = Panel {
            title: format!("关于 Audnext Desktop  {}", display_version()),
            actions: vec![Cmd::new("使用帮助与快捷键", "about.help")],
            note,
            ..Default::default()
        };
        if !self.offline {
            let auto = self.preference("update.auto")? == "1";
            p.actions.push(Cmd::new("检查更新", "about.check"));
            p.actions.push(
                Cmd::new(
                    if auto {
                        "关闭自动检查"
                    } else {
                        "开启自动检查"
                    },
                    "about.auto",
                )
                .arg(i64::from(!auto)),
            );
            p.actions.push(Cmd::new("正式发布页", "about.open"));
            let next = self.available_update()?;
            if op != "about.later" && !next.is_empty() {
                p.actions
                    .push(Cmd::new("稍后提醒", "about.later").key(next));
            }
            p.rows.push(Entry{title:"版本提醒".into(),info:"开启后，每 6 小时最多自动检查一次。稍后提醒只影响当前版本。检查不含账号或书库信息。".into(),..Default::default()});
        }
        p.rows.push(changelog());
        Ok(p)
    }
}
