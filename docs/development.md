# 工程目录与开发指南

VRCue 的源码、运行数据和发布产物分别管理。界面按用户正在做的事组织，Rust 核心按输入、策略、调度、网络与存储组织。

## 目录速查

```text
.
├─ apps/desktop/                        Svelte + Tauri 桌面产品
│  ├─ src/
│  │  ├─ App.svelte                    导航、外观、全局弹窗和通知
│  │  ├─ features/
│  │  │  ├─ overview/                  概览、速率图
│  │  │  ├─ library/                   文件表、添加、封面、预览
│  │  │  ├─ sources/                   分组、文件夹摘要、域名列表
│  │  │  ├─ logs/                      日志筛选操作、日志表格
│  │  │  └─ settings/                  设置草稿、常规和连接选项
│  │  ├─ components/                   Modal、Select、Pager、Stepper、Toggle
│  │  ├─ i18n/                         类型化翻译入口、语言预览与复数规则
│  │  ├─ lib/                          前端接口、类型、状态、交互动效和显示格式
│  │  ├─ styles/                       基础样式、主题变量、微交互与减弱动效
│  │  └─ assets/                       明暗字标
│  └─ src-tauri/
│     ├─ src/main.rs                   依赖装配、单实例、启动和退出
│     ├─ src/maintenance.rs            托盘接入维护、文件稳定检查和退避
│     ├─ src/update.rs + update/       GitHub 正式版检查、下载校验、便携文件替换与回滚
│     ├─ src/codecs.rs + codecs/       Windows 解码器检测、可取消的商店补装队列
│     ├─ src/youtube_window/           应用自有网页登录、状态识别与会话同步
│     ├─ src/extension.rs              当前用户的浏览器原生通信注册
│     ├─ src/commands.rs               桌面命令、剪贴板和对话框
│     ├─ src/shell.rs                  管理窗口、托盘、WebView2 数据位置
│     ├─ src/icons.rs                  Windows 任务栏、标题栏和托盘图标的 DPI 适配
│     ├─ src/system.rs                 Windows 显示语言、强调色、开机启动、打开目录
│     ├─ icons/                        应用图标的 SVG 源文件、ICO 和 PNG
│     └─ tauri.conf.json               桌面元数据和内容安全策略
├─ crates/vrcue-bridge/                 解析程序、安装与还原，独立于下载核心
│  ├─ src/install.rs + install/         Windows 验签、旧文件识别和原子替换
│  ├─ src/integration.rs + integration/ 接入授权、诊断、代理例外与固定范围的 hosts 操作
│  ├─ src/protocol.rs + pipe.rs         播放请求、进程身份和本机命名管道
│  ├─ src/pipe/player.rs               当前 Windows 登录会话的播放管道权限
│  ├─ src/resolver.rs                   游戏命令行兼容与原版回退
│  └─ src/resolver/extraction.rs        跨进程合并网页解析、子进程代理
├─ extensions/youtube/                Edge、Chrome MV3 插件与本机同步界面
├─ crates/vrcue-runtime/                桌面与独立服务
│  ├─ src/lib.rs + client.rs            管理命令、连接、重连和进程监护
│  └─ src/main.rs + dispatch.rs         独立服务生命周期和命令分发
├─ crates/vrcue-core/                   无 UI 依赖的 Rust 库
│  ├─ src/
│  │  ├─ lib.rs                        公开 API
│  │  ├─ i18n.rs                       语言匹配、原生命令消息和结构化日志事件
│  │  ├─ engine/                       核心运行时与用例
│  │  │  ├─ mod.rs                     生命周期、采样、定期清理
│  │  │  ├─ control.rs                 设置、分组、登录、封面和目录命令
│  │  │  ├─ views.rs                   对外只读类型和查询
│  │  │  ├─ library.rs                 入队、暂停、保留、删除
│  │  │  ├─ scheduler.rs               调度、抢占、并发上限
│  │  │  ├─ transfer.rs                下载流程、顺序写入、限速
│  │  │  ├─ transfer/ranged.rs         分段校验、下载与检查点
│  │  │  ├─ transfer/segmented.rs      HLS 和 DASH 分片写入及播放优先级
│  │  │  ├─ vrchat.rs                  接入、探测、合并和领取任务
│  │  │  ├─ recovery.rs                普通游戏播放地址的短期恢复
│  │  │  ├─ playback.rs                回环 HTTP、会话和范围请求
│  │  │  └─ playback/reader.rs         播放租约、等待区段和流式读盘
│  │  ├─ model.rs + model/             设置、来源目录、媒体及保留策略
│  │  ├─ sources.rs + sources/         入口识别、舞蹈房规则、YouTube
│  │  ├─ playlist.rs + playlist/      清单解析、资源去重和本机索引
│  │  ├─ network.rs + network/         HTTP 探测、重定向和代理选择
│  │  ├─ store.rs + store/             SQLite 仓储、文件归类与恢复
│  │  ├─ paths.rs + schema.rs          文件边界与数据迁移
│  │  ├─ observer.rs + logs.rs         只读 VRChat 输入与应用日志
│  │  └─ secrets.rs + probes.rs        Windows DPAPI、显式联网检查
│  ├─ build.rs                         校验语言包并编译 Rust 消息函数
│  ├─ migrations/                      顺序编号的数据库变更
│  ├─ resources/retention.json         编译进程序的初始分组
│  └─ tests/                            仅通过核心公开接口进行的集成测试
├─ locales/
│  ├─ registry.json                    语言清单、系统语言匹配与默认回退
│  ├─ native-args.json                 Rust 动态消息的参数顺序
│  └─ en/、zh-CN/                      ui.json 与 native.json
├─ scripts/
│  ├─ check-locales.mjs                语言键、插值、复数和硬编码检查
│  ├─ qa/                              界面断言、接入迁移、故障注入和清单生成
│  ├─ check-desktop.mjs                解压发行 ZIP 后的原生界面检查
│  └─ release/                         图标编译、工具清单、依赖声明、打包和回读校验
├─ docs/                                使用指南、架构、开发与第三方组件说明
├─ CONTRIBUTING.md                      提交与发布规范
├─ Cargo.toml + Cargo.lock              Rust 工作区与依赖锁定
└─ package.json + package-lock.json     npm 工作区与依赖锁定
```

