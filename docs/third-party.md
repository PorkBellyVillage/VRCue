# VRCue · 随附组件

VRCue 在独立子进程中调用以下两个未经修改的 Windows x64 工具。它们只参与 YouTube 视频解析。直链下载、本机回传和来源管理均不需要启动它们。

| 程序 | 版本与上游二进制 | 对应源码 | 许可 |
| --- | --- | --- | --- |
| yt-dlp.exe | [2026.12.12](https://github.com/yt-dlp/yt-dlp/releases/tag/2026.12.12) | [源码与打包脚本](https://github.com/yt-dlp/yt-dlp/tree/2026.12.12) | [上游许可说明](https://github.com/yt-dlp/yt-dlp#license) 及随包的 `Licenses/GPL-3.0.txt` |
| deno.exe | [v2.9.9](https://github.com/denoland/deno/releases/tag/v2.9.9) | [源码](https://github.com/denoland/deno/tree/v2.9.9) | MIT，随包的 `Licenses/deno-LICENSE.md` |

播放未加密 HLS 和 DASH 点播或提取其封面时，管理窗口按需加载 [Shaka Player 5.3.9](https://github.com/shaka-project/shaka-player/tree/v5.3.9)，适用 Apache-2.0 许可。完整许可随包提供。游戏端回退使用本机已验证的 VRChat 原版，发行包不携带游戏文件。

独立版 yt-dlp 包含 Python 及其他依赖，请留意上游独立发行版的许可条件。VRCue 没有打包 VRChat 安装目录内的文件。WebView2 使用 Windows 已安装的运行时。

应用与构建依赖的包名、版本、上游地址和随附许可原文见便携包内的 `Licenses/dependencies.txt`。独立工具的版本、下载地址与 SHA-256 由源码仓库的 `scripts/release/tools.lock.json` 固定。
