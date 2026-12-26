# Audnext Desktop

[第一期架构、实测结果与未完成项](docs/phase-one.md)

适用于 Windows 与 macOS 的 Audnext 桌面客户端。第一阶段先验证两端原生窗口、共享检索核心及站点连接。当前应用可以浏览、搜索和翻页。主窗口使用启动时在内存中生成的 10 万条演示书目，关闭后即释放。真实书架登录和音频播放尚未接入界面。

## 试用原型

在 [Desktop 构建记录](https://github.com/hicocos/Audnext-Desktop/actions/workflows/desktop.yml)中选择通过的构建，在 Artifacts 下载对应平台的压缩包。原型供开发测试，Windows 应用未签名，macOS 使用临时签名，未公证。

- Windows x64 请完整解压，保留同目录运行库，启动 `Audnext.exe`。
- macOS 13 及以上请解压内部的 `Audnext-macOS.zip`，打开 `Audnext.app`。当前 CI 按构建机器架构打包。
- 在搜索框输入「森林」「林舟」或「099987」分别体验书名、作者和编号检索。清空输入恢复全部书目。每页 100 条。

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
./build/windows/Audnext.exe
```

`-Smoke` 启动 WinUI 窗口，用「森林」查询书架，检查列表有结果后自动退出。应用目录需同时保留 Rust DLL 和 Windows App SDK 运行文件。

### macOS

使用包含 macOS SDK 的 Xcode 工具链。构建脚本调用 Swift 编译器、链接本机架构的 Rust 静态库并临时签名。

```sh
apps/macos/build.sh
build/macos/Audnext.app/Contents/MacOS/Audnext --smoke
build/macos/Audnext.app/Contents/MacOS/Audnext --ui-smoke
open build/macos/Audnext.app
```

`--smoke` 检查 Swift 到 Rust 的分页和检索。`--ui-smoke` 在图形会话中打开窗口、读取第一页并验证中文检索。`--measure-startup` 在终端输出从 Swift 入口到显示窗口、到第一页载入的两个样本，不含动态加载和最终屏幕合成时间。

### 连接站点

```sh
cargo run --locked -p audnext-site -- https://books.example.org
```

默认只读公开站点规则。交互式登录、读取权限和退出的使用方法见[站点探测说明](crates/site/README.md)。工具不将账号或书目导入原型窗口。

## 实现与测量

| 位置 | 作用 |
| --- | --- |
| [crates/desktop](crates/desktop/src/lib.rs) | 用 SQLite FTS5 检索连续中文字符，书名和作者独立索引。演示数据 ID 连续，空查询直接按主键跳页 |
| [include/audnext.h](include/audnext.h) | 原生界面共享的 C 接口。每个书架由单一后台队列持有，界面在释放结果页前复制文字 |
| [playback.rs](crates/desktop/src/playback.rs) | 验证媒体版本、整书毫秒坐标、跳转和下一窗口预取条件。尚未连接解码器与输出设备 |
| [apps/windows](apps/windows) | C++/WinRT 与 WinUI 3。工作线程合并待处理请求，界面丢弃过期结果 |
| [apps/macos](apps/macos) | Swift 与 AppKit。独立 actor 访问书架，搜索变化取消旧任务 |

`shelf_bench` 分开记录生成数据并建索引的时间和各类查询延迟。每类预热 5 次，再取 100 次样本，按最近秩统计 P50、P95、P99 和最大值。查询包含最多 101 条记录的读取与字符串分配，额外一条用于判断能否翻页。数据在内存中，结果不包含窗口绘制、键盘输入等待、封面、网络或磁盘读取。跨机器比较应保留硬件和操作系统信息。

后续将分别测量带封面滚动的帧时间、真实站点直放和 HLS 的起播时间、倍速与跨轨切换、进度回执及长时间后台播放功耗。接口依据 [Audnext OpenAPI](https://github.com/hicocos/Audnext/blob/main/api/openapi.json) 和[播放与同步协议](https://github.com/hicocos/Audnext/blob/main/docs/develop/playback.md)。
