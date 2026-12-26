# Audnext Desktop

[第一期架构、实测结果与未完成项](docs/phase-one.md)

Audnext 的 Windows 与 macOS 原生桌面客户端。支持 HTTPS 站点登录、自动登录、后台播放、迷你播放器、定时关闭、跳过片头片尾、收藏、在听记录、书库检索、专辑详情、封面、在线音频播放、保留音调的倍速播放、跨设备进度同步、整本下载与离线收听。

## 登录自己的站点

1. 启动应用，填写站点的 HTTPS 源地址、账号和密码，例如 `https://books.example.org`。地址可以带端口或末尾斜杠。请核实域名，勿填写 API 路径。
2. 登录后默认显示「收藏」，按最近收藏时间排列。「在听」显示站点已确认的收听进度。「书库」可浏览当前账号有权查看且有音频的书目，每页最多 50 本。
3. 在「收藏」或「在听」中输入关键词会切到「书库」，支持书名、作者、演播者等站点检索字段。清空关键词恢复书库首页。按「刷新」从当前栏目首页重新读取。
4. 在「收藏」或「书库」单击书目，使用「加入收藏」或「取消收藏」。操作会保存到当前账号。用「退出登录」结束会话并清除窗口内容。
5. 登录页的「浏览示例书架」独立生成 10 万条模拟书目，不会联系站点。

### 自动登录

- 在自己的电脑上，可以勾选「下次自动登录」。默认未勾选。开启后，应用会在下次启动时尝试恢复上一次登录的站点和账号，不会自动播放。
- 应用不保存密码和访问 Cookie。续期凭据、站点源地址、用户与设备编号和截止时间由 Windows 当前用户的 DPAPI 或 macOS 钥匙串保护。每次续期会替换旧凭据，登录有效期由站点决定，最长 30 天。
- 「退出登录」会清除自动登录并请求站点注销。断网时可以打开「离线书架」。自动登录失败后，可在登录页清除本机凭据或重新登录。凭据存储不可用时，可以取消勾选后手动登录。
- 如果要在共享电脑上切换用户，先退出账号。自动登录不会跨系统用户共享。

设备号、倍速偏好、同步记录和主动下载的内容保存在本机。首次登录会在站点登记一个设备，后续在同一台电脑上按站点和账号复用设备号。退出不会释放站点设备名额。如设备被撤销，按提示再次登录。极验暂未接入，Telegram 验证请先在网页完成。

## 打开专辑和播放

1. 在「收藏」「在听」或「书库」双击书目，也可以选中书目后点「专辑详情」。详情页展示封面、作者、演播者、系列、纯文字简介与目录。没有章节的专辑按音轨列出各集。
2. 点「播放」由站点决定起始位置，通常从上次确认的进度继续。双击章节或选择「播放选中章节」可定位到对应章节。暂停时选章或拖动进度条会保持暂停，按「继续」即可从新位置播放。
3. 播放时可暂停、快退或快进 15 秒、拖动整书进度条。当前音轨或窗口结束后会继续下一段。停止、切换播放专辑或退出应用时会关闭播放会话。
4. 站点须开放同源播放，账号须有该专辑的播放权限，且当前媒体版本和音轨可用。缺少封面时仍可浏览和播放。请确认系统默认音频输出设备可用。

## 后台播放和迷你播放器

- 播放后点「返回书架」，可以继续搜索、翻页、收藏、管理下载或看其他专辑。书架底部保留封面、当前章节、进度条和播放控件。点「展开」回到正在收听的专辑。
- 点「迷你播放器」切到小窗。小窗默认置顶，可切换置顶、暂停、继续、前后跳 15 秒、拖动进度、调倍速和停止。点「展开」恢复主窗口。在线和下载的专辑均支持。
- 最小化窗口后仍可收听。播放或暂停时关闭主窗口会转入迷你播放器。关闭迷你窗口会退出应用，也可以先停止播放再关闭主窗口。macOS 可随时按 ⌘Q 退出。
- 在系统支持时可用媒体键暂停、继续和停止播放。系统媒体面板仅显示应用名。进入系统睡眠或退出应用后不会继续播放。

