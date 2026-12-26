# 站点会话与命令行探测

Windows 和 macOS 通过 `audnext-desktop` 使用本库的 `Site::login`、`Session::books`、`Session::set_favorite` 和 `Session::logout`。界面中的首次登录可登记新设备，读写书架时按需轮换凭据，登录信息仅在内存中保留。以下独立诊断命令要求已有设备号，检查完成即退出。

## 命令行

在仓库根目录运行，将示例域名替换为要测试的 HTTPS 站点。地址只包含协议、主机和可选端口。工具使用系统信任的证书，不跟随重定向。

```sh
cargo run --locked -p audnext-site -- https://books.example.org
```

默认只读取 `GET /api/v1/site`，显示初始化、维护与网页媒体策略。可选的登录检查需要测试账号与该账号已登记的设备 UUID。

```sh
cargo run --locked -p audnext-site -- https://books.example.org --login
```

设备号、账号和密码均在终端隐藏输入。登录会创建一次真实的站点会话，复用已有测试设备。站点可能将旧版默认设备名“网页浏览器”更新为“Audnext Desktop”。要求极验或 Telegram 验证时，工具提示并停止。

工具沿用 Android 客户端的 HTTPS 同源 Web 会话，登录和退出携带精确的 `Origin`。访问凭据与续期凭据按路径分别校验。工具只发送访问 Cookie，读取含音频的首批 20 条书目和首项详情的 `permissions`，输出条数和授权标记。站点策略、媒体版本和可用状态仍会影响实际播放与下载。

拿到有效访问 Cookie 后，即使读取失败也会尝试退出，并检查 `204` 回应。若进程中断、响应丢失或站点未返回有效凭据，可能无法确认退出，可在站点查看测试设备会话。工具不落盘保存密码和 Cookie，不播放、不下载，也不提交收听进度。

`cargo test --locked -p audnext-site` 只使用本机临时服务和合成数据，不访问真实站点。
