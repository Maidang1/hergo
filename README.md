# Hergo

<p align="center">
  <img src="assets/app/icon.png" alt="Hergo 应用图标" width="144" height="144">
</p>

<p align="center">
  Herdr 的原生桌面客户端，让工作区、Git 改动、AI 编程助手和多窗格终端集中在一个窗口里。
</p>

<p align="center">
  <a href="https://github.com/Maidang1/hergo/releases/latest">下载最新版本</a> ·
  <a href="CHANGELOG.md">更新记录</a> ·
  <a href="https://github.com/Maidang1/hergo/issues">反馈问题</a>
</p>

Hergo 使用 Rust（edition 2024）与 [GPUI](https://gpui.rs) 构建，界面与终端都在一个进程内原生渲染，不嵌入 WebView，也不依赖 Node.js 运行时。仓库、可执行文件与安装包沿用 `herdr-ui` 这个名字。Hergo 连接并驱动 `herdr-core`（可执行文件 `hc`）：状态与终端的唯一权威都在核心，客户端只负责展示与输入。

## 可以做什么

- **管理工作区**：浏览 herdr-core 的空间、标签与窗格，查看侧栏里的分支、领先/落后提交数和本地监听端口，在详情抽屉里看标题、地址、机器、PID、工作目录、命令与前后台进程。
- **使用多窗格终端**：新建与切换标签，水平或垂直分屏，移动焦点、交换窗格顺序、拖动分隔线调整比例、放大单个窗格，并重命名工作区、标签与窗格。
- **连接远端机器**：添加 SSH 或 `--via` 命令机器，把本机与远端工作区同时列在侧栏里，点开即可进入它的终端；在设置里管理 Iroh 网络状态与邀请。
- **查看代码改动**：浏览未提交改动和最近 100 条提交，使用单栏或左右对照 diff、语法高亮、搜索及手动刷新。
- **跟进 AI 编程助手**：按 herdr-core 报告的代理状态展示侧栏 Agent 列表，支持分组、按 All / Attention / Working / Here 过滤，跳到需要处理的窗格，并保留提醒抽屉。
- **整理布局**：保存当前布局为模板随时套用，也可以在设置里启动 `hc templates` 提供的模板。
- **调整终端外观**：字体、字号、字重、行高、最小对比度、光标样式与闪烁、Option 作 Alt、选中即复制；配色可选 Morandi Native、跟随 herdr-core 配置或 26 个内置调色板（含 Everforest、Flexoki、Ayu 与 Monokai Pro 的亮/暗配对）。
- **使用纯净终端**：以 `--plain` 打开只有一个本地 shell 的窗口，没有侧栏或标签栏，可随时切回完整窗口。
- **不收尾的服务**：关闭窗口或退出应用只断开客户端，不会停止 herdr-core 服务或其中的终端。

## 安装

安装包由 [Rust Package 工作流](.github/workflows/rust-package.yml) 生成，每个平台附带 `SHA256SUMS` 校验文件。当前只构建以下三种产物：

| 平台 | 产物 | 环境 |
| --- | --- | --- |
| macOS（Apple Silicon / arm64） | `Herdr-UI-<version>-macos-arm64.dmg`，另有 `.app.tar.gz` | macOS 13 及以上，包内已带 `hc` |
| Linux（x86_64） | `herdr-ui-<version>-linux-x86_64.tar.gz` | Ubuntu 24.04 为验证基线，归档内含 `herdr-ui` 与 `hc` |
| Windows（x64，实验性） | `herdr-ui-<version>-windows-x86_64.zip` | 归档内含 `herdr-ui.exe` 与 `hc.exe` |

### macOS

打开 DMG，将 **Herdr UI**（`herdr-ui.app`）拖入 Applications。`hc` 已经放进应用包的 `Contents/Helpers/hc`，无需另外安装。

应用使用 ad hoc 签名，未经 Apple 公证。首次启动被 Gatekeeper 阻止时，确认安装包来源后执行：

```sh
xattr -dr com.apple.quarantine "/Applications/herdr-ui.app"
```

### Linux

完整解压归档后运行其中的 `./herdr-ui`，同目录保留 `hc`。桌面环境需要 GTK 之外，GPUI 还依赖 Vulkan、Wayland 或 X11、fontconfig、freetype 与 xkbcommon；CI 在 Ubuntu 24.04 上验证，构建依赖列表见工作流。

### Windows

完整解压 ZIP 后运行 `herdr-ui.exe`，并让 `hc.exe` 留在同一目录。Windows 支持目前是实验性的，尚缺实机验收。

## 第一次启动

Hergo 不捆绑 `hc`，会按以下顺序查找 `herdr-core`：

1. `--hc-bin <path>` 指定的可执行文件；
2. 环境变量 `HC_BIN` 或 `HERDR_CORE_BIN`；
3. 应用可执行文件旁边的 sidecar（macOS 为 `../Helpers`，安装包已经放好 `hc`）；
4. `~/.local/bin` 下的 `hc` / `herdr-core`；
5. `PATH` 中的 `hc` / `herdr-core`。

连接目标这样确定：`--socket` 或 `HC_SOCKET` → herdr-core 的 `config.toml` 里可选的 `socket` 字段 → 运行目录下的 `herdr-core/<session>.sock`（Windows 为命名管道）。会话名取自 `--session` 或 `HC_SESSION`，默认 `default`。

| 本机状态 | 启动行为 |
| --- | --- |
| 核心已在监听 | 直接握手、订阅状态并显示工作区与终端 |
| 核心未运行，且未使用 `--connect` | 执行 `hc server start --json`，稍等 socket 就绪后连接 |
| 找不到 `hc` | 标题栏显示连接失败与原因；用 `--hc-bin` 或 `HC_BIN` 指定可执行文件后重试 |
| 连接中断 | 标题栏显示重连状态，以 250ms 起翻倍、上限 5s 退避重试，也可手动 Reconnect |

命令行参数（clap 长选项）：

```sh
herdr-ui --plain                  # 直接打开纯净终端窗口
herdr-ui --connect                # 只连接，不自动启动 hc server
herdr-ui --socket /path/to.sock   # 指定 socket 或命名管道
herdr-ui --session work           # 指定 herdr-core 会话
herdr-ui --hc-bin /path/to/hc     # 指定 hc 可执行文件
```

在 **Settings → Terminal → Startup** 里可以选择启动方式：Automatic 与 Full app 打开完整窗口，Plain terminal 打开纯净终端窗口。

偏好保存在系统配置目录下的 `hergo/prefs.json`；新路径不存在时会读取旧的 `herdr-ui/prefs.json`，之后的修改写到新路径。偏好读写失败时回退为内存中的默认值。关闭 Hergo 不会停止 herdr-core 服务或关闭已打开的会话。

## 日常使用

### 工作区与终端

选择侧栏里的工作区和标签即可进入它的终端。工具栏、右键菜单、原生菜单与命令面板（`Cmd+P` / `Ctrl+Shift+P`）使用同一套动作；侧栏宽度可拖动，范围 220–320px。标题栏右侧提供 Git 改动、详情与标签菜单入口。

常用 macOS 快捷键：

| 操作 | 快捷键 |
| --- | --- |
| 命令面板 | `Cmd+P` |
| 新建工作区 / 新建标签 | `Cmd+Shift+N` / `Cmd+T` |
| 垂直 / 水平分屏 | `Cmd+D` / `Cmd+Shift+D` |
| 关闭窗格 | `Cmd+W` |
| 上一个 / 下一个窗格 | `Cmd+[` / `Cmd+]` |
| 按方向聚焦窗格 | `Cmd+Option+方向键` |
| 上一个 / 下一个标签 | `Cmd+Shift+[` / `Cmd+Shift+]` |
| 显示 / 隐藏侧栏 | `Cmd+B` |
| 详情抽屉 | `Cmd+I` |
| 跳到需要处理的窗格 | `Cmd+J` |
| 终端内查找 / 下一个匹配 | `Cmd+F` / `Cmd+G` |
| 清空终端 | `Cmd+K` |
| 快捷键参考 | `Cmd+/` |
| Zen 模式 | `Ctrl+Cmd+Z` |
| 设置 | `Cmd+,` |
| 退出 | `Cmd+Q` |

其他平台使用 `Ctrl+Shift` 组合（如 `Ctrl+Shift+T`、`Ctrl+Shift+W`、`Ctrl+Shift+B`），Linux 用 `Ctrl+Alt+D` 水平分屏、`Ctrl+Shift+[ / ]` 切换窗格，Windows 用 `Ctrl+Shift+E` 水平分屏、`Ctrl+Shift+方向键` 聚焦；`Ctrl+PageUp / PageDown` 切换标签。完整的平台差异由快捷键抽屉实时读出。

终端内默认 prefix 为 `Ctrl+B`：`prefix ?` 打开快捷键参考，`prefix s` 打开设置，`prefix c` 新建标签，`prefix v` / `prefix -` 分屏，`prefix h j k l` 聚焦，`prefix Shift+h j k l` 交换窗格，`prefix z` 放大，`prefix x` 关闭窗格，`prefix r` 进入调整比例模式，`prefix [` 进入 copy mode，`prefix 空格` 循环窗格，`prefix 1…9` 切换标签，`prefix q` 关闭窗口（终端继续在核心运行）。

终端内查找是字面量智能大小写搜索，命中会高亮并可前后跳转，也支持重叠匹配与 Unicode 大小写折叠。

### 纯净终端

纯净终端窗口只有一个终端视口，顶部显示终端标题、工作目录与运行状态，并提供 Restart Shell 与 Open Full App。它同样通过 herdr-core 创建并 attach 一个本地 shell，所以关闭窗口不会终止那个 shell。

### 查看代码改动

点击工具栏的 Git 图标，或选择 **View → Toggle Changes & Git Diff**。左侧显示未提交改动、最近 100 条提交与文件列表，右侧连续展示文件 diff；**Unified / Split** 切换单栏与左右对照，**Refresh** 重新读取改动。视图只读，二进制、非 UTF-8 或超长内容会以提示代替正文（单文件上限 1 MiB、输出上限 4 MiB、diff 行数上限 100,000）。

### Agent 与提醒

herdr-core 通过程序自己输出的 OSC 7501 报告代理状态。Hergo 把这些状态显示为侧栏 Agent 列表：可切换分组、循环切换 All / Attention / Working / Here 过滤，未读窗格带标记，`Cmd+J` 直接跳到需要处理的窗格。

当某个窗格从工作转为等待或完成时，Hergo 会产生提醒：提醒抽屉（View → Toggle Reminders）保留最近的需要处理与已完成条目，可逐条跳转、忽略或全部忽略；提示卡片与系统通知由 **Settings → Notifications** 控制。忽略提醒不会关闭终端。

### 配色与通知

默认配色方案是 `herdr`：读取 herdr-core 的 `config.toml`（缺失时使用内置默认），支持 `auto_switch` 与亮暗中覆盖；解析失败时保留当前配色。也可以在 **Settings → Appearance** 直接选 Morandi Native、Herdr Config，或 26 个内置调色板中的任意一个（catppuccin、tokyo-night、dracula、nord、gruvbox、one-dark、solarized、kanagawa、rose-pine、vesper、everforest、flexoki、ayu、monokai-pro 等，均有亮/暗配对）。窗口外观可跟随系统，或强制 Light / Dark。

**Settings → Notifications** 控制提醒的投递方式（Off / In-app / System）、应用内卡片所在的四个角落、0–3600 秒的延迟，以及是否把提醒共享给终端客户端。系统通知在 macOS 走 `osascript`、Linux 走 `notify-send`，Windows 目前不发送，均为尽力而为。

### 其他设置

- **Terminal**：字体族、字号（8–48）、字重（100–900）、行高（1–2）、最小对比度（1–21）、光标样式（Block / Bar / Underline）与闪烁、Option 作 Alt/Meta、选中即复制、启动方式。
- **Core Runtime**：核心连接状态、版本、会话、socket 路径、`hc` 可执行文件、运行时间与资源，以及 Refresh / Reconnect / Restart core / Stop core。停止或重启核心会中断现有连接。
- **Templates**：刷新 `hc templates` 清单并在工作区或新工作区启动；也列出本应用保存的布局模板，可套用或删除。
- **Machines & Network**：添加 SSH 或 `--via` 机器（名称、连接目标、会话），查看状态并 Reconnect / Rename / Remove；Iroh 网络卡片显示 Network enabled、Node ID、Relay，可 Create invite、复制 Node ID、Leave network，并列出待处理邀请（临时或长期访问，可复制或取消）。
- **About & Shortcuts**：UI 与核心版本、只读快捷键清单。

## 从源码开发

需要 stable Rust 工具链（[rust-toolchain.toml](rust-toolchain.toml) 已声明 stable + rustfmt + clippy）以及当前平台的原生窗口依赖。Linux 上的构建依赖与 CI 相同：`pkg-config libssl-dev libasound2-dev libfontconfig1-dev libfreetype6-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libvulkan-dev libsqlite3-dev`。

```sh
git clone https://github.com/Maidang1/hergo.git
cd hergo
cargo run --bin herdr-ui            # 构建并打开 Hergo
cargo test --workspace              # 全部单元测试
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo build --release --bin herdr-ui
```

工作区包含 9 个 crate：`crates/design`（颜色、形状、嵌入图标与代理品牌图）、`crates/prefs`、`crates/core-client`（framed 协议与 `hc` 发现）、`crates/workspace`（布局树、快照、文档与合并、prefix）、`crates/sidebar-info`、`crates/git-diff`、`crates/terminal-view`（alacritty_terminal + GPUI 自绘元素）、`crates/ui`（窗口与全部视图）与 `crates/app`（二进制、菜单、通知、连接监督）。

macOS 打包：

```sh
./packaging/bundle-macos.sh            # 先 cargo build --release，再组装 herdr-ui.app
./packaging/bundle-macos.sh --skip-build --version 0.1.0 --dmg --out-dir dist
```

脚本把 `hc` 放进 `Contents/Helpers/hc`（与运行时的查找顺序一致），打包 id 为 `dev.hergo.ui`，可用 `--debug`、`--skip-build`、`--version`、`--hc-bin`、`--out-dir` 调整。归档名称形如 `Herdr-UI-<version>-macos-arm64.dmg`，同时生成 `.app.tar.gz` 与 `SHA256SUMS`。

### 资源与图标

应用图标把 Herdr 的公羊与终端提示符、以及 mygo 的五色感叹号组合成小羊造型，源文件为 [icon.svg](assets/app/icon.svg)，README 与安装包使用 [icon.png](assets/app/icon.png)，来源说明见 [ICON-NOTICE.md](assets/app/ICON-NOTICE.md)。界面使用的 59 个图标与 20 个代理品牌图（含亮暗两版共 40 个文件）编译期由 `rust-embed` 嵌入，运行时不读磁盘、不下载。

## 发布

1. 更新 [crates/app/Cargo.toml](crates/app/Cargo.toml) 的 `version`，并在 [CHANGELOG.md](CHANGELOG.md) 写明变更。
2. 运行 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings` 与 `cargo test --workspace`。
3. 推送 `rust-v<version>` 形状的标签，或手动触发 [Rust Package 工作流](.github/workflows/rust-package.yml)。

工作流在 macOS 上跑格式检查、clippy 与工作区测试，然后安装 `hc`、构建 release 二进制并打 DMG；Linux 与 Windows 各自跑测试、构建并打归档。三个平台分别上传 `herdr-ui-macos-arm64`、`herdr-ui-linux-x86_64`、`herdr-ui-windows-x86_64` artifact，每个都带 `SHA256SUMS`。工作流目前只上传构建产物，不创建 GitHub Release；应用内也没有自动更新器，升级方式是下载新版本包替换。

网站由 [Pages 工作流](.github/workflows/pages.yml) 部署 `website/`，推送涉及该目录时会先执行 `node --check website/app.js`。

## 文档与已知限制

- [架构与实现](docs/implementation.md)：模块划分、数据所有权、线协议与同步、终端视图、偏好与主题、打包方式。
- 协议参考：[hc 线协议摘要](reference/hc-wire-protocol.md)、[hc OpenRPC](reference/hc.openrpc.json)、[Herdr API schema](reference/herdr-api-schema.json)。这些是保存下来的机器可读参考，不保证等于本机 `hc` 版本。
- [Pencil 设计稿](docs.pen/new.pen)；`docs.pen/01.pen` 为历史素材。
- [网站源码](website/index.html) 与 [网站说明](website/README.md)。

已知限制：

- macOS 只构建 arm64（没有 Intel 或通用二进制）；Linux 只构建 x86_64；两个平台都不提供 `.deb` 之类的系统安装包。
- Windows 构建会产出便携归档，但缺少实机验收。
- 应用内更新器、插件管理与 Herdr 会话恢复配置写入都不在当前实现里；偏好文件只保存 Hergo 自身的窗口、终端、通知与模板设置。
- 远端机器的工作区可以打开终端，但远端文件浏览、Git diff 与端口采集尚未接入。
- 真实窗口材质、字体抗锯齿、GTK / Wayland / Windows 端点、IME 与组合输入等仍需实机验证；自动化测试只覆盖 crate 层面。

## 许可证与致谢

项目代码采用 [MIT License](LICENSE)。感谢 [Herdr](https://github.com/herdrdev/herdr) 与 [mygo](https://github.com/egoist/mygo)：前者提供了核心与配色基准，后者的名字与标识构成了 Hergo 的名字和图标灵感（仓库里已没有任何 Go 代码或 Go 构建依赖）。

第三方代码、图标和品牌标识保留各自的许可证与权利声明：

- [Herdr 配色与本地主题（Monokai Pro、Everforest、Flexoki、Ayu）来源](crates/design/herdr-ATTRIBUTION.md)
- [Herdr 主题许可证](crates/design/herdr-LICENSE)、[Monokai Pro MIT 许可证](crates/design/monokai-pro-LICENSE)，以及 [Everforest](crates/design/everforest-LICENSE)、[Flexoki](crates/design/flexoki-LICENSE)、[Ayu](crates/design/ayu-LICENSE) 的 MIT 许可证
- [应用图标说明](assets/app/ICON-NOTICE.md)与[界面图标授权](assets/icons/NOTICE.md)
- [Lobe 图标许可证](assets/licenses/lobe-icons-1.98.0.LICENSE)