`target/`、`node_modules/`、`apps/desktop/dist/`、`apps/desktop/src-tauri/gen/` 和 `out/` 是生成目录。调试时数据在调试 EXE 旁，发布目录中只有清单指定的文件。勿把实际缓存或登录材料移入源码目录。

## 本地构建

Windows x64 使用 Rust MSVC 工具链、Visual Studio 的 C++ 桌面开发组件和 Windows SDK、WebView2、Node.js 22.13 以上或 24、npm。Rust 代码使用 2024 edition。建议使用当前稳定版 Rust。原生界面检查还需要 PATH 中的 FFmpeg 来生成本机测试片段，桌面程序运行时不需要 FFmpeg。

```powershell
npm.cmd ci
npm.cmd run desktop
```

此命令先构建前端，再运行 Rust 调试宿主。`npm.cmd run dev` 只启动 Vite，普通浏览器里没有桌面 IPC。源码开发时若要调试 YouTube，将 `npm.cmd run tools` 校验过的两个 EXE 放到 `target/debug/Tools/`。成品包自动携带这两个文件。

| 命令 | 作用 |
| --- | --- |
| `npm.cmd run icons` | 从 [icons/](../apps/desktop/src-tauri/icons/) 下的 `app.svg` 和 `app-small.svg` 生成多分辨率 ICO。发布时自动执行，可用 `node scripts/release/icons.mjs --check` 仅检查 |
| `npm.cmd run check:locales` | 校验已注册语言及变量、复数形式和界面文字引用 |
| `npm.cmd run build` | 检查 Svelte/TypeScript 并生成嵌入资源，首次 Rust 宿主检查前先执行 |
| `npm.cmd run screenshots` | 构建前端，用无头 Edge 和模拟数据生成中英文 README 截图，覆盖 `docs/screenshots/{zh-CN,en}/` 下的五张展示图。无需启动桌面应用或连接真实缓存 |
| `npm.cmd test` | 本机回环源、核心策略和前端类型检查，不请求公开站点 |
| `node scripts/qa/cache-ui.mjs` | 构建前端后，在无头 Edge 中用模拟数据验证引导、缓存和更新弹窗 |
| `cargo test --locked -p vrcue-desktop update::portable -- --include-ignored` | 加测 `out/` 中当前版本 ZIP 的解压、同目录升级及文件摘要。使用临时目录，不运行包内程序 |
| `cargo test --locked -p vrcue-desktop public_metadata -- --ignored --nocapture` | 通过系统代理匿名检查 GitHub 正式版。仅请求发布信息，不下载更新包 |
| `npm.cmd run lint` | 全工作区 Clippy，警告视为错误，然后检查前端 |
| `npm.cmd run format` / `npm.cmd run format:check` | Rustfmt 和 Prettier 格式化或只检验 |
| `npm.cmd run release` | 根据固定哈希下载或复用工具，构建便携 ZIP 和 Windows 安装程序，生成各自的 SHA-256 文件与发布说明模板 |
| `npm.cmd run installer` | 从已校验的当前版本 ZIP 单独生成安装程序。工具已缓存时可加 `-- --offline` |
| `.\scripts\qa\installer.ps1` | 在没有 VRCue 安装记录或快捷方式的 Windows 测试账户下运行。检查目录保护、安装、文件占用、覆盖升级、静默卸载保留数据和重装，会临时注册卸载项和快捷方式，不启动 VRCue |
| `npm.cmd run check:desktop` | 校验 ZIP 摘要，在 `target/qa/` 下解包、启动并操作独立测试实例。用户实例运行中会拒绝启动 |
| `npm.cmd run check:bridge` | 启动临时配置与模拟源，核对验签、迁移、并发、界面和服务崩溃、接续与还原。先构建 release，退出用户实例、VRChat 和旧工具。需要本机官方原版 .bkp 或指定 VRCUE_SIGNED_FIXTURE，所有写入限定在测试配置内 |
| `node scripts/qa/bridge.mjs --low-integrity` | 在当前用户的 LocalLow 下创建一个独立临时配置，验证并发点播、托盘图标注册、按需创建管理窗口、实际取流、服务文件变更时回退、崩溃恢复及还原。测试完成后清理该临时配置。游戏目录和现有文件的访问权限保持原样 |
| `npm.cmd run check:resolver-ui` | 在临时 Windows 配置中使用无障碍接口操作测试实例的接入与还原按钮。模拟已验签更新，确认自动接入并验证手动还原后保持原版。原版来源同 check:bridge |
| `npm.cmd run check:desktop -- --tray --manifests` | 加测托盘冷启动、关窗后单击或连点托盘重开、页面切换，以及 FFmpeg 生成的 HLS、DASH 预览、跳转、音画和封面 |
| `node scripts/qa/bridge.mjs --public-playback` | 可选的联网播放检查，最多读取 48 MiB 的公开 Blender 样片，用 FFmpeg 解码并经短链接重播，核对源任务数量 |
| `node scripts/qa/bridge.mjs --public` | 可选的联网检查，使用本机签名原版和 Windows 代理探测公开样片，仅输出来源、状态和媒体元数据 |
| `cargo test --locked -p vrcue-core --lib probes:: -- --ignored --nocapture` | 可选的联网检查，使用系统代理和匿名解析器。外部播放权限会影响结果 |

