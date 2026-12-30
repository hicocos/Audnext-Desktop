# Audnext Desktop

Audnext 的 Windows 与 macOS 原生有声书客户端。支持在线和离线收听、自动登录、跨设备进度、字幕跟读、书签笔记、书单连播、定时关闭和迷你播放器。两端共用 Android 版的云朵图标。

**[下载 0.9.4](https://github.com/hicocos/Audnext-Desktop/releases/tag/v0.9.4)**　·　**[Windows 安装版 EXE](https://github.com/hicocos/Audnext-Desktop/releases/download/v0.9.4/Audnext-Desktop-0.9.4-Windows-x64-Setup.exe)**　·　[Windows 便携版 ZIP](https://github.com/hicocos/Audnext-Desktop/releases/download/v0.9.4/Audnext-Desktop-0.9.4-Windows-x64.zip)　·　[macOS Apple Silicon](https://github.com/hicocos/Audnext-Desktop/releases/download/v0.9.4/Audnext-Desktop-0.9.4-macOS-arm64.zip)　·　[SHA-256](https://github.com/hicocos/Audnext-Desktop/releases/download/v0.9.4/SHA256SUMS.txt)

Windows 两种包均未签名。Mac 版使用临时签名，未经 Apple 公证。首次使用请先看[安装说明](#安装与更新)。

**0.9.4 支持站点的在线和收听统计。** 登录后，支持该功能的站点会收到平台及当前状态。窗口可见时每分钟更新，实际播放时每 30 秒更新。最小化或隐藏后继续播放也会计入，暂停后停止后台上报。状态请求不含书名或进度，不补传离线状态。

**关闭窗口后默认继续播放和下载。** 点系统托盘图标或 Mac 菜单栏里的 Audnext 恢复。按 `Ctrl+Q` 或 `⌘Q` 完全退出。想让关闭按钮直接退出，请在[外观与阅读](#后台播放和迷你播放器)里关掉「关闭窗口后在后台运行」。

[液态玻璃](#液态玻璃) · [使用自己的站点](#登录自己的站点) · [播放设置](#播放设置与复听) · [键盘快捷键](#键盘快捷键) · [更新日志](CHANGELOG.md) · [架构和进度](docs/phase-one.md) · [本地开发](#本地开发)

| Windows · 发现 | macOS · 账号中心 |
| --- | --- |
| [![在主窗口浏览随心听和人物作品](docs/preview/windows-discover.png)](docs/preview/windows-discover.png) | [![深色模式下的头像、用户名和账号操作](docs/preview/macos-accountnight.png)](docs/preview/macos-accountnight.png) |

| macOS · 我的书单 | Windows · 全部书签 |
| --- | --- |
| [![书单封面、筛选和连播](docs/preview/macos-lists.png)](docs/preview/macos-lists.png) | [![书签位置、备注和多选](docs/preview/windows-notebook.png)](docs/preview/windows-notebook.png) |

| Windows · 离线书架 | macOS · 下载管理 |
| --- | --- |
| [![本机续听卡片、暂停任务和许可状态](docs/preview/windows-offline.png)](docs/preview/windows-offline.png) | [![在本机查找、播放和整理下载](docs/preview/macos-saved.png)](docs/preview/macos-saved.png) |

| Windows · 书库与选中书 | macOS · 搜索结果 |
| --- | --- |
| [![书库封面网格、进度筛选与翻页](docs/preview/windows-catalog.png)](docs/preview/windows-catalog.png) | [![书名、作者与演播信息中的关键词](docs/preview/macos-matches.png)](docs/preview/macos-matches.png) |

| Windows · 书架上的快捷操作 | macOS · 专注收听 |
| --- | --- |
| [![Windows 首页与侧栏](docs/preview/windows-browse.png)](docs/preview/windows-browse.png) | [![macOS 专注收听与字幕](docs/preview/macos-focus.png)](docs/preview/macos-focus.png) |

| Windows · 深色书架 | macOS · 登录 |
| --- | --- |
| [![深色书架](docs/preview/windows-night.png)](docs/preview/windows-night.png) | [![海湾插画与登录表单](docs/preview/macos-login.png)](docs/preview/macos-login.png) |

以上为原生窗口截图，使用合成书目。点击图片查看原图。构建记录中的 `Preview-Windows` 和 `Preview-macOS` 还包含窄窗、迷你播放器及各个操作面板。

## 安装与更新

**从 0.7、0.8、0.9、0.9.1、0.9.2 或 0.9.3 升级**　打开登录页或「我的收听」里的「检查更新」。Windows 安装版可直接点「退出并安装」。便携版和 Mac 版请先退出旧版，再解压替换。无需退出账号。

**从 0.1 至 0.6 升级**　先完全退出旧版。Windows 用户可以直接运行 [0.9.4 安装程序](https://github.com/hicocos/Audnext-Desktop/releases/download/v0.9.4/Audnext-Desktop-0.9.4-Windows-x64-Setup.exe)，安装后从开始菜单打开 Audnext。原来的便携版文件夹仍会保留，旧快捷方式也仍然指向旧版。使用同一系统用户即可沿用设备记录、设置、书签和本机下载。无需为升级退出账号。

| 下载 | 安装方法 |
| --- | --- |
| [Windows x64 安装版（推荐）](https://github.com/hicocos/Audnext-Desktop/releases/download/v0.9.4/Audnext-Desktop-0.9.4-Windows-x64-Setup.exe) | 双击 EXE，按中文向导安装。默认仅安装到当前用户目录，可选桌面快捷方式。卸载时从 Windows 设置的应用列表中选择 Audnext Desktop，用户数据会保留。 |
| [Windows x64 便携版](https://github.com/hicocos/Audnext-Desktop/releases/download/v0.9.4/Audnext-Desktop-0.9.4-Windows-x64.zip) | 完整解压到新文件夹，运行 `Audnext.exe`。保留同一目录下的运行库和资源。 |
| [macOS Apple Silicon](https://github.com/hicocos/Audnext-Desktop/releases/download/v0.9.4/Audnext-Desktop-0.9.4-macOS-arm64.zip) | 解压后把 `Audnext.app` 拖入「应用程序」，升级时选择替换。支持 macOS 13 及以上。 |

Windows 需要 Windows 10 版本 2004 或更高版本，使用极验的站点还需要 [Microsoft Edge WebView2 运行时](https://developer.microsoft.com/microsoft-edge/webview2/)。系统可能提示无法验证开发者。请核对来源和[校验值](https://github.com/hicocos/Audnext-Desktop/releases/download/v0.9.4/SHA256SUMS.txt)，按照系统提示决定是否打开。请勿关闭系统安全功能。

### 以后如何更新

- 登录页点「检查更新」，或在「我的收听 → 帮助与版本」里点「检查更新」。Mac 还可以从菜单栏选择「Audnext → 检查更新」。无需登录即可检查。
- 有新版时点「查看更新」或 Mac 标题栏的版本提示。先看更新摘要和大小，再决定是否下载。可随时取消下载。校验失败时请重试或打开 GitHub 发布页。
- **Windows 安装版**　点「下载安装包」，校验后点「退出并安装」。此操作会停止播放。升级完成后，Audnext 会自动重新打开。
- **Windows 便携版**　点「下载便携包 → 在文件夹中显示」，完整解压到新文件夹，退出旧版后运行新版。想改用安装版，点「改用安装版 → 下载安装包 → 退出并安装」。
- **Mac**　点「下载更新 → 在 Finder 中显示」，解压后退出旧版，再替换「应用程序」中的 Audnext。

从 0.7 开始，默认在启动时检查 GitHub 上的桌面正式版，此后每 6 小时最多自动检查一次。在更新窗口取消勾选「自动检查新版本」即可关闭，手动检查始终可用。选择「24 小时后提醒」只影响这个版本。程序不会自动下载或安装更新。更新请求独立于站点，不携带登录凭据、设备号或书库信息。

| Windows · 新版提醒 | Windows · 安装版升级 |
| --- | --- |
| [![登录前查看新版提醒](docs/preview/windows-update-notice.png)](docs/preview/windows-update-notice.png) | [![查看更新内容和下载大小](docs/preview/windows-update-installed.png)](docs/preview/windows-update-installed.png) |

还可以查看 [Windows 便携版的更新选项](docs/preview/windows-update-portable.png) 和 [Mac 的更新窗口](docs/preview/macos-update.png)。截图使用模拟版本和更新内容，实际版本以正式发布页为准。

应用内下载会核对 GitHub 提供的 SHA-256 和文件大小，打开前再次校验。手动下载时，可在下载目录运行下面的命令，将结果与 `SHA256SUMS.txt` 中的对应行比较。

```powershell
Get-FileHash -Algorithm SHA256 .\Audnext-Desktop-0.9.4-Windows-x64-Setup.exe
Get-FileHash -Algorithm SHA256 .\Audnext-Desktop-0.9.4-Windows-x64.zip
```

```sh
shasum -a 256 Audnext-Desktop-0.9.4-macOS-arm64.zip
```

## 液态玻璃

首次启动默认使用液态玻璃。点登录页左下角的「界面材质」可以在登录前试用。进入书架后点顶部的太阳图标，或按 Windows 的 `Ctrl+,`、Mac 的 `⌘,` 打开「外观与阅读」。

- **液态玻璃**会在圆角处折射背景，高光跟随指针。按住进度、音量、倍速或片头片尾滑块时，滑块会展开，底下的刻度随之弯折。拖选首页或书库的分段选项时，高亮会跟着移动。
- **封面与背景**联动。指针移过封面时，光泽随之移动，封面上的图案和文字保持原位。横向拖动首页「接着听」可以预览邻近书目，出现「松开切换」后松手，横幅随新封面换色。从书架进入专辑、进入专注收听或返回时，封面跟着移动。专注模式会标出当前字幕或章节，并在下方显示这一句或这一章的进度。
- **书库和搜索**　搜索框的边缘跟随鼠标折射背景。最近搜索浮层会柔化下方的书墙，选中书的封面色会映到底栏。列表与网格间切换时，选中的封面随布局移动。等待较久时，放大镜会扫过书脊。空结果插画里的镜片也能跟着鼠标移动。
- **设置面板**从窗口内的背景取色，边缘折射柔化后的色块。打开「外观与阅读」，在「液态玻璃」示例上移动鼠标，可以看到局部放大的波形。拖动字号滑杆会预览中文样例，松手保存。
- **播放条**跟随正在听的书换色。播放键、快进和快退共用一块玻璃底板。按钮下方的高光跟随指针移动，书名旁的小波形随实际输出音量变化。
- **减弱动效**保留玻璃，停用跟随高光、小波形和弹性过渡。**降低透明度**换用实色表面，保留圆角和悬浮布局。选「经典」可恢复原有的平面布局。
- 若选择了玻璃但看到实色，请检查 macOS 的「降低透明度」「增强对比度」，或 Windows 的「透明效果」和对比度主题。应用尊重系统辅助功能选择。

材质和这两个开关由本机当前系统用户的所有站点账号共用。明暗模式与阅读字号仍然可以单独保存到站点。打开夜间播放器后，书架可以继续使用浅色。

## 登录自己的站点

还没有账号或暂时无法登录时，先在登录页填写站点和用户名，再点「注册·续期·找回」。根据站点设置填写邀请码、验证邮箱、绑定 Telegram 或完成人机验证。注册成功后单独登录，注册本身不占用设备名额。会员到期后 7 天内可用密码查询积分、预览续期码并确认续期。忘记密码时向管理员索取一次性恢复码，重置后原登录会话会失效。

[Windows 登录页](docs/preview/windows-login.png) · [Mac 登录页](docs/preview/macos-login.png)

1. 启动应用，填写站点的 HTTPS 源地址、账号和密码，例如 `https://books.example.org`。地址可以带端口或末尾斜杠。请核实域名，勿填写 API 路径。
2. 登录后首页汇总接着听、系列续听和最近上架。如果某一区域加载慢，其他书目可以先打开。看到暂不可用的提示时可点刷新重试。旧站点缺少首页接口时可从收藏开始。「收藏」按最近收藏时间排列。「在听」显示站点已确认的收听进度。「书库」可浏览当前账号有权查看且有音频的书目。书库、作者和演播者每页最多 24 项，收藏和在听每页最多 50 本。
3. 在「收藏」或「在听」中输入关键词会切到「书库」。按 ↓ 进入结果，清空关键词、按 Esc 或点击返回箭头可回到搜索前的栏目和页码。详见[书库与搜索](#书库与搜索)。
4. 在书库中点书目旁的爱心即可收藏整本专辑。在「专辑收藏」中选中一本书，可取消收藏。用「退出登录」结束会话并清除窗口内容。
5. 登录页可以离线查看「使用帮助」和更新日志。有本机下载时，点「离线书架」继续收听。

### 最近账号和局域网

- 勾选「记住账号」后，登录页的「最近使用」可以填入站点和账号。最多保留 8 项，由系统凭据存储保护。移除当前记录会停止播放并退出。站点账号、已登记设备、下载和待同步记录都会保留。
- 推荐使用 HTTPS。仅在可信 Wi-Fi 或有线网络内，可手动输入带端口的 HTTP 私有 IP 地址。必须先确认风险。**HTTP 会以明文发送密码和会话凭据。** 此模式不支持自动登录，网络变化、手动暂停或退出进程后需重新确认。断网时可从登录页打开离线书架。
- 局域网客户端绑定本机网络地址，禁用代理和重定向。只接受标准写法的 IPv4 私有地址和 IPv6 唯一本地地址。HTTPS 证书异常不会触发降级。

### 自动登录

- 在自己的电脑上，可以勾选「下次自动登录」。默认未勾选。开启后，应用会在下次启动时尝试恢复上一次登录的站点和账号，不会自动播放。
- 应用不保存密码和访问 Cookie。续期凭据、站点源地址、用户与设备编号和截止时间由 Windows 当前用户的 DPAPI 或 macOS 钥匙串保护。每次续期会替换旧凭据，登录有效期由站点决定，最长 30 天。
- 「退出登录」会清除自动登录并请求站点注销。断网时可以打开「离线书架」。自动登录失败后，可在登录页清除本机凭据或重新登录。凭据存储不可用时，可以取消勾选后手动登录。
- 如果要在共享电脑上切换用户，先退出账号。自动登录不会跨系统用户共享。

设备号、倍速偏好、同步记录和主动下载的内容保存在本机。首次登录会在站点登记一个设备，后续在同一台电脑上按站点和账号复用设备号。退出不会释放站点设备名额。如设备被撤销，按提示再次登录。需要额外验证时，按站点提示完成极验或输入从站点机器人私聊获取的 12 位 Telegram 绑定码。绑定会关联两个账号，请只用自己的绑定码。Windows 的极验窗口需要 Microsoft Edge WebView2 运行时。

### 账号中心

登录后点侧栏左下角的头像或用户名。自动登录也会从当前站点读取这两项资料。选图和裁剪时，侧栏会保留原头像，确认更换或移除后才更新。

[Windows 浅色账号中心](docs/preview/windows-account.png) · [Windows 深色账号中心](docs/preview/windows-accountnight.png) · [Mac 账号中心](docs/preview/macos-account.png)

- 从侧栏或「我的收听」进入「账号中心」，查看设备、权限和安全记录。撤销其他设备会使其凭据失效并释放名额。修改密码会停止播放，成功后所有设备需要重新登录，保留桌面设备登记。
- 选择 JPEG、PNG 或 WebP，在本机旋转、缩放、裁剪。确认后上传 256 × 256 的 JPEG。也可恢复默认头像。
- 根据站点和账号权限，可验证邮箱、管理 Telegram 提醒、提交意见或求书。在专辑页反馈会附带书目和音频版本。请勿在反馈中填写密码或验证码。
- 「积分与会员」可以查看明细、签到、领取听书积分。站点支持时可选 7、30 或 365 天的积分续期，确认前核对天数和扣费上限。未收到回执时先查积分记录，使用页面提供的原请求重试。已登录的读者也可预览续期码，确认后兑换。
- 「导出个人记录」可申请并逐卷保存站点已同步的进度、书签与历史。导出的 JSON 和笔记文件均为明文，请选择安全的保存位置。

## 打开专辑和播放

选中书目或将鼠标移到封面上，点右下角的播放键即可在原页面收听。网格左下角可以打开专辑详情或更多操作。正在听的书会显示章名和实时进度。选中书目后也可以按 **Ctrl+Enter** 或 **⌘回车**。再次点击正在播放的书可暂停。右键点击书目可打开专辑或执行可用的收藏操作。

1. 在「收藏」「在听」或「书库」双击书目，也可以选中书目后点「详情」或「专辑详情」。详情页展示封面、作者、演播者、系列、纯文字简介与目录。可展开完整简介。没有章节的专辑按音轨列出各集。长目录支持分组、倒序、按标题或序号范围搜索。
2. 在「收藏」「在听」「书库」和「本机下载」中，选中可直接收听的书目后可点「播放」或「继续听」。起播前会核对详情和权限。在线续播通常采用站点已确认的位置。如果同一本书还有未上传的进度，会先尝试补传，再核对本机位置和音频版本。遇到进度冲突，可到「我的收听 → 进度同步」选择位置。双击章节或选择「播放选中章节」可定位到对应章节。暂停时选章或拖动进度条会保持暂停，按「继续」即可从新位置播放。
3. 开始收听后点击时间，可在全书、本章和预计剩余时间之间切换。单集连播时只在本集内定位。悬停或拖动可预览章名、时间和与当前位置的距离，松手才跳转。也可以输入精确的整书时间。停止、切换播放专辑或退出应用时会关闭播放会话。
4. 站点须开放同源播放，账号须有该专辑的播放权限，且当前媒体版本和音轨可用。缺少封面时仍可浏览和播放。指向音量图标，滚动鼠标滚轮可调节应用音量，每格 5%。右键切换静音。在「音频输出」切换设备，耳机断开后重新选择输出，再点继续。下次启动使用系统默认设备。

### 专辑详情与时间定位

| Windows · 悬停章节 | macOS · 专辑简介 |
| --- | --- |
| [![当前章节保留进度，悬停另一章显示播放与定位入口](docs/preview/windows-chapterhover.png)](docs/preview/windows-chapterhover.png) | [![可选择和复制的专辑简介](docs/preview/macos-synopsis.png)](docs/preview/macos-synopsis.png) |

- **查看长目录**　超过 100 章时可按分组定位。章节行直接显示播放与定位操作，指针停留时不会再重复弹出章名。[浅色分组框](docs/preview/windows-chaptergroups.png) · [深色分组框](docs/preview/windows-chaptergroupsnight.png)
- **查看简介**　点封面、简介摘要或「简介」标签。长文可滚动和复制。点「目录」或按 Esc 返回，保留原先的搜索、分组和顺序。
- **直接收听**　点封面右下角播放或暂停。外圈显示全书进度，封面边缘的光随输出音量变化。没有原图时，桌面端在本机绘制替代封面。
- **章内定位**　点目录右侧的章节时长，输入距该章开头的时间。也可以拖动滑块，或点「起点」「25%」「50%」「75%」。上方左右箭头预览前一章或后一章。
- **切换范围**　按 Ctrl+J 或 ⌘J 打开时间面板，支持秒数、分:秒、时:分:秒和最多三位小数。例如第二章从第 8 秒开始，全书的 `00:10.700` 对应章内的 `00:02.700`。切换范围保留实际位置，点「确认定位」才会跳转。暂停时定位仍保持暂停。

### 拖动进度条

| Windows · 章内进度 | macOS · 按住 Shift 精调 |
| --- | --- |
| [![章内进度条和自动跳过的范围](docs/preview/windows-chapter.png)](docs/preview/windows-chapter.png) | [![精调刻度和时间差](docs/preview/macos-fine.png)](docs/preview/macos-fine.png) |

- **回听本章**　播放或暂停时点时间，切到「本章」。整条进度条会展开到当前章，拖到最右侧也会停在章内。再点时间可查看预计剩余时间，恢复全书定位。
- **精调位置**　按住 Shift 再按下鼠标，向左或向右拖动，从当前播放位置小幅回退或前进。松手确认，按 Esc 取消。暂停中定位会保持暂停。
- **读懂标记**　液态玻璃下，圆点是章界，小旗是书签。本章或单集两端的斜纹是自动跳过的范围，仍可手动拖入收听。过短的章节会完整播放。
- **快速回听**　点书签按钮标记当前位置。右键点击同一按钮，选择附近的书签直接回听。小窗也支持。进度条和快捷菜单使用本机已保存的当前音频版本最近 512 条书签，相同位置合并显示。完整笔记可在「全部书签与笔记」查看。

### 播放设置与复听

| Windows · 拖动预览 | macOS · 专注看章 |
| --- | --- |
| [![按住进度条预览目标章节、时间和相对位移](docs/preview/windows-drag.png)](docs/preview/windows-drag.png) | [![按章收听与本章进度](docs/preview/macos-focuschapters.png)](docs/preview/macos-focuschapters.png) |

- 从专辑页、底栏或迷你播放器直接打开「倍速」「片头片尾」「音效」和「定时关闭」。在小窗操作这些面板时，主窗口保持收起。
- 倍速偏离 1× 或开启本书独立倍速时，倍速按钮会高亮。启用音效或快节奏时，音效按钮会高亮。悬停可查看具体设置。底栏与小窗还会标出正在听的书是否设置了片头片尾。
- 鼠标停在倍速按钮上滚动，每格调节 0.05×。点开可从 12 个常用档位选择，或拖动滑杆。只改当前书时，先打开「本书单独记忆倍速」。用快捷键或滚轮微调后，短暂显示生效的倍速和适用范围。面板按打开时的位置和所选倍速估算还要听多久，未播放的专辑显示全书用时。估算未扣除片头片尾和快节奏缩短的静音。
- 音效面板提供原声和 13 种音效，点选即可试听。点「恢复原声」后，可以在同一面板切回刚才的预设，反复对比。「快节奏」可单独开关。倍速和音效的预设按钮获得键盘焦点后，可用方向键切换，Home 和 End 分别跳到第一项和最后一项。
- 「我的收听 → 播放设置」可将快进快退设为 5、10、15、30 或 60 秒，默认 15 秒。接近开头或末尾时，提示按实际跳过的秒数显示。可选续听或手动暂停满 30 秒后回退 3 至 30 秒，默认关闭。精确定位时不回退。
- 「复听」支持整章或自选 A–B 片段，至少 2 秒，可听 2、3、5、10 遍或循环。单集连播时片段需在当前音轨内。跳到片段之外会结束复听。
- 「在线播放方式」默认自动选择，原音解码失败时尝试转码。也可选「仅原音直放」或「优先转码」。下次起播时生效，播放器可查看当前音源与缓冲情况。
- 书单和音频收藏按当前队列连播。单独收听整本专辑时，可根据站点推荐接着播同系列下一卷。离线时只接续唯一可用的相邻下一卷。关闭自动连播后，本书各章仍会连续播放。
- 整本自然播完，站点确认进度已到结尾后自动标为已听完。离线收听等联网补传。单集结束、定时暂停或手动停止不会触发。可在「播放设置」关闭自动标记。

### 专注收听

在专辑页点「专注收听」，或按 **Ctrl+I** / **⌘I**。有本机字幕时，可以在「字幕」和「章节」之间切换。没有字幕时直接看章节。按 Esc 返回进入专注前的页面。

| Windows · 窄窗与 150% 字号 | macOS · 当前句内定位 |
| --- | --- |
| [![窄窗中浏览长句，蓝色行显示可选的起始时间](docs/preview/windows-focuscompact.png)](docs/preview/windows-focuscompact.png) | [![拖动当前句的进度条预览具体时间](docs/preview/macos-focusscrub.png)](docs/preview/macos-focusscrub.png) |

- **跟随播放**　绿色标记跟随当前句或章节。两句之间短暂停顿时，进度条停在句末。点专注页封面可以播放或暂停。
- **先浏览再定位**　上下拖动文字、滚动或按方向键查看前后文。蓝色标记显示待选时间，音频继续按原进度播放。点击一行或按回车从那里听，点「回到当前」恢复跟随。
- **微调时间**　拖动绿色标记下方的小滑块，松手定位。按 Esc 或上下拖出轨道一段距离后松开可以取消。滑块获得焦点时用左右键步进，按住 Shift 每次调整 0.1 秒。点下方的时钟可以预览全书和章内时间。
- **安静收听**　液态玻璃下连续播放 6 秒没有操作时，次要工具会稍微变淡。退出、定时和底部播放控制保持原亮度。移动指针、按键或暂停后恢复。减弱动效、降低透明度和高对比度下不会自动淡化。

### 字幕跟读与笔记

1. 在专辑页点「字幕跟读」，选择整本书或当前音轨，拖入一个本机 SRT、VTT 或 LRC 文件，也可点击「导入字幕」。单个文件上限 4 MiB，支持 UTF-8、带字节序标记的 UTF-16 和 GB18030。整书从书首计时，单轨从当前音轨起点计时。
2. 预览满意后点「使用这份字幕」。可以跟随播放、搜索、选句定位、调字号或校时。「对齐当前」会把整份字幕平移到所选句匹配当前播放位置。可从「句子操作」复听、加书签或另存校时后的 SRT。
3. 字幕副本只留在本机，按账号、书目、版本和音轨区分。在「我的收听 → 本机字幕」可单独移除副本，原文件保持原样。
4. 在「书签」添加笔记，留空时自动使用章节和时间。离线可以编辑，联网后由原账号补传。若其他设备修改过同一书签，先核对两边再选择保留哪一份，适用时可保留两份。支持按整本或当前搜索结果导出 TXT。
5. 用播放栏或小窗的书签按钮立即标记当前时间。「全部书签与笔记」可按书名、章节或备注查询，跨页勾选后导出，也可以回到标记处收听。汇总范围仅限本机创建或已同步到本机的书签。

## 书库与搜索

打开「书库」浏览当前账号能访问的有声书。想看自己的收藏，点左侧「专辑收藏」。想接着听最近播放的书，点「在听」。

| Windows · 最近搜索 | macOS · 深色书库 |
| --- | --- |
| [![按范围重用或移除搜索记录](docs/preview/windows-suggest.png)](docs/preview/windows-suggest.png) | [![深色模式的书墙与玻璃底栏](docs/preview/macos-catalognight.png)](docs/preview/macos-catalognight.png) |

### 从关键词找到一本书

1. 按 **Ctrl+F** 或 **⌘F**，输入书名或人名。书名、作者、演播者等文字中的匹配部分会高亮。点空搜索框可打开最近搜索，输入后仍可用右侧的历史图标打开。
2. 点「作者」或「演播者」，或用下面的快捷键切换范围。点「查看作品」进入人物作品页，接着输入关键词只在此人的作品里查找。
3. 按 **↓** 从输入框进入结果。按回车打开选中项，第一项按 **↑** 可回到输入框。可直接收听的书支持 **Ctrl+Enter** 或 **⌘回车**。
4. 按 **Esc** 逐层收起历史、清空作品内的关键词、回到人物列表，再退回搜索前的书架。原书目仍在时会尽量恢复滚动位置和选中项。站点的翻页记录失效时从第一页重新读取。

| Windows · 人物结果 | macOS · 在作品中继续搜索 |
| --- | --- |
| [![作者头像、作品数量和查看作品入口](docs/preview/windows-authors.png)](docs/preview/windows-authors.png) | [![作者名和作品内搜索框](docs/preview/macos-works.png)](docs/preview/macos-works.png) |

### 筛选、排序和收藏

- **筛选进度**　直接点选或拖选「全部、未开始、在听、已听完」。没有结果时可以保留关键词，单独清除筛选。
- **切换视图**　首次打开书目、搜索结果和本机下载时默认使用封面网格，作者和演播者仍按列表显示。点右上角的视图图标切换，旁边的下箭头可直接选择列表、紧凑封面、标准封面或大封面。旧版手动选过的布局会保留。书库、搜索结果和人物作品分别记住排序。部分站点只支持按书名和相关度排序。
- **收藏和翻页**　点爱心收藏或取消收藏，列表留在当前位置。选中书目后，点底栏封面或「详情」查看专辑。有多页时点页码，可回到第一页、最近访问的前几页或前进一页。
- **本机下载**　选「本机」只在本机文件和记录中查找，可直接筛选「可离线、任务、需处理」。「更多筛选」还提供许可将到期、可接着听、未开始和已播至结尾等选项。

### 最近搜索

仅在按回车提交或打开结果后保留关键词。每个账号下，不同书库范围和本机下载分别保留最近 12 条。书籍分享链接和人物作品内的筛选词不会加入历史。点 × 移除单条，或在「管理」中清空当前范围、关闭并清空该账号的本机记录。

## 找书与个人收听

| Windows · 首页与续听 | macOS · 横拖预览下一本 |
| --- | --- |
| [![Windows 首页与续听横幅](docs/preview/windows-home.png)](docs/preview/windows-home.png) | [![在首页横向拖动时预览下一本书](docs/preview/macos-turn.png)](docs/preview/macos-turn.png) |

- 首页「接着听」可用鼠标横向拖动、右下角的箭头、触控板横滑或 Shift 加滚轮切换最近在听的书。拖动中按 Esc 取消。下方的「最近上架」「系列续听」可以点击或拖选，松手后才切换。点快捷栏右侧的编辑图标可调整顺序和内容，每个账号最多四个入口。窄窗自动收起侧栏文字，点左上角菜单可展开。
- 在侧栏点「发现」，在主窗口切换「随心听」「还没听过」「作者」「演播者」。点「换一批」继续浏览。人物作品支持搜索和返回。发现页单独记住网格或列表偏好。同系列的书从专辑「更多」进入。[Windows 发现页](docs/preview/windows-discover.png) · [Mac 发现页](docs/preview/macos-discover.png)
- 「外观与阅读」提供跟随系统、浅色和深色，文字可调至 80% 至 150%，封面有三种大小。可手动从账号读取或保存明暗模式和字号。夜间播放器、封面大小、播放器时间显示和字幕字号保留在本机。
- 「最近收听」可查看在听和已听完的书目。清理前请核对预览中的范围和条数，最近收听会涉及当前账号的所有书库。单本明细和消息按各自页面的范围处理。
- 书库的进度筛选、搜索范围、历史记录和键盘操作见[书库与搜索](#书库与搜索)。
- 「消息」可以查看站点公告、管理员消息和反馈回复。已读和删除同步到站点。无管理员消息接口的站点仍可查看反馈。
- 在播放器中点爱心收藏当前音频。进入「我的收听」可按专辑或全部音频顺序连播，失效条目会跳过。音频收藏和整本专辑收藏互相独立。
- 从「更多」将整本、当前音频或自选单集加入书单。选集可输入标题、集数或范围，例如 `1,5-12`。在「我的收听」管理书单、调整分组顺序和连播。离线时可打开已缓存的书单，收听具备有效许可的下载。
- 「更多」可以查看收听明细、标记已听完、复制书籍链接或附带进度的链接。把本站分享链接粘贴到书架搜索框后可打开专辑，核对版本后自行选择是否跳转。
- 「我的收听」可切换站点和本机收听统计。本机按北京时间累计实际播放，保留最近 30 天。可设置每日目标，点击日历查看详情。站点数据支持按小时、同期对比及常听前五名，展示内容取决于站点返回。可选择原声或 13 种音效，快节奏模式会缩短较长的静音间隔。
- 「关于与更新」可离线查看桌面更新日志。联网后可[检查并下载新版](#以后如何更新)，也可设置自动检查和提醒。

收藏音频的播放队列里，数量后的「+」表示还有后续页面。到当前页末尾可直接点下一条，或在播放队列里点「继续加载」。从中间页开始时，可点「载入之前的收藏」回到前面的音频。切换时会核对收藏状态和音频版本，遇到网络错误可再次操作。

## 书单和书签

在侧栏打开「我的书单」或「全部书签」。输入关键词直接搜索，按 **Ctrl+F** 或 **⌘F** 聚焦搜索框，按 **Esc** 清除关键词。用 ↓ 进入筛选栏，按 ← 或 → 切换分类。书单和书签的筛选在本机完成。只有「添加专辑」的搜索框会把关键词发送给当前站点，用于查找书库里的专辑。

### 创建和整理书单

1. 点「新建书单」填写名称。点「添加专辑」进入书库，勾选整本专辑。翻页和更换关键词时保留选择。在「核对所选」中确认顺序，点「确认加入」。每次最多加入 100 本。
2. 只想加某几集时，在专辑的「更多」里点「选集加入书单」。可输入标题、集数或范围，例如 `1,5-12`。点「已选」查看清单和总时长，再选择目标书单。整本和单集可以同时存在，已收录的相同条目会跳过。旧站点可能只支持整本。
3. 在书单的「全部」分类清空搜索，拖动左侧序号调整本页顺序。拖动时目标组高亮，按 Esc 取消。跨页时点序号或在「…」中选择「移到指定位置」。向前移动会放在目标组前，向后移动会放在目标组后。同一专辑的选集始终成组，组内按照集数排列。
4. 点书单旁的播放键连播，或在详情里点「从这里听」。筛选只改变显示范围，连播按原书单顺序进行。点「下载书单」会下载条目对应的整本专辑，同一专辑只排队一次。离线打开已缓存的书单时，会跳过本机无法收听的条目。
5. 常听的书单可在「…」里置顶，置顶只影响本机当前账号。重命名、调整顺序和删除会更新站点书单。移出书单不会删除书签、收藏或下载。

| Windows · 跨页选书 | Windows · 拖动选集分组 |
| --- | --- |
| [![选择要加入书单的专辑](docs/preview/windows-listadd.png)](docs/preview/windows-listadd.png) | [![拖动时高亮同组单集](docs/preview/windows-listmove.png)](docs/preview/windows-listmove.png) |

### 找回片段和导出笔记

- 在底栏点书签图标记下当前位置，或从章节菜单在章首添加。按 **Ctrl+B** 或 **⌘B** 查看本书书签。点时间按钮回听，位置条显示在整本书中的位置。
- 「全部书签」收录本机创建和已同步到本机的记录。打开专辑的书签页可以同步更多。搜索书名、章节或备注，点「按书筛选」选择某一本，还能叠加「待处理」和「需核对」筛选。
- 点铅笔编辑，长备注可以展开。在「…」里可复制或删除。点「多选」后可以跨页勾选，在「导出所选」中保存为明文 TXT，请妥善保管。未进入多选时，导出范围是符合当前筛选的所有笔记。
- 离线修改会在原账号联网后同步。如果另一个设备也修改了同一条书签，联网后点「核对两边」对照本机与站点内容。音频版本和标记位置仍匹配时可以保留两份。若站点又发生变化，请重新核对。
- 离线回听需要本机有对应版本的完整下载及有效许可。书单和书签都没有复制音频文件。

| Windows · 本书书签 | macOS · 搜索备注 |
| --- | --- |
| [![书签时间和全书位置](docs/preview/windows-albumbookmarks.png)](docs/preview/windows-albumbookmarks.png) | [![笔记匹配文字高亮](docs/preview/macos-notequery.png)](docs/preview/macos-notequery.png) |

## 查找设置与当前播放

在书架、专辑或迷你播放器按 **Ctrl+K** 或 **⌘K** 打开「我的收听」。从小窗进入后，点右上角「回到小窗」就能回去。

| Windows · 当前播放 | macOS · 迷你播放器设置 |
| --- | --- |
| [![查看当前书目、暂停或打开播放工具](docs/preview/windows-nowtools.png)](docs/preview/windows-nowtools.png) | [![预览展开与单行模式，独立选择声音光效和深色外观](docs/preview/macos-miniprefs.png)](docs/preview/macos-miniprefs.png) |

- **边听边调**　播放时第一组是「当前播放」，显示实际收听的书、章节和进度，可直接暂停或继续播放。倍速、片头片尾、音效、定时和音量都能从这里打开。切书后需重新打开设置，避免误改另一本书。
- **按词查找**　试试 `封面 缓存`、`单行`，或在收听时输入 `跳过片头`。只剩一个能直接打开的结果时按回车即可进入。按 Esc 清空查询。进入子页再返回，原来的分类、查询和位置会保留。
- **键盘操作**　上下键切换分类，向右进入该组。两列布局用方向键移动，在左列再向左可回到分类。左右键可以切换分段选项和小窗布局。点开关旁的说明也能切换。
- **调整外观**　按 **Ctrl+,** 或 **⌘,** 查看材质、阅读字号和封面尺寸。字号每次可调 5%，也能直接选择常用值。明暗模式和字号需要主动选择「保存到账号」才会同步。

| Windows · 外观与阅读 | macOS · 字号预览 |
| --- | --- |
| [![在波形上移动指针查看玻璃折射](docs/preview/windows-materialsample.png)](docs/preview/windows-materialsample.png) | [![预览中文阅读字号](docs/preview/macos-readingscale.png)](docs/preview/macos-readingscale.png) |

## 后台播放和迷你播放器

默认点主窗口或迷你播放器的关闭按钮会隐藏窗口，已开始的播放和下载会继续。要让关闭按钮直接退出，点书架顶部的太阳图标，或按 `Ctrl+,` / `⌘,` 打开「外观与阅读」，关闭「关闭窗口后在后台运行」。这个开关由当前系统用户的所有站点账号共用。

| 平台 | 重新打开 | 完全退出 |
| --- | --- | --- |
| Windows | 单击系统托盘的 Audnext 图标，或再次启动同一位置的程序 | 右击托盘图标选择「退出 Audnext」，或在窗口中按 Ctrl+Q |
| Mac | 点菜单栏图标选择「打开 Audnext」，或点程序坞图标 | 在菜单栏选择「退出 Audnext」，或按 ⌘Q |

隐藏窗口会保留登录状态。共享电脑上离开前请主动退出登录。[Windows 设置](docs/preview/windows-appearance.png) · [Mac 设置](docs/preview/macos-appearance.png)

| Windows · 迷你播放器 | macOS · 迷你播放器 |
| --- | --- |
| [![Windows 播放中的小窗](docs/preview/windows-mini.png)](docs/preview/windows-mini.png) | [![macOS 播放中的小窗](docs/preview/macos-mini.png)](docs/preview/macos-mini.png) |

| Windows · 单行模式 | macOS · 夜间播放器 |
| --- | --- |
| [![单行播放与倒计时](docs/preview/windows-miniline.png)](docs/preview/windows-miniline.png) | [![夜间小窗](docs/preview/macos-mininight.png)](docs/preview/macos-mininight.png) |

| macOS · 单行模式的播放工具 | Windows · 小窗目录 |
| --- | --- |
| [![单行小窗的六个入口](docs/preview/macos-minitools.png)](docs/preview/macos-minitools.png) | [![搜索当前章节](docs/preview/windows-minidirectory.png)](docs/preview/windows-minidirectory.png) |

| Windows · 片头片尾 | macOS · 音效与快节奏 | Windows · 定时关闭 |
| --- | --- | --- |
| [![预览每章可听时长](docs/preview/windows-miniskip.png)](docs/preview/windows-miniskip.png) | [![选择清澈人声，开启快节奏](docs/preview/macos-minisound.png)](docs/preview/macos-minisound.png) | [![延长倒计时或改为按章定时](docs/preview/windows-minitimer.png)](docs/preview/windows-minitimer.png) |

- 播放后点「返回书架」，可以继续搜索、翻页、收藏、管理下载或看其他专辑。书架底部保留封面、当前章节、进度条和播放控件。点底栏封面或书名回到正在收听的专辑。
- 边听边浏览另一本书时，底栏和小窗里的「片头片尾」与本书独立倍速作用于正在听的书。专辑页里的这两项作用于打开的专辑。音效和默认倍速由当前账号共用。
- 点底栏或迷你播放器的目录图标，或按 **Ctrl+L** / **⌘L**，可输入章名、序号或范围（如 `3,6-9`）。点选章节保持当前播放或暂停状态，不会改变书架上的选中项。书单和收藏音频连播时，这个按钮打开播放队列。
- 按 **Ctrl+Alt+M** 或 **⌘⌥M** 切换小窗和主窗口。点小窗的封面或书名直接回到正在播放的专辑。默认展开并置顶，在线和离线都能使用。
- **收为单行**　点小窗的折叠键，或按 **Ctrl+Alt+C** / **⌘⌥C**。靠近屏幕下方时下沿保持原位，靠近上方时上沿保持原位。按同一快捷键可展开。
- **快速调节**　单行模式下点调节图标，选择倍速、片头片尾、音效、定时或应用音量。指针停在这个图标上时，滚轮每格调节应用音量 5%，右键切换静音。静音时图标旁有橙色提示。展开模式有独立的工具按钮和齿轮入口。两种模式都保留目录、书签和完整进度条。
- **记住小窗**　在「我的收听 → 外观与隐私 → 迷你播放器设置」里选布局、置顶和声音光效，按账号保存在本机。也能从「外观与阅读」进入。声音光效使用实际输出音量，暂停、静音或开启减弱动效后停止。
- 在系统支持时可用媒体键暂停、继续和停止播放。系统媒体面板默认只显示应用名，可在「我的收听」允许显示书名、章节和封面。支持上一章、下一章和系统媒体面板定位，实际可用的控件取决于系统。进入系统睡眠或退出应用后不会继续播放。

## 键盘快捷键

| 操作 | Windows | macOS |
| --- | --- | --- |
| 使用帮助 | F1 | ⌘? |
| 完全退出应用 | Ctrl+Q | ⌘Q |
| 搜索书目、目录或字幕 | Ctrl+F | ⌘F |
| 切换到书目、作者、演播者、本机 | Ctrl+1 至 Ctrl+4 | ⌘1 至 ⌘4 |
| 从搜索框进入结果、从第一项回到搜索框 | ↓、↑ | ↓、↑ |
| 选择历史、重搜、移除选中记录 | ↑ / ↓、Enter、Delete | ↑ / ↓、回车、Fn+Delete（⌦） |
| 搜索功能与设置 | Ctrl+K | ⌘K |
| 外观与阅读或登录页的材质菜单 | Ctrl+, | ⌘, |
| 返回上一层面板 | Alt+← | ⌘[ |
| 播放或续听选中的书 | Ctrl+Enter | ⌘回车 |
| 播放或暂停 | 空格或 Ctrl+P | 空格或 ⌘P |
| 专注收听 | Ctrl+I | ⌘I |
| 专注页浏览、翻页 | ↑ / ↓、Page Up / Down | ↑ / ↓、Fn+↑ / ↓ |
| 专注页第一行、最后一行 | Home / End | Fn+← / → |
| 从浏览行开始收听 | Enter | 回车 |
| 专注页回到当前 | Ctrl+L | ⌘L |
| 结束搜索或退出专注 | Esc | Esc |
| 打开选中的书或定位所选章节 | Enter | 回车 |
| 跳到指定时间 | Ctrl+J | ⌘J |
| 打开底栏或小窗目录、定位当前章节 | Ctrl+L | ⌘L |
| 本书书签 | Ctrl+B | ⌘B |
| 在播放位置加书签 | Ctrl+Alt+B | ⌘⌥B |
| 播放倍速 | Ctrl+Alt+0 | ⌘⌥0 |
| 片头片尾 | Ctrl+Alt+S | ⌘⌥S |
| 音效与快节奏 | Ctrl+Alt+E | ⌘⌥E |
| 定时关闭 | Ctrl+Alt+T | ⌘⌥T |
| 减速或加速 0.05× | Ctrl+Alt+1 或 2 | ⌘⌥1 或 2 |
| 快退或快进 | Ctrl+Alt+← 或 → | ⌘⌥← 或 → |
| 上一章或下一章 | Ctrl+Alt+↑ 或 ↓ | ⌘⌥↑ 或 ↓ |
| 音量与输出设备 | Ctrl+Alt+V | ⌘⌥V |
| 片段复听 | Ctrl+Alt+R | ⌘⌥R |
| 主窗口和迷你播放器互相切换 | Ctrl+Alt+M | ⌘⌥M |
| 小窗收为单行或展开 | Ctrl+Alt+C | ⌘⌥C |

按键在对应界面或播放状态可用。打开专辑时，倍速与片头片尾快捷键针对该专辑。在书架或迷你窗口，它们针对正在播放的书。定时始终针对当前播放任务。正在输入文字时，空格留给输入框。弹窗打开时请先完成或取消当前操作。

## 定时关闭

播放或暂停时，点专辑页的「定时关闭」。书架播放栏和迷你播放器也有定时入口。**到点暂停播放，保留收听位置，应用保持打开。**

- 选择「按时间」后，表盘会按本机时间显示预计到点时刻。可选 15、30、60 分钟或输入 1 至 360 分钟。倍速不会改变倒计时，暂停和缓冲期间继续计时。开启「到时播完本章再停」后，时间到且正在播放时会继续至本章结束。
- 按章节可选本章结束或听完 2、3、5、10 章，也可输入 1 至 999 章，当前章节计入总数。书单与收藏里的连续单集按集数计算，最多到这组连续单集结束。手动跳到定时终点或更后面会取消按章定时。
- 定时面板会记住上次设置的分钟数和章数。可延长 5、10 或 15 分钟，按章或按集时可再听一章或一集。「结束时渐弱」可选关闭或 5、10、30、60、120 秒，仅调整应用音量。暂停后再继续，音量会恢复。
- 打开「夜间播放器」，专辑、字幕和迷你窗口单独使用深色。书架仍使用原来的外观，也可在「外观与阅读」中切换。
- 倒计时在切换专辑时保留。手动停止或退出应用会清除定时。「我的收听」默认保留最近一次定时暂停的起点，供第二天回听。可在播放设置中关闭并清除。

## 跳过片头片尾

点「片头片尾」，分别选「关」、5、10、15、30 或 60 秒。也可以拖动滑杆、用加减键逐秒微调或直接输入秒数。点「还原」撤回未保存的修改，点「保存设置」才会生效。播放时可以用打开面板那一刻的章内已播或剩余秒数填入。每项可填 0 至 180 的整数，填 0 关闭该项。点「全部清零」再保存可关闭两项。

- 区间条的彩色部分是保留的音频，竖线标记打开面板时的位置。拖动左端调整片头，拖动右端调整片尾。拖动仅更新预览。没有播放这本书时用首章举例，无法取得时长时不显示区间条。
- 有章节时按章节判断，没有章节时按音轨判断。选集连播时按整集计算。片头和片尾时长之和达到或超过本章或本集长度时，整段完整播放。
- 从章首播放、选择章节或自然连播时应用跳过设置。手动拖动进度条可听到片头片尾。按章定时优先在章末暂停，继续时才跳过下一章片头。跳过的部分不计入实际听时。
- 设置按账号和专辑保存，线上与本机副本共用。离线修改先在本机生效，重新登录原账号后同步。若其他设备已修改，客户端会载入站点值并提示核对。确认要覆盖时再编辑并保存。旧站点不支持同步时，设置仅在本机生效。

## 下载与离线收听

### 断网前准备

1. 在专辑页点「下载专辑」。站点须开放下载入口，账号须有播放和下载权限。也可以从书单批量下载，选集按所属专辑整本下载。下载期间可以继续浏览书架。
2. 在「本机下载」筛选「可离线」，确认需要的书已经下载完成。专辑页会显示许可期限。许可最长 30 天，可能随会员到期而提前结束。
3. 用 Ctrl+Q 或 ⌘Q 完全退出应用。下次从登录页点「离线书架」，打开上次登录账号的本机书目。**主动退出登录会关闭离线入口**，重新登录原账号后恢复。「返回登录」会保留下载。

### 找到上次听的书

在「本机下载」和「离线书架」的第一页，续听卡片优先显示本页最近听过且没播完的书。点播放即可开听，左右切换可以查看其他可听专辑。搜索或筛选时卡片收起。想找更早的记录，在排序菜单选「最近收听」，也可在「更多筛选」选「本机可接着听」。

在线时默认优先在线播放。想直接听本机副本，在专辑页点「本机播放」，或在「播放设置」改为优先使用同版本且许可有效的下载。开启自动换源后，仅在起播遇到网络故障时尝试本机副本。证书、权限或名额问题不会触发换源。

旧版下载可以直接使用。升级后首次打开某条旧音轨时，会校验整个文件并保存分块校验记录。之后在这条音轨里跳转时，只需核对读到的音频块。

### 管理队列和空间

从「本机下载」、专辑页或专注收听时的本机标识打开「下载管理」。也可以在本机书目菜单点「管理这本书」，直接搜索对应书名。同名书目可通过封面、集数和已保存大小区分。

| 需要做的事 | 操作 |
| --- | --- |
| 找到某项下载 | 按 Ctrl+F 或 ⌘F，输入书名、作者、演播者或系列。搜索只查本机，保留分类和排序。按 Esc 清空关键词。 |
| 调整队列 | 点「未完成」。可暂停、继续或让排队的书优先下载。应用退出后保留分片，重新登录原账号后点「继续下载」。 |
| 修复下载 | 点「失败」，选择「重试下载」。文件校验失败时也可联网重试。 |
| 直接听书 | 点「可收听」，选「本机播放」「继续听」或「重新听」。当前收听的书可点「回到播放」，暂停位置会保留。 |
| 更新许可 | 点「许可提醒」查看 3 天内到期或已经失效的许可。联网后可更新单本或批量复核。若站点撤销权限，需要先恢复权限。媒体版本更新后，请移除旧副本再下载。 |
| 整理空间 | 点管理页右上方的「…」→「整理下载空间」。可逐本勾选、选中本页或按状态跨页选择。先核对清单和预计释放的空间，再确认移除。 |
| 控制流量 | 在「…」里开启「仅非计费下载」。系统无法确认网络为非计费时，任务会等待。手动暂停的任务需要自己继续。 |

批量操作中的「全部」作用于当前账号。选择「停止后续」会在当前这本处理完后停下。移除只删除本机音频、分片和下载副本，保留收藏和待同步记录。联网时客户端还会请求释放该设备的下载名额，离线移除时等待站点名额自然到期。

| Windows · 下载进度 | macOS · 本机播放 |
| --- | --- |
| [![专辑页的下载速度和剩余时间](docs/preview/windows-download.png)](docs/preview/windows-download.png) | [![离线收听来源和许可提示](docs/preview/macos-player.png)](docs/preview/macos-player.png) |

[搜索下载](docs/preview/macos-queuefind.png) · [核对清理清单](docs/preview/windows-cleanup.png)

「我的收听 → 存储管理」可查看占用，清除或关闭在线封面缓存。书架优先加载选中和可见的封面。同一页可直接复用已经显示过的图片。跨页复用磁盘缓存时，先向站点确认权限和版本，图片未变就只收确认信息。磁盘缓存上限为 80 MiB 和 1,200 张，退出登录会清理。开启自动登录后，还能在恢复会话时先看到同一书库近 12 小时的新书标题和统计。预览只供查看，联网后自动更新。关闭或清理在线封面缓存也会移除首页预览。下载副本有独立封面。

下载会按网速调整每次请求的数据量。暂停后只保留此前已完整写入的分块，继续时从上一个完整分块的末尾接着下载。

下载按站点、账号和设备隔离。音频、临时分片、封面、专辑信息、字幕副本、书签笔记和进度数据保存在当前系统用户目录下，未额外加密。Windows 使用 `%LOCALAPPDATA%\Audnext\Desktop`，macOS 使用 `~/Library/Application Support/Audnext/Desktop`。共享电脑上请使用独立的系统账号，离开前主动退出登录。

## 倍速与收听进度

在线播放会按倍速、已缓冲时长和实际传输速度调整预读量。HLS 同时加载初始化数据和起播片段。长篇恒定码率 MP3 在文件信息完整、目标附近的音频帧通过校验时能更快跳转。对变码率或没有 Info 标记的长篇 MP3，在同一账号本次登录期间，停止后重开同一音轨也可以从已验证的位置继续定位。首次跳到较远处仍可能需要扫描，索引失效时自动重新核对。遇到短时断流、部分音频没有传完或站点暂时不可用时，会自动重试。拖动进度或停止播放会取消已过时的音频读取。网络长时间不可用、授权失效或文件版本不一致时仍会停止，请检查网络、登录状态和专辑权限。

- 在专辑页、底栏或小窗点倍速按钮，可选 0.5× 至 3×，每档间隔 0.05×，默认 1×。播放中也可切换。可设置账号默认速度，或单独记住本书的速度，以后再改回跟随默认值。偏好在本机按站点、账号和设备隔离。
- 在线播放时，每累计 10 秒实际输出就保存一段收听，暂停、变速、跳转和停止也会分段结算。比如用 2× 听 10 秒，书中位置约前进 20 秒，实际听时只增加 10 秒。缓冲和跳过的部分不计入听时。
- 断网时进度暂存在本机。恢复联网或在原设备重新登录同一账号后，程序会自动核对回执并重试。也可用书架上的同步按钮手动重试。退出不会删除尚未确认的记录。
- 「我的收听 → 进度同步」可以查看待上传的进度、书签和片头片尾设置。联网后打开「查看所有设备的冲突」，核对设备和站点位置，或点「指定整书时间」输入精确到毫秒的位置，例如 `01:12.345`。确认前再次核对章节和时间。
- 如果两台设备同时修改续播位置，Windows 会显示两边的位置和选择按钮。macOS 请点「处理进度冲突」。选择「保留本机」后按本机分支继续同步。选择「保留站点」后，本次会话只补充收听历史，下一次打开专辑时再按站点位置播放。站点版本变化后需重新确认。
- 进度和速度设置存放在用户数据目录的 SQLite 数据库中，未额外加密。清理应用数据前请确认同步完成。服务端已归档的回执或超过提交期限的记录会保留在本机并停止重传。

联网播放下载副本时，如果没有未确认的本机记录，会读取同版本的站点续播位置。离线时优先从本机保存的进度继续。离线收听记录在原账号重新登录后补传。进度提交有独立期限，如果下载时无法取得同步会话，或提交窗口已过期，仍可在离线许可有效时收听，此时只保存本机位置。

## 本地开发

使用 rustup 和仓库内 `rust-toolchain.toml` 指定的 Rust 1.96.0。以下命令均从仓库根目录运行。SQLite 和 FTS5 随 Rust 依赖编译。

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run --locked --release -p audnext-desktop --example shelf_bench
```

### Windows

在装有 Visual Studio 2022、MSVC v143、Windows SDK、C++ 桌面及 WinUI 开发组件的开发者 PowerShell 中运行。首次构建会通过 NuGet 还原 Windows App SDK 和 WebView2 SDK。

```powershell
./apps/windows/build.ps1 -Smoke
python tests/background_smoke.py build/windows/Audnext.exe
python tests/site_smoke.py build/windows/Audnext.exe
python tests/site_smoke.py build/windows/Audnext.exe --downloads
python tests/session_smoke.py build/windows/Audnext.exe
./build/windows/Audnext.exe
```

`-Smoke` 启动 WinUI 窗口，用「森林」查询书架，检查列表有结果后自动退出。应用目录需同时保留 Rust DLL 和 Windows App SDK 运行文件。

在 PowerShell 7 中运行 `./apps/windows/package.ps1`，使用 Inno Setup 6.7 生成 `build/packages/` 下的 EXE 和 ZIP。脚本从同一批发布文件创建两种包，排除调试符号和链接文件。首次打包会下载并校验固定版本的简体中文语言文件。随后可用 `python tests/update_smoke.py build/windows/Audnext.exe` 离线验证新版提醒。

### macOS

使用包含 macOS SDK 的 Xcode 工具链。构建脚本调用 Swift 编译器、链接本机架构的 Rust 静态库并临时签名。

```sh
apps/macos/build.sh
build/macos/Audnext.app/Contents/MacOS/Audnext --smoke
build/macos/Audnext.app/Contents/MacOS/Audnext --ui-smoke
python3 tests/background_smoke.py build/macos/Audnext.app/Contents/MacOS/Audnext
python3 tests/update_smoke.py build/macos/Audnext.app/Contents/MacOS/Audnext
python3 tests/site_smoke.py build/macos/Audnext.app/Contents/MacOS/Audnext
python3 tests/site_smoke.py build/macos/Audnext.app/Contents/MacOS/Audnext --downloads
python3 tests/session_smoke.py build/macos/Audnext.app/Contents/MacOS/Audnext
open build/macos/Audnext.app
```

`--smoke` 检查 Swift 到 Rust 的分页和检索。`--ui-smoke` 在图形会话中打开窗口、读取第一页并验证中文检索。`--measure-startup` 在终端输出从 Swift 入口到显示窗口、到第一页载入的两个样本，不含动态加载和最终屏幕合成时间。

### 验证在线书架

`tests/site_smoke.py` 需要 Python 3 和 OpenSSL。它会启动仅监听本机的临时 HTTPS 服务，仅在测试子进程内信任临时证书。窗口测试使用合成账号、封面和短测试音，覆盖登录、续期、书架、专辑详情、播放、暂停、倍速切换、跳转、进度回执和关闭会话。测试时用独立时钟消费解码样本，正常启动时通过系统默认音频设备出声。Linux 可以直接验证同一套 C 接口。

```sh
cargo build --locked -p audnext-desktop
python3 tests/site_smoke.py target/debug/libaudnext_desktop.so
python3 tests/query_smoke.py target/debug/libaudnext_desktop.so
python3 tests/responsiveness.py target/debug/libaudnext_desktop.so
python3 tests/latency_bench.py target/debug/libaudnext_desktop.so --verify --runs 1 --delay-ms 20
python3 tests/site_smoke.py target/debug/libaudnext_desktop.so --downloads
python3 tests/site_smoke.py target/debug/libaudnext_desktop.so --assist
python3 tests/session_smoke.py --protocol
```

`tests/session_smoke.py` 使用合成凭据。原生测试启动三个独立进程，依次检查勾选登录、轮换后重启恢复、主动退出后不再联网。macOS 测试需要当前用户可访问的已解锁钥匙串。CI 单独创建临时钥匙串。协议测试覆盖过期、损坏、站点暂不可用、身份不匹配、错误延期、撤销和请求中断。

### 复测响应速度

在 Linux 上构建优化版共享核心。以下命令使用合成账号、图片和音频，HLS 和长篇 MP3 测试需要 FFmpeg。播放耗时计到静音输出端收到解码样本为止。

```sh
cargo build --release --locked -p audnext-desktop
library=target/release/libaudnext_desktop.so
python3 tests/latency_bench.py "$library"
python3 tests/latency_bench.py "$library" --kib-s 64 --listen 6
python3 tests/cover_bench.py "$library"
python3 tests/glass_bench.py "$library" --runs 15
python3 tests/latency_bench.py "$library" --format hls
python3 tests/latency_bench.py "$library" --long-mp3
python3 tests/latency_bench.py "$library" --long-mp3 untagged
python3 tests/latency_bench.py "$library" --long-mp3 vbr
cargo test --locked --release -p audnext-desktop --lib audio::mp3::tests -- --include-ignored
```

[浏览与播放速度对比](docs/phase-one.md#浏览与播放速度对比) · [封面加载对比](docs/phase-one.md#封面加载对比) · [玻璃绘制对比](docs/phase-one.md#玻璃绘制对比)

### 验证音频格式

安装 FFmpeg 后可运行 `python3 tests/stream_smoke.py "$library" --speed 3` 验证高倍速播放。默认测试两段各 60 秒的音频。加 `--seconds 600` 可测试连续播放 20 分钟的内容。`--speed 2` 用于复测 2 倍速。测试期间会刷新书架、加载封面、限速并中断部分请求，最后核对跳轨、听时、完播位置和会话关闭。

Linux 下还可运行 `python3 tests/media_formats.py target/debug/libaudnext_desktop.so`，验证 MP3、M4A/AAC、FLAC、Ogg Vorbis 的在线与离线播放，以及分片 MP4 HLS 在线播放。FFmpeg 仅用于生成测试数据，客户端运行时无需安装。原生平台用 `cargo test --release --locked -p audnext-desktop --lib audio::output::tests -- --nocapture` 检查音频回调。没有默认输出设备时会报告跳过设备测试。

### 命令行探测

```sh
cargo run --locked -p audnext-site -- https://books.example.org
```

默认只读公开站点规则。交互式登录、读取权限和退出的使用方法见[站点探测说明](crates/site/README.md)。工具不将账号或书目导入桌面窗口。

## 实现与测量

| 位置 | 作用 |
| --- | --- |
| [crates/site](crates/site/src/session.rs) | 同源 HTTPS 登录、续期和退出。访问与续期 Cookie 按路径严格区分 |
| [在线书架](crates/desktop/src/reader.rs) | 串行管理阅读器状态、设备登记、服务器游标和当前页可操作的 UUID，独立的只读请求可以并行 |
| [辅助面板](crates/desktop/src/reader) | 账号、书单、收藏、足迹、播放设置、下载、字幕和导出的操作与快照 |
| [本机字幕](crates/desktop/src/captions) | 字幕格式解析、时间同步和本机副本管理 |
| [开发测试用书架](crates/desktop/src/lib.rs) | 用 SQLite FTS5 检索连续中文字符，书名和作者独立索引。演示数据 ID 连续，空查询直接按主键跳页 |
| [include/audnext.h](include/audnext.h) | 原生界面共享的 C 接口。每个书架由单一后台队列持有，界面在释放结果页前复制文字 |
| [专辑详情](crates/desktop/src/album.rs) | 生成目录、过滤简介、校验可播性、将受限尺寸的缩略图统一为 PNG |
| [站点媒体](crates/site/src/media.rs) | 创建、轮询、选择、续期与关闭播放会话，校验媒体路径、范围和版本 |
| [下载协议](crates/site/src/download.rs) | 获取下载清单，校验资源路径、范围、ETag 与许可时间 |
| [离线书架](crates/desktop/src/downloads) | 串行队列、分片续传、文件校验、授权复核与本机书签 |
| [自动登录](crates/desktop/src/vault.rs) | 系统凭据保护、轮换时的跨进程互斥与清除 |
| [播放时间轴](crates/desktop/src/playback.rs) | 校验整书毫秒坐标、音轨边界、资源区间和后续窗口 |
| [液态玻璃](crates/desktop/src/ffi/glass) | 共享折射、封面取色、玻璃轨道、播放键与弹簧动画 |
| [音频引擎](crates/desktop/src/audio) | Symphonia 解码，WSOLA 变速，CPAL 通过 WASAPI 或 Core Audio 播放 |
| [定时与跳过](crates/desktop/src/audio/assist.rs) | 倒计时、章末暂停、音量渐弱、片头片尾边界及手动定位 |
| [跳过设置同步](crates/desktop/src/skip.rs) | 本机规则、按专辑排队、离线补传、版本冲突与幂等重试 |
| [进度同步](crates/desktop/src/progress) | 以实际输出帧计时，SQLite 保存批次与回执，按分支恢复并处理冲突 |
| [apps/windows](apps/windows) | C++/WinRT 与 WinUI 3。工作线程合并待处理请求，界面丢弃过期结果 |
| [apps/macos](apps/macos) | Swift 与 AppKit。独立 actor 访问书架，搜索变化取消旧任务 |

`shelf_bench` 分开记录生成数据并建索引的时间和各类查询延迟。每类预热 5 次，再取 100 次样本，按最近秩统计 P50、P95、P99 和最大值。查询包含最多 101 条记录的读取与字符串分配，额外一条用于判断能否翻页。数据在内存中，结果不包含窗口绘制、键盘输入等待、封面、网络或磁盘读取。跨机器比较应保留硬件和操作系统信息。

封面加载对比只计入共享核心的请求、解码和缓存。原生窗口滚动帧时间、真实起播延迟、跨轨间隔与长时间播放功耗需要在实际设备上另外测量。接口依据 [Audnext OpenAPI](https://github.com/hicocos/Audnext/blob/main/api/openapi.json) 和[播放与同步协议](https://github.com/hicocos/Audnext/blob/main/docs/develop/playback.md)。