## 定时关闭

播放或暂停时，点专辑页的「定时关闭」。书架播放栏和迷你播放器也有定时入口。**到点暂停播放，保留收听位置，应用保持打开。**

- 按时间可选 15、30、60 分钟或输入 1 至 360 分钟。倍速不会改变倒计时，暂停和缓冲期间继续计时。勾选「到时播完本章再停」后，时间到且正在播放时会继续至本章结束。
- 按章节可选本章结束或听完 2、3、5、10 章，当前章节计入总数。若剩余章数不足，播放至专辑结束。手动跳到定时终点或更后面会取消按章定时。
- 可延长 5 分钟、再听一章或取消定时。勾选「最后 5 秒渐弱」仅调整 Audnext 的播放音量。暂停后再继续，音量会恢复。
- 倒计时在切换专辑时保留，按章定时只用于当前专辑。手动停止或退出应用会清除定时。

## 跳过片头片尾

在专辑页点「片头片尾」，分别输入每章要跳过的片头和片尾秒数，点「保存」。每项可填 0 至 180 的整数，填 0 关闭该项。点「全部清零」再保存可关闭两项。

- 有章节时按章节判断，没有章节时按音轨判断。片头和片尾时长之和达到或超过章节长度时，完整播放这一章。
- 从章首播放、选择章节或自然连播时应用跳过设置。手动拖动进度条可听到片头片尾。按章定时优先在章末暂停，继续时才跳过下一章片头。跳过的部分不计入实际听时。
- 设置按账号和专辑保存，线上与本机副本共用。离线修改先在本机生效，重新登录原账号后同步。若其他设备已修改，客户端会载入站点值并提示核对。确认要覆盖时再编辑并保存。旧站点不支持同步时，设置仅在本机生效。

## 下载与离线收听

1. 登录后打开专辑，点「下载专辑」。站点须开放相应入口，账号须有播放和下载权限。应用会按队列下载整本音频，可以返回书架继续浏览。
2. 在「本机下载」查看任务、可离线收听的数量和已保存的音频大小，按书名或作者搜索。打开任务可以暂停、续传或重试。退出应用会暂停未完成的任务，重新登录同一账号后点「继续下载」。
3. 等状态变为「已下载」，在专辑页点「本机播放」。也可从「本机下载」打开专辑。选择「在线播放」仍会使用站点音频。文件校验失败时，联网后点「重试下载」修复。
4. 准备断网使用时，直接退出应用。下次在登录页点「离线书架」，即可打开上次登录账号的下载，无需联网。**主动退出登录会关闭这个入口**，下次需要登录原账号。离线书架的「返回登录」不会移除下载。
5. 离线许可由站点签发，最长 30 天，可能因会员到期提前结束。联网打开本机副本时会复核许可。失效后可在「本机下载」点「更新许可」。如果站点撤销权限，需先恢复权限。如果媒体版本变更，请移除旧副本再下载。
6. 停止播放并暂停下载后，可在详情页点「移除下载」并确认。操作仅删除本机的专辑副本，保留收藏和待同步记录。联网时还会请求释放该设备的下载名额，离线移除时等待站点名额自然到期。

下载按站点、账号和设备隔离。音频、临时分片、封面、专辑信息和进度数据保存在当前系统用户目录下，未额外加密。Windows 使用 `%LOCALAPPDATA%\Audnext\Desktop`，macOS 使用 `~/Library/Application Support/Audnext/Desktop`。共享电脑上请使用独立的系统账号，离开前主动退出登录。

## 倍速与收听进度