开发和测试构建默认关闭 Rust 增量编译，以减少磁盘占用。需要加快反复编译时，可在当前终端设置 `CARGO_INCREMENTAL=1`。常规依赖和发行构建产物仍会保留。

`check-desktop.mjs`、`bridge.mjs`、`resolver.mjs` 和 `auto-connect.mjs` 在进程退出时清理本次创建的 `target/qa/` 临时目录，包括其中的截图和日志。调试时可在运行前设置 `VRCUE_KEEP_QA=1` 保留现场。强制终止进程或文件被占用时可能留下副本。

发行构建先构建接入程序和缓存服务，再把两者的 SHA-256 编入桌面程序。默认的开发构建不包含这些发行指纹，使用手动接入。已有依赖和前端资源时，可以用 `node scripts/release/build.mjs --offline` 离线构建。打包时会校验三个组件是否匹配。`node scripts/release/package.mjs --archive-only` 只生成归档、校验文件和发布说明模板，保留正在使用的 `out/VRCue/`。`--versioned` 会生成单独的便携目录，用于隔离测试。

[安装程序](../scripts/release/VRCue.iss)使用 Inno Setup。构建脚本将编译器和中文翻译缓存到 `target/installer-tools/`，校验哈希后在临时目录中编译。默认安装在当前用户的 `%LOCALAPPDATA%\Programs\VRCue`，首次安装可选择其他可写目录。升级沿用原目录并保留数据。卸载前请先在应用中还原 VRChat 接入。交互卸载可选择保留数据或确认删除安装目录下的 `Data`、`Cache`、`Logs`、`Runtime`。静默卸载保留数据。两种方式都保留导出文件和目录外的缓存。

验证跨版本自动接入时，用 `VRCUE_SIGNED_FIXTURE` 指定原版签名文件，在 `out/` 放入原始的 `VRCue-0.3.15-windows-x64.zip`，运行 `node scripts/qa/auto-connect.mjs`。脚本会核对旧包摘要，在一次性配置中检查升级、还原、拒绝错误版本和首次接入。用临时的同名进程模拟游戏运行及退出，检查文件未发生变化时的自动接入。

若日常使用的 VRCue 正在运行，可在独立终端设置 `TAURI_CONFIG={"identifier":"app.vrcue.qa.playback"}`，将 `VRCUE_BRIDGE_PIN` 和 `VRCUE_HOST_PIN` 分别设为 release 接入程序和缓存服务的 SHA-256 小写值，构建测试桌面。将测试用的 `VRCue.exe` 放在 `target/qa-build/`，给 `bridge.mjs` 或 `auto-connect.mjs` 追加 `--isolated`。脚本会检查独立应用标识，接入程序和服务仍取自 `target/release/`。

