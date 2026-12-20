# VRCue 提交与发布规范

[开发指南](docs/development.md) 说明了 Windows 构建环境、各模块入口和测试命令。

## 什么可以提交

| 提交到 Git | 留在本地 |
| --- | --- |
| 源码、测试、迁移、语言包、构建脚本和正式图标 | 设计原型、评审笔记、调试截图和个人编辑器配置 |
| `Cargo.lock`、`package-lock.json`、`scripts/release/tools.lock.json` | `node_modules/`、`target/`、`dist/`、Tauri 生成文件和 `out/` |
| 使用与开发文档、README 引用的预览图 | 缓存、数据库、日志、Cookie、登录资料、签名私钥和测试用的游戏文件 |

设计稿放在 `design/`，本地测试记录放在 `.local/`。用 `npm.cmd run screenshots` 从模拟数据生成中英文截图。提交前检查账户、地址、日志和本机路径。`docs/screenshots/` 只收录两份 README 引用的图片。新增公开截图时，同步更新 README 和 [.gitignore](.gitignore)。

提交前用 `git status --short` 和 `git diff --cached` 核对范围。一次提交只处理一个目的。改动代码后运行相关测试，修改文档时检查相对链接。

## Commit

采用 Conventional Commits，标题写成 `type(scope): 摘要`。类型和模块用小写英文，摘要用动词开头，说明具体行为。跨模块时可省略 `(scope)`。

```text
feat(desktop): 支持按来源批量调整缓存期限
fix(core): 避免重播时重复下载同一分片
test(bridge): 覆盖原版解析器还原失败的场景
docs: 补充便携版升级步骤
chore(release): v0.3.13
```

- 功能、修复和性能优化分别用 `feat`、`fix`、`perf`。其他常用类型有 `refactor`、`docs`、`test`、`build`、`ci`、`chore`、`revert`。
- 模块按改动位置选择 `desktop`、`core`、`bridge`、`runtime`、`extension`、`i18n` 或 `release`。
- 需要说明原因、影响或验证方法时，空一行写正文。不兼容变更在冒号前加 `!`，并在页脚用 `BREAKING CHANGE: ...` 写明升级或迁移步骤。

在仓库根目录执行 `git config --local commit.template .gitmessage` 可启用[提交模板](.gitmessage)。使用 `git commit` 打开编辑器时会显示提示。模板不会拦截提交。

## Release

版本采用 `X.Y.Z`。不兼容变更升主版本，兼容的新功能升次版本，兼容的修复升补丁版本。以下用 `0.3.13` 示范命名。

| 项目 | 格式示例 |
| --- | --- |
| Git 标签 | `v0.3.13` |
| Release 标题 | `VRCue v0.3.13` |
| Windows x64 安装程序 | `VRCue-0.3.13-windows-x64-setup.exe` |
| Windows x64 便携包 | `VRCue-0.3.13-windows-x64.zip` |
| 校验文件 | 在两个附件名后分别加上 `.sha256` |

1. 同步 [Cargo.toml](Cargo.toml)、[桌面 package.json](apps/desktop/package.json) 和 [tauri.conf.json](apps/desktop/src-tauri/tauri.conf.json) 的版本号，更新[中文说明](docs/portable.txt)和[英文说明](docs/portable.en.txt)的首行。检查并更新 Cargo 和 npm 锁文件。工具版本有变化时核对[随附组件说明](docs/third-party.md)。
2. 用 `chore(release): vX.Y.Z` 提交版本变更。在 Windows x64 上从干净的工作区依次运行以下命令。

   ```powershell
   npm.cmd ci
   npm.cmd run build
   npm.cmd run format:check
   npm.cmd test
   npm.cmd run lint
   npm.cmd run release
   ```

3. 退出本机 VRCue 后运行 `npm.cmd run check:desktop` 检查新 ZIP。在独立环境验证安装程序的目录选择、覆盖升级、卸载保留数据及删除数据。改动游戏接入时按[开发指南](docs/development.md)补测接入与还原。记录实际验证范围和已知限制。
4. 确认构建未留下意外源码改动，在通过验证的提交上创建带注释的版本标签，例如 `git tag -a v0.3.13 -m "VRCue v0.3.13"`。已发布的标签保持不变。
5. 复制 `out/VRCue-X.Y.Z-release.template.md` 作为发布正文。打包会根据[模板](scripts/release/notes.md)填入版本号、文件名和 SHA-256。写明用户可见的变化、升级事项和已知问题，删除空项。重新打包后使用新生成的校验值。
6. 将安装程序、便携 ZIP 和各自的 `.sha256` 文件上传到草稿，核对标签、正文和附件版本。不要上传解压后运行过的目录。

桌面端匿名读取 `PorkBellyVillage/VRCue` 的 [最新正式版](https://github.com/PorkBellyVillage/VRCue/releases/latest)。安装版和便携版的应用内更新都依赖 ZIP 和 `.zip.sha256`。确认标签为 `vX.Y.Z` 且高于已发布版本，再发布为 Latest。预发布版不参与更新。旧版未带更新功能的用户需要先手动升级一次。

打包和更新共用[便携文件清单](scripts/release/portable-files.txt)。变更文件名或目录布局时，先验证旧更新程序的兼容性。旧客户端会拒绝清单不一致的包，这类发布须在说明中提示手动升级。