- 在专辑页的倍速菜单选择 0.5× 至 3×，每档间隔 0.25×，默认 1×。播放中也可切换。偏好按站点、账号和本机设备分别保存。
- 在线播放时，每累计 10 秒实际输出就保存一段收听，暂停、变速、跳转和停止也会分段结算。比如用 2× 听 10 秒，书中位置约前进 20 秒，实际听时只增加 10 秒。缓冲和跳过的部分不计入听时。
- 断网时进度暂存在本机。恢复联网或在原设备重新登录同一账号后，程序会自动核对回执并重试。也可用书架上的同步按钮手动重试。退出不会删除尚未确认的记录。
- 如果两台设备同时修改续播位置，Windows 会显示两边的位置和选择按钮。macOS 请点「处理进度冲突」。选择「保留本机」后按本机分支继续同步。选择「保留站点」后，本次会话只补充收听历史，下一次打开专辑时再按站点位置播放。站点版本变化后需重新确认。
- 进度和速度设置存放在用户数据目录的 SQLite 数据库中，未额外加密。清理应用数据前请确认同步完成。服务端已归档的回执或超过提交期限的记录会保留在本机并停止重传。

联网播放下载副本时，如果没有未确认的本机记录，会读取同版本的站点续播位置。离线时优先从本机书签继续。离线收听记录在原账号重新登录后补传。进度提交有独立期限，如果下载时无法取得同步会话，或提交窗口已过期，仍可在离线许可有效时收听，此时只保存本机位置。

示例书架不含音频，不会提交进度。

## 试用原型