工作区有两套锁文件。首次构建需要访问依赖仓库和上游工具发行页。已有缓存时，`node scripts/release/prepare-tools.mjs --offline` 验证工具且不发起下载。生成的 `out/VRCue/` 可以直接运行。`scripts/release/package.mjs` 只接收明确列出的程序文件，安装过的目录不会被整目录打包。

## 修改入口

### 新增界面语言

1. 复制 [locales/en](../locales/en/) 到新的 BCP 47 语言目录。翻译 `ui.json` 和 `native.json`，保留键名及花括号内的参数名。复数内容由 `Intl.PluralRules` 选择，始终提供 `other`。只有一种形式可以直接用字符串。
2. 在 [registry.json](../locales/registry.json) 注册目录名、语言自称与基础语言别名。完整标签优先，然后匹配基础语言，最后回退到英文。保存的 `auto` 会在启动时重新读取 Windows 的显示语言。
3. 执行 `npm.cmd run check:locales`、`npm.cmd run build` 和 `cargo check --locked --workspace`。在设置中验证切换、撤销、保存、最小窗口、标题与托盘。现有语言包都编译进 EXE，用户升级只需使用新发行包。

页面通过 [i18n/index.svelte.ts](../apps/desktop/src/i18n/index.svelte.ts) 的 `t(key, params)` 引用文案。把运行时的选项列表放在 `$derived` 或模板中。日期、数字、容量和保留期限统一使用 [format.ts](../apps/desktop/src/lib/format.ts)。账户名、文件路径、用户输入和分组 ID 保持原值。

Rust 的 `text` 函数用于原生菜单与错误，`event` 函数用于日志。新增带参数的原生文案时，在 [native-args.json](../locales/native-args.json) 声明参数顺序。译文可以调整语序。已经写入日志的事件键和参数顺序要保持兼容。日志按当前语言渲染、检索与导出，旧版纯文本事件保留原始内容。

### 新增视频源

1. 如果是通用媒体直链，先在「视频源」里将域名移入分组。需要随程序预置时更新 [retention.json](../crates/vrcue-core/resources/retention.json)。已有用户的来源规则以 SQLite 为准，版本升级不重置个性化设置。
2. 有独立入口格式或解析要求时，在 [sources](../crates/vrcue-core/src/sources/) 下增加模块，通过 [sources.rs](../crates/vrcue-core/src/sources.rs) 负责稳定标识和解析结果。保留原始域名作为规则依据。新域名沿用同一接入和缓存路径，继续遵守游戏传来的域名限制。
3. 补充无网的正反样例，验证同一资源会合并、不同查询不会串片、普通播放标记只更新来源、重复队列与播放请求共用一个下载任务、敏感请求不出现在界面和日志。队列格式放在 crates/vrcue-core/src/sources/queue.rs。通用解析在 `sources/queue/public.rs`，只接受明确的队列操作和列表字段。数字编号仍需来源提供编号含义。保留单行字节和每轮读取预算，按批提交整条队列，避免设置曲目上限。

### 新增设置或页面

- 设置默认值、合法范围和旧数据兼容写在 [preferences.rs](../crates/vrcue-core/src/model/preferences.rs)。添加字段时同步 [types.ts](../apps/desktop/src/lib/types.ts) 和对应功能目录。
- 新命令优先在核心中实现可测试的用例。宿主仅负责系统交互和 IPC 映射。涉及独立服务的操作先更新 `vrcue-runtime` 中的 `Op` 和 `dispatch.rs`，再更新 `commands.rs`、`main.rs` 和 [api.ts](../apps/desktop/src/lib/api.ts)，保持会话凭据和持久化记录在核心内。
- 新页面放在 `features/` 并接入 `App.svelte`。导航顺序和切换动效方向共用 `lib/types.ts` 的 `pages`，翻译键统一使用 `nav.<页面 ID>`。跨功能的通用控件才放入 `components/`。颜色从 [theme.css](../apps/desktop/src/styles/theme.css) 选用，验证深浅主题、系统色、减少动画和最小窗口。

### 变更数据与发布版本

在 `migrations/` 增加顺序编号的 SQL 文件并追加到 `schema.rs` 的迁移表，保留已经发布的脚本。升级前备份整个数据目录。新增默认项应能读取旧版本的 JSON 记录。涉及清理、文件名或目录移动时，覆盖重复文件、活动租约和换目录恢复。

版本号、标签、附件和发布前检查见[提交与发布规范](../CONTRIBUTING.md)。独立工具的下载地址和校验值在 [tools.lock.json](../scripts/release/tools.lock.json) 维护。随包许可证和上游源码入口在 [third-party.md](third-party.md)。
