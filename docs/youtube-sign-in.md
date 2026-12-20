# YouTube 登录与手动导入

## 浏览器插件

扩展随便携包提供，未上架商店。在「选择登录方式 → 浏览器插件」点击「启用连接并打开扩展目录」。程序为当前 Windows 用户注册本目录的原生通信程序。在 Edge 的 `edge://extensions` 或 Chrome 的 `chrome://extensions` 中开启开发人员模式，选择「加载解压缩的扩展」，选中 `Extensions/YouTube`。

在浏览器中登录 YouTube，点击 VRCue 扩展里的「连接 VRCue」。扩展通过浏览器 Cookie API 读取授权的 YouTube 站点，会话变化后自动更新，另有一分钟一次的状态重试。原生通信走浏览器标准输入输出与本机管道。扩展只保存连接状态和时间，不在扩展存储中保存 Cookie。

首次连接成功时，VRCue 会同时为下载器和本机 VRChat 启用登录授权。关闭浏览器会暂停同步。VRCue 中移除下载授权后，旧连接无法重新导入，必须再次启用并主动连接。若移动便携目录，需要重新点击启用连接。

## 内置登录

在「设置 → YouTube 登录」点击「打开登录窗口」。完成自己的账号登录后，VRCue 通过 WebView2 官方 CookieManager 接口同步此应用资料目录中的 YouTube 会话。同步成功后自动关窗，并连接下载器及本机 VRChat 播放。设置显示「已连接网页登录，解析前自动同步」。资料保存在 EXE 同级的 `Data/YouTubeWebView`。

窗口关闭后，解析前按需打开隐藏控件读取同一份资料，读取完立即释放。检测到明确的会话失效时，会尝试加载首页更新一次，再重试解析。需要密码或二次验证时，设置和提醒会要求重新登录。站点决定会话有效期，应用无法无限续期。

「移除下载授权」停止同步，重启也不会再次自动导入。重新点击登录窗口可以连接。手动导入会改用所提供的会话，关闭自动网页同步。`Test-YouTube.cmd` 会通过同一应用实例打开集成登录窗口。

## 手动导入

支持完整 Netscape 文件和浏览器 Cookie 请求头的值。Windows Edge、Chrome 中可按以下步骤取得自己的 YouTube 会话。

1. 打开 [YouTube](https://www.youtube.com/)，登录自己的账号。
2. 按 F12，进入「网络 / Network」，刷新页面。
3. 选择请求地址为 `https://www.youtube.com/` 的文档请求。进入「标头 / Headers」，找到「请求标头 / Request Headers」。
4. 复制 `cookie` 字段的完整值，形如 `name=value; name2=value2`。只复制该字段，不需要复制全部请求或在控制台运行代码。若没有 Cookie，请确认已登录并重新刷新页面。
5. 回到 VRCue 的「导入 Cookie」，粘贴后点击「确认导入」。也可以选择已有的 Netscape 格式 `.txt` 文件。
6. 要在本机 VRChat 使用手动导入的会话，在设置中开启对应选项并保存。

请求头缺少原始 Cookie 的域名和过期信息，应用将这类输入限定为 YouTube 会话 Cookie。网站撤销会话后需重新导入。输入框默认隐藏内容，关闭弹窗会清空。Cookie 可以代表登录身份，请只在自己的 VRCue 中使用，避免进入消息、截图和共享文件。

## 工程实现

浏览器会话通过现有的已验证桌面管理管道交给下载服务，前端只接收状态。网页登录页面无 Tauri IPC 接口。仅同步 YouTube 域名的 Cookie，保留 HttpOnly、路径、Secure 和有效期。Windows 当前用户加密存储，解析进程使用短期 Netscape 文件，结束后清理。

每次授权解析先请求浏览器同步。同步回复绑定到发起时的登录版本，迟到回复无法覆盖手动替换或恢复已经移除的会话。浏览器未变化时保留下载器最新的 Set-Cookie 更新。登录窗口识别与同步失败有独立状态，不会把未同步的网页显示为下载器已连接。

参考 [WebView2 CookieManager](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2cookiemanager)、[Chrome 网络面板](https://developer.chrome.com/docs/devtools/network/reference#cookies)和 [yt-dlp YouTube 说明](https://github.com/yt-dlp/yt-dlp/wiki/Extractors#exporting-youtube-cookies)。
