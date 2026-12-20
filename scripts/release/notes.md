<!-- 标签 v{{version}} · 标题 VRCue v{{version}} -->
<!-- 复制后编辑，删除空项。涉及不兼容变更时，将迁移步骤放在最前面。 -->

## 本次更新

- **新增** <!-- 用户现在能完成什么操作 -->
- **改进** <!-- 哪个场景有何变化 -->
- **修复** <!-- 触发条件和修复效果 -->

## 安装与升级

- 支持 Windows 10 / 11 x64，需要 WebView2。{{setupInstructions}}使用便携包时，完整解压 ZIP，保留 `Tools` 目录，运行 `VRCue.exe`。
- 退出 VRChat 并停止播放。在「设置 → 软件更新」检查更新，点击「更新并重启」。
- 手动升级时从托盘退出 VRCue，等待 `VRCueHost.exe` 结束。备份数据后在原目录覆盖程序文件，保留 `Data` 和 `Cache` 目录。移动或卸载前请先在设置中还原 VRChat 原版解析器。

## 已知问题

<!-- 写明受影响的用户和临时解决办法。没有已知问题时删除此节。 -->

## 下载与校验

{{setupChecksums}}- 便携包 `{{archive}}`
- 校验文件 `{{archive}}.sha256`
- SHA-256 `{{sha256}}`

在下载目录打开 PowerShell，执行以下命令，将结果与上面的 SHA-256 对照。

```powershell
Get-FileHash -Algorithm SHA256 -LiteralPath '.\{{archive}}'
```