在 [Desktop 构建记录](https://github.com/hicocos/Audnext-Desktop/actions/workflows/desktop.yml)中选择通过的构建，在 Artifacts 下载对应平台的压缩包。原型供开发测试，Windows 应用未签名，macOS 使用临时签名，未公证。

- Windows x64 请完整解压，保留同目录的 Visual C++ 和 Windows App SDK 运行库，启动 `Audnext.exe`。
- macOS 13 及以上请解压内部的 `Audnext-macOS.zip`，打开 `Audnext.app`。当前构建面向 Apple Silicon。
- 在示例书架的搜索框输入「森林」「林舟」或「099987」分别体验书名、作者和编号检索。清空输入恢复全部书目。每页 100 条。

## 本地开发

使用 rustup 和仓库内 `rust-toolchain.toml` 指定的 Rust 1.96.0。以下命令均从仓库根目录运行。SQLite 和 FTS5 随 Rust 依赖编译。

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run --locked --release -p audnext-desktop --example shelf_bench
```

### Windows

在装有 Visual Studio 2022、MSVC v143、Windows SDK、C++ 桌面及 WinUI 开发组件的开发者 PowerShell 中运行。首次构建会通过 NuGet 还原 Windows App SDK。

```powershell
./apps/windows/build.ps1 -Smoke
python tests/site_smoke.py build/windows/Audnext.exe
python tests/site_smoke.py build/windows/Audnext.exe --downloads
python tests/session_smoke.py build/windows/Audnext.exe
./build/windows/Audnext.exe
```

`-Smoke` 启动 WinUI 窗口，用「森林」查询书架，检查列表有结果后自动退出。应用目录需同时保留 Rust DLL 和 Windows App SDK 运行文件。

### macOS

使用包含 macOS SDK 的 Xcode 工具链。构建脚本调用 Swift 编译器、链接本机架构的 Rust 静态库并临时签名。

```sh
apps/macos/build.sh
build/macos/Audnext.app/Contents/MacOS/Audnext --smoke
build/macos/Audnext.app/Contents/MacOS/Audnext --ui-smoke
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
python3 tests/site_smoke.py target/debug/libaudnext_desktop.so --downloads
python3 tests/site_smoke.py target/debug/libaudnext_desktop.so --assist
python3 tests/session_smoke.py --protocol
```

`tests/session_smoke.py` 使用合成凭据。原生测试启动三个独立进程，依次检查勾选登录、轮换后重启恢复、主动退出后不再联网。macOS 测试需要当前用户可访问的已解锁钥匙串。CI 单独创建临时钥匙串。协议测试覆盖过期、损坏、站点暂不可用、身份不匹配、错误延期、撤销和请求中断。

Linux 安装 FFmpeg 后可运行 `python3 tests/media_formats.py target/debug/libaudnext_desktop.so`，额外验证 MP3、M4A/AAC、FLAC、Ogg Vorbis 的在线与离线播放，以及分片 MP4 HLS 在线播放。FFmpeg 仅用于生成测试数据，客户端运行时无需安装。原生平台用 `cargo test --release --locked -p audnext-desktop --lib audio::output::tests -- --nocapture` 检查音频回调。没有默认输出设备时会报告跳过设备测试。

### 命令行探测

```sh
cargo run --locked -p audnext-site -- https://books.example.org
```

默认只读公开站点规则。交互式登录、读取权限和退出的使用方法见[站点探测说明](crates/site/README.md)。工具不将账号或书目导入原型窗口。

## 实现与测量

| 位置 | 作用 |
| --- | --- |
| [crates/site](crates/site/src/session.rs) | 同源 HTTPS 登录、续期和退出。访问与续期 Cookie 按路径严格区分 |
| [在线书架](crates/desktop/src/reader.rs) | 串行访问站点、设备登记、服务器分页游标和当前页可操作的 UUID |
| [示例书架](crates/desktop/src/lib.rs) | 用 SQLite FTS5 检索连续中文字符，书名和作者独立索引。演示数据 ID 连续，空查询直接按主键跳页 |
| [include/audnext.h](include/audnext.h) | 原生界面共享的 C 接口。每个书架由单一后台队列持有，界面在释放结果页前复制文字 |
| [专辑详情](crates/desktop/src/album.rs) | 生成目录、过滤简介、校验可播性、将受限尺寸的缩略图统一为 PNG |
| [站点媒体](crates/site/src/media.rs) | 创建、轮询、选择、续期与关闭播放会话，校验媒体路径、范围和版本 |
| [下载协议](crates/site/src/download.rs) | 获取下载清单，校验资源路径、范围、ETag 与许可时间 |
| [离线书架](crates/desktop/src/downloads) | 串行队列、分片续传、文件校验、授权复核与本机书签 |
| [自动登录](crates/desktop/src/vault.rs) | 系统凭据保护、轮换时的跨进程互斥与清除 |
| [播放时间轴](crates/desktop/src/playback.rs) | 校验整书毫秒坐标、音轨边界、资源区间和后续窗口 |
| [音频引擎](crates/desktop/src/audio) | Symphonia 解码，WSOLA 变速，CPAL 通过 WASAPI 或 Core Audio 播放 |
| [定时与跳过](crates/desktop/src/audio/assist.rs) | 倒计时、章末暂停、音量渐弱、片头片尾边界及手动定位 |
| [跳过设置同步](crates/desktop/src/skip.rs) | 本机规则、按专辑排队、离线补传、版本冲突与幂等重试 |
| [进度同步](crates/desktop/src/progress) | 以实际输出帧计时，SQLite 保存批次与回执，按分支恢复并处理冲突 |
| [apps/windows](apps/windows) | C++/WinRT 与 WinUI 3。工作线程合并待处理请求，界面丢弃过期结果 |
| [apps/macos](apps/macos) | Swift 与 AppKit。独立 actor 访问书架，搜索变化取消旧任务 |

`shelf_bench` 分开记录生成数据并建索引的时间和各类查询延迟。每类预热 5 次，再取 100 次样本，按最近秩统计 P50、P95、P99 和最大值。查询包含最多 101 条记录的读取与字符串分配，额外一条用于判断能否翻页。数据在内存中，结果不包含窗口绘制、键盘输入等待、封面、网络或磁盘读取。跨机器比较应保留硬件和操作系统信息。

后续将测量封面滚动帧时间、真实起播延迟、跨轨间隔与长时间播放功耗。接口依据 [Audnext OpenAPI](https://github.com/hicocos/Audnext/blob/main/api/openapi.json) 和[播放与同步协议](https://github.com/hicocos/Audnext/blob/main/docs/develop/playback.md)。
