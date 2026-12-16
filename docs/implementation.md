# Hergo（herdr-ui）· 架构与实现

> 本文描述当前仓库的 Rust 实现。设计稿见 [docs.pen/new.pen](../docs.pen/new.pen)，协议参考见 [reference/hc-wire-protocol.md](../reference/hc-wire-protocol.md) 与 [reference/hc.openrpc.json](../reference/hc.openrpc.json)。

[范围](#scope) · [界面](#ui) · [架构](#architecture) · [协议与同步](#sync) · [动作与布局](#actions) · [终端](#terminal) · [辅助信息](#collectors) · [输入与菜单](#input) · [偏好与主题](#prefs) · [生命周期与打包](#lifecycle) · [测试与验收](#acceptance)

<a id="scope"></a>

## 1. 产品范围与技术决策

Hergo 是本机（或远端）`herdr-core` 守护进程的原生桌面客户端：展示空间、标签、多窗格终端、编程代理状态、Git 改动与提醒。

技术栈：

- **Rust（edition 2024）+ GPUI / gpui-component**：窗口、布局、输入、原生菜单与自绘终端元素全部由一个进程内的 GPUI 应用完成，不嵌入 WebView，不依赖 Node.js 运行时。
- **`herdr-core`（`hc`）**：状态与终端的唯一权威。客户端通过 Unix socket / Windows 命名管道的 **framed 协议**（9 字节帧头 + JSON-RPC 2.0 消息 + 二进制终端流）连接；核心可随应用以 sidecar 方式安装与启动。
- **`alacritty_terminal`**：终端解析与网格状态。视图层（`crates/terminal-view`）自己实现 GPUI 元素、字形排版、颜色表、选区、查找与 copy mode，不再依赖外部终端插件或 C ABI。
- **`rust-embed`**：界面图标与代理品牌图标编译期嵌入，运行时不读磁盘、不下载。
- 工作区布局由客户端拥有：`herdr-core` 只保存一份不透明 JSON 文档，本应用读写名为 `herdr-ui.state` 的那一份。

状态链路从第一版起就是事件驱动：`events.subscribe` 返回快照与后续事件，事件只标记需要重新同步，由权威快照整体替换；没有定时全量状态轮询。终端 attach 流与状态连接互不牵连。

<a id="ui"></a>

## 2. 界面与交互

### 2.1 窗口

主窗口默认 1200 × 800 逻辑像素，最小 820 × 560；纯净终端窗口为 900 × 620。透明标题栏、系统交通灯（偏移 14, 13），系统全屏与窗口圆角由平台决定。侧栏默认 248px，可拖到 220–320px（`crates/ui/src/sidebar.rs` 的 `clamp_width`）。

### 2.2 外壳与内容区

- 左侧栏直接坐在窗口背景材质上，不画自己的圆角底板；右侧主面板按同心圆角留白（`crates/design/src/shape.rs` 的 `Shape`）。
- 主面板顶部是一条 36px 工具栏（`crates/ui/src/tabbar.rs`）：左为标签胶囊，右为 Git diff、单窗格控制与标签动作菜单。
- 终端内容区（`crates/ui/src/panes.rs`）：单窗格无卡片边框与标题栏；多窗格之间是无缝 1px 发丝线，每个窗格顶部 32px 轻量标识栏。
- 右侧参考抽屉 344px（`crates/ui/src/reminders.rs`、`shortcut_panel.rs`），非模态；修改类弹窗、命令面板（`palette.rs`，560px 宽、最多 360px 高）与设置面板（`settings/`）都是 GPUI 内部渲染的浮层。
- 标题栏与连接反馈在 `crates/ui/src/chrome.rs`；只有连接异常时才显示说明与 “Reconnect to core” 按钮。

### 2.3 纯净终端窗口

`crates/ui/src/plain.rs` 渲染单个本地终端，没有侧栏、标签或内边距；`--plain` 或首选项 `startup_mode = "plain"` 启动。窗口注册表（`crates/app/src/main.rs` 的 `WindowRegistry`）同时管理 `Main` 与 `Plain` 窗口的生命周期事件重放。

<a id="architecture"></a>

## 3. 架构与数据所有权

### 3.1 工作区成员

```mermaid
flowchart TD
    App[herdr-ui 装配: main/menus/supervisor] --> Ui[herdr-ui-views 窗口与视图]
    App --> Core[herdr-core-client]
    Ui --> Core
    Ui --> Term[herdr-terminal-view]
    Ui --> Work[herdr-workspace]
    Ui --> Side[herdr-sidebar-info]
    Ui --> Diff[herdr-git-diff]
    Ui --> Design[herdr-design]
    Ui --> Prefs[herdr-prefs]
    Term --> Core
    Term --> Design
    Core --> Tokio[(tokio runtime)]
```

| crate | 职责（Interface） | 隐藏的实现 |
|---|---|---|
| `herdr-core-client` | `CoreClient::connect`、`call`、`events_subscribe`、`terminal_attach`、`doc_get/doc_set`、`AttachStream` | framed 编解码、握手、信用窗口、RPC 关联、`hc` 发现与自动启动、重试 |
| `herdr-workspace` | 布局树、几何命中、文档与合并、快照折叠、投影、prefix、toasts | 树路径、指纹、身份校验、三方合并、状态分类、事件折叠 |
| `herdr-terminal-view` | `TerminalView::new(stream, settings, colors, window, cx)` | 元素绘制、字形与网格、ANSI 调色板、选区、查找、copy mode、链接 |
| `herdr-design` | `Palette`、`Theme`、`HerdrThemes`、`Shape`、`Assets`、`Icon`、`agent_mark` | 调色板生成、Herdr 主题解析、Monokai Pro 公式、嵌入资源、同步到 gpui-component |
| `herdr-prefs` | `Store`、`Settings`、`LayoutTemplate`、`herdr_toast` | `prefs.json` 读写与迁移、Herdr `config.toml` 的 toast 配置 |
| `herdr-sidebar-info` | `Collector`、`Entry`、`Info` | 有界并发的 Git 与进程探测、sha2 缓存键、代次取消 |
| `herdr-git-diff` | `Changes`、`list/log/read/list_commit`、`build_diff`、`highlight`、`Search` | git 子进程与超时、patch 解析、syntect 高亮、虚拟行布局、正则搜索 |
| `herdr-ui-views` | `MainWindow`、`PlainWindow`、`state.rs` 的动作与属性、各面板 view | 事件订阅、投影重算、attach 差量、文档节流保存、主题与提示 |
| 二进制 `herdr-ui` | clap 参数、tracing、GPUI 启动、原生菜单与快捷键、supervisor | window options、窗口注册表、系统通知 |

依赖方向单向：只有 `crates/app` 装配具体实现；视图 crate 之间不互相导入。

### 3.2 数据所有权

- `herdr-core` 拥有权威事实：终端、机器、代理报告、订阅序列；`herdr-workspace::snapshot::TerminalSnapshot` 是它在客户端的一致投影，**每个终端只有一个地址、只出现一次**。
- `WorkspaceDoc`（`crates/workspace/src/doc.rs`）拥有客户端的空间/标签/分屏布局与当前空间，持久化为 `herdr-ui.state`（`SCHEMA = 1`，`MAX_DOC_BYTES = 1 MiB`）。
- `TerminalView` 拥有一次 attach 生命周期：析构即断开，不向核心发送任何“关闭工作区/终端”的语义。
- `herdr-prefs` 只拥有本应用自身的窗口、终端、通知与布局模板偏好，不重写 Herdr 的键位配置。

### 3.3 身份与迟到消息

`crates/workspace/src/identity.rs` 用四个独立生命周期的编号决定一条异步结果是否还对应当前画面（`IdentityGuard` 统一校验）：

| 值 | 生命周期 | 约束对象 |
|---|---|---|
| `TargetId` | 本窗口绑定的逻辑核心；只有显式切换核心才换新，普通重连保留 | 一切消息 |
| `Epoch` | 一次状态连接；每次（重）连递增 | 状态与 RPC 消息 |
| `ViewRevision` | 本窗口的用户选择；每次选择变化递增 | 会移动选择的结果 |
| `Generation` | 一个终端的一次 attach；再次 attach 同一地址也递增 | 终端流回调 |

仅凭 epoch 不够：用户可能在同一连接中切到别处。终端流必须跨 JSON 重连存活，因此按 `TargetId` + `Generation` 校验并**故意忽略** epoch。

### 3.4 不可变与投影

`TerminalSnapshot` 折叠事件后整体替换（`Arc<TerminalSnapshot>`），连同 `SnapshotRevision`、`Stale` 标记一起发布；视图不修改快照。`AppProjection`（`crates/workspace/src/projection.rs`）是纯函数投影：按空间/机器分组、代理过滤（`AgentFilter::{All, NeedsAttention, Working, ThisWorkspace}`）、代表状态选择，全部不触网、不做 IO；渲染线程不执行任何阻塞调用。

<a id="sync"></a>

## 4. herdr-core 协议与实时同步

### 4.1 传输与分帧

`crates/core-client/src/wire.rs`：连接后在 channel 0 上发送 `hello {"framed": true}`，握手成功后双方改成二进制帧：

```text
[channel: u32 LE][kind: u8][len: u32 LE][payload: [u8; len]]
```

`HEADER_LEN = 9`，`MAX_PAYLOAD = 16 MiB`；帧类型 `Data(0) Credit(1) Close(2) Resize(3) Focus(4) Facts(5) AutomaticInput(6) SizeControl(7)`。流控窗口 `WINDOW = 256 KiB`，`CREDIT_THRESHOLD = 32 KiB` 批量归还信用，避免服务端因慢读者阻塞或丢输出。

`discovery.rs` 解析目标：`--socket`/`HC_SOCKET`，`--session`/`HC_SESSION`（`normalize_session` 校验），`--hc-bin`/`HC_BIN`，以及 `herdr-core/config.toml` 的 `socket` 字段；未监听时按需执行 `<hc> server start --json`（透传 `HC_SESSION`/`HC_SOCKET`）。`connect_raw` 在启动核心后最多 30 次、每次 50ms 重试等 socket 就绪。`--connect` 只连接不启动。

### 4.2 握手与 RPC

`CoreClient::from_stream` 完成握手并暴露 `hello_info()`；`call`/`call_raw` 按 `id` 关联响应；错配、协议错误、`RpcError` 与 `ClientError::is_conflict()`（文档乐观并发冲突）分别处理。通道容量：attach 通道 256，事件通道 512（`ATTACH_CHANNEL_CAP` / `EVENT_CHANNEL_CAP`）。`ConnectionEpochs` 生成单调 epoch；`closed_watch()` 通知连接终止；`wait_terminal_cancellable` 提供可取消的等待。

RPC 覆盖：`server.status/stop/restart`（含全新环境重启与 `hc update` / `CoreConfig` / 会话切换）、`templates.list`（及 `~/.config/herdr-core/templates/*.md` 增删改）、`terminal.list/get/run/kill/rm/keep/label/read/send/keys/interrupt/put/attach/wait`（含观察者模式、尺寸控制、`keep`+`lost`+`restarted` 就地恢复、外部文件拖拽上传、可取消 `terminal.wait` 监视器）、`events.subscribe`（含 `children_of`）、`doc.get/doc.set`（含 `doc_update_with_retry` 与远端拉推同步）、`machine.list/add/connect/rename/rm/exec/access/block`（含远端 git diff 与侧栏信息适配器）、`network.status/invite_*/leave/login_*/relays`、`file.read/write/edit` 与 `rpc.discover`。

### 4.3 订阅与折叠

`events.subscribe`（可带 `terminal`/`docs`/`labels` 参数）返回 `channel`、`seq` 与当时的 `terminals`；`terminal.list` 额外给出 `machines` 与 `hidden_finished` 计数（它没有序列号）。`crates/workspace/src/snapshot.rs` 的 `snapshot_from_subscribe` / `snapshot_from_list` 建立初始状态，终端地址按 `<machine>/<terminal>` 规范化，事件只带裸地址时用其 `machine` 字段补齐，之后 `TerminalSnapshot::apply` 逐条折叠 `EventKind`：`created/lost/restarted/keep/finished/removed/status/turn/title/labels/size/doc/heartbeat/missed/other`。`heartbeat` 只是活性信号；`missed` 表示订阅者落后，随后会补一份新快照；未知 kind 归为 `Other` 而不报错。`ApplyOutcome` 区分是否真的改了状态，避免无谓重建投影。

代理状态来自程序自己的 OSC 7501 报告：`crates/workspace/src/status.rs` 的 `ProgramStatus` 只分类（`idle/working/done/blocked/error` 与未知词 `Other`），不改写原词；`representative_state` 决定一个空间或标签的代表状态。

### 4.4 连接监督

`crates/app/src/supervisor.rs` 在 Tokio 上跑一个长生命周期循环：

1. 生成 `ConnectionEpochs` 的新 epoch，`CoreClient::connect(target, epoch)`；
2. `events_subscribe` 并把事件转发到 UI；
3. 以 `SupervisorEvent::{Connecting, Connected{epoch, client, version, snapshot_value}, SubscriptionEvent, Disconnected{epoch, reason}}` 通知窗口；
4. 断开后从 250ms 起翻倍退避、上限 5s 重连（`ReconnectCore`、`RestartCore`、`SwitchCoreSession` 通过命令通道触发重连或热切会话/Socket）。

窗口侧 `ConnectionState::{Connecting, Connected, Reconnecting, Offline}` 只影响标题栏与依赖权威状态的动作可用性：状态通道断开时保留最后一份列表并标 stale，**不** 终止仍在工作的终端 attach。

### 4.5 工作区文档同步

`crates/workspace/src/doc.rs`：

- 读取：`doc.get` 返回 `version` 与文档；`DocLoad` 区分缺失/成功/冲突。
- 写入：`doc.set` 带版本，成功才前进版本；冲突时读回存储版本，用 `crates/workspace/src/merge.rs` 的 `merge(base, ours, theirs)` 做三方合并——单侧修改都保留，同处不同修改以存储版本为准并报告分歧。
- 保存状态机：`doc_dirty` 与 `doc_in_flight` 分离，在途期间的新修改在写完后立即再写一次；节流但不会丢掉最后一次编辑。

<a id="actions"></a>

## 5. 动作、结果与布局

### 5.1 动作管线

`crates/ui/src/state.rs` 用 `actions!` 声明全部 GPUI 动作（新建/重命名/关闭空间、标签、分屏、缩放、聚焦、查找、copy mode、resize mode、侧栏/详情/改动/提醒/zen/参考抽屉、命令面板、设置、保存布局模板、重连、重启核心、纯净窗口、退出……），并定义 `UiAction`/`UiCommandSink` 作为视图到窗口控制器的类型化命令通道。原生菜单、快捷键、工具栏、右键菜单与命令面板共用这些动作；没有任何视图直接改全局状态。

用户选择（`ViewRevision`）由窗口本地拥有：本地选择优先于服务端 focus，浏览不改服务端焦点；`SplitVertical/SplitHorizontal` 显式携带目标窗格并请求焦点，其余浏览动作本地完成。

### 5.2 分屏树与几何

`crates/workspace/src/tree.rs` 的 `SplitNode` 是二叉树，叶子是一个窗格；`TreePath` 用 `false/true` 表示第一/第二个孩子，JSON 形式与 Herdr 的 `LayoutNode` 一致，可原样读写布局模板。`LayoutFingerprint` 记录拓扑摘要，比例单独存放，拖动不会把自己的比例回显误判为结构变化。

`crates/workspace/src/layout.rs` + `geometry.rs`：先在源区域布局，再 `project` 到窗口 DIP 矩形；命中分隔线用 `hit_split`（`DIVIDER_HIT_WIDTH = 8.0`），比例夹在 `MIN_RATIO = 0.1` 与 `MAX_RATIO = 0.9`，默认 `DEFAULT_RATIO = 0.5`。发丝线常显、hover/drag 加粗为 2px 强调色；拖动用本地预览保证跟手，同一分隔线只保留一个在途比例请求和可覆盖的待发值。`Direction` 支持 `left/down/up/right`，`SplitDirection` 与 `points_at_second` 决定树路径。

### 5.3 缩放与关闭

放大/恢复由核心的布局状态表达（`Layout.zoomed`），与字体缩放（`zoom_in/zoom_out/zoom_reset`）是两件事。关闭窗格/空间发送明确 RPC 并在权威快照确认移除前不抢本地选择；结果未知时不自动重放有副作用的动作，只刷新后由用户决定。

<a id="terminal"></a>

## 6. 终端视图（`herdr-terminal-view`）

### 6.1 会话与解析

`TerminalSession`（`session.rs`）持有 `alacritty_terminal` 的 `Term`、网格尺寸与 `AttachStream`：核心发来的 `Data` 帧直接喂给 VT 解析器，`SizeControl` 帧对齐行列；本地尺寸变化发 `Resize` 帧；输出通过 `TerminalEvent` 通知视图重绘（`GridSize` 双向对齐）。`AttachStream` 的 `AttachEvent::{Data, SizeControl, Closed}` 来自 `crates/core-client/src/attach.rs`，关闭时只结束本次 attach。

### 6.2 绘制

`element.rs` 的 `TerminalElement` 是自绘 GPUI 元素：按 `TerminalView` 的边界与字号排版一行文本（`text.rs` 处理字宽与簇），以 `colors.rs` 的 `TerminalColors` 上色。亮/暗各有一张内嵌 16 色 ANSI 表（`DARK_ANSI_HEX` / `LIGHT_ANSI_HEX`），跟随 Herdr 主题时用 `TerminalColors::from_herdr` 取核心给出的 ANSI 与内容底色；程序显式输出的 16/256/RGB 颜色原样渲染，不映射成 UI 语义色。

### 6.3 交互

- 键盘输入：`keys.rs` 把 GPUI `KeyDownEvent` 归一成终端编码，`input.rs` 缓冲并按顺序写入 attach；IME 提交文本走同一通道，组合时不提前发送。
- prefix：`TerminalView` 在送字节前先过 `PrefixMachine`（`prefix_pending`），被消费的 prefix 动作不发往远端；字面 Ctrl-B 等转义由 `crates/workspace/src/prefix.rs` 的 `literal_key` 生成。
- 查找：`find.rs` 做字面量搜索（大小写智能匹配、命中可重叠；正则仅用于 Unicode 折叠），并高亮命中，`Find/FindNext/FindPrevious` 对应 `Cmd+F/G/Shift+G`（其他平台 `Ctrl+Shift+F/G/H`）。
- 选区与复制：指针拖动按 `TermPoint` 选区，`copy_on_select` 结束时自动复制；块光标/竖线/下划线由首选项与程序请求共同决定。
- copy mode（`copy_mode.rs`）与链接（`links.rs`）：hover 命中 UTF-8 链接目标；`CopyMode` 提供键盘浏览与复制。
- 悬停与滚动：滚轮按行折算并保留余数（`scroll_remainder`），终端自身历史由核心持有；`copied_until`/`blink_at` 用本地定时任务驱动重绘，不重建视图。

<a id="collectors"></a>

## 7. 侧栏辅助信息与 Git 改动

### 7.1 `herdr-sidebar-info`

核心快照不含分支与监听端口，因此侧栏在 UI 线程之外有界采集：

- `REFRESH_INTERVAL = 5s` 周期刷新，`COLLECTION_TIMEOUT = 5s` 单次上限；
- Git 探测并发上限 `GIT_CONCURRENCY = 4`（`git.rs`），端口归属与进程检查在 `process.rs`、`directories.rs`；
- 结果按来源（路径/进程出生标识/工作区 ID）用 sha2 求缓存键，来源未变时复用；代次变化即取消旧任务，迟到结果只有在身份匹配时才安装；
- `PublishedSnapshot` 发布不可变的 `WorkspaceSnapshot`/`TabSnapshot`/`PaneSnapshot`/`Entry`，视图只读。

### 7.2 `herdr-git-diff`

只读、异步、有界：

- `git.rs` 以子进程读取 `status`、`log`、`diff`，每次带超时（`LIST_TIMEOUT = 15s`）；`MAX_TEXT = 1 MiB`、`MAX_OUTPUT = 4 MiB`、`MAX_COMMITS = 100`；二进制、非 UTF-8 或超限内容以提示代替正文。
- `model.rs` 定义 `Changes/Commit/File/Diff/Status/Text`；`layout.rs` 把 unified patch 变成可虚拟滚动的行（`MAX_DIFF_LINES = 100_000`），`DiffLayout` 支持单栏与左右对照两种排布。
- `highlight.rs` 用 syntect 生成 `HighlightSpan`；`search.rs` 做大小写不敏感/敏感/正则搜索，最多 `MAX_SEARCH_MATCHES = 10_000` 条命中。
- 视图在 `crates/ui/src/changes.rs`：虚拟化的行列表、Unified/Split 切换、文件与提交选择、手动 Refresh；加载与错误状态都显式呈现。

<a id="input"></a>

## 8. prefix、键位与菜单

### 8.1 prefix 状态机

`crates/workspace/src/prefix.rs`：

- `Bindings::defaults()` 给出默认表：prefix 为 `ctrl+b`，映射包含 `prefix+?`(help)、`prefix+s`(settings)、`prefix+shift+n/g/w/d`(新建 worktree/工作区、重命名、关闭)、`prefix+w`(workspace picker)、`prefix+b`(toggle_sidebar)、`prefix+q`(detach)、`prefix+c/p/n/shift+x`(标签)、`prefix+v/%/d`(垂直分屏)、`prefix+-/"`(水平分屏)、`prefix+h/j/k/l` 与方向键（聚焦）、`prefix+shift+h/j/k/l`（交换）、`prefix+z`(zoom)、`prefix+x`(close_pane)、`prefix+r`(resize_mode)、`prefix+[`(copy_mode)、`prefix+e`(edit_scrollback)、`prefix+space`(循环窗格)、`prefix+1..9`(switch_tab，索引存于 `indices`)；`keys.command` 定义的自定义命令进入 `commands`，无法解析的绑定进 `diagnostics`。
- `PrefixMachine` 是 UI 线程状态机：`PrefixResult{consumed, action, index, send}` 表示一次按键的结果；resize 模式在此维护（方向键按步进调整当前分隔线比例）。
- `literal_key` 生成需要转义的字面序列；`direct_keys_for_platform("macos")` 与其它平台各自返回加速键表，供快捷键抽屉与视图显示。

### 8.2 菜单与快捷键

`crates/app/src/menus.rs` 的 `install_menus_and_keybindings` 安装原生菜单（Herdr UI / File / Edit / View / Panes / Core）和平台快捷键：macOS 以 Cmd 为主（`Cmd+T`、`Cmd+D`、`Cmd+Shift+D`、`Cmd+W`、`Cmd+B`、`Cmd+F/G`、`Cmd+P`、`Cmd+,`、`Ctrl+Cmd+Z` 等），其他平台用 Ctrl 组合（`Ctrl+Shift+T/D/W/B/F/G/P/,`、`Ctrl+PageUp/PageDown`、`Ctrl+Alt+D` 等），非 macOS 另有平台差异：Windows 用 `Ctrl+Shift+E`/`Ctrl+Shift+Left/Right/Up/Down`，Linux 用 `Ctrl+Alt+D`/`Ctrl+Shift+[`/`]` 与 `Ctrl+Alt+方向键`。菜单与快捷键只绑定 `herdr_ui_views::state` 里的动作。

<a id="prefs"></a>

## 9. 偏好、通知与主题

### 9.1 首选项

`crates/prefs/src/lib.rs` 的 `Settings`：`window_theme`（system/light/dark）、`color_scheme`（native/herdr/内置主题名）、`font_family`、`font_size`(13.0)、`font_weight`(400)、`line_height`(1.0)、`copy_on_select`、`minimum_contrast`(4.5)、`option_as_alt`、`cursor`、`cursor_blink`、`toast{delivery, position, delay_seconds}`、`startup_mode`(auto/herdr/plain)、`agent_view`、`share_reminders`，以及 `LayoutTemplate` 列表。文件位于系统配置目录的 `hergo/prefs.json`，首次读取时回退到旧目录 `herdr-ui`；`Store::memory()` 供无磁盘环境回退。`crates/prefs/src/herdr.rs` 只读取 Herdr `config.toml` 的 `[ui.toast]`，不写回。

设置面板（`crates/ui/src/settings/`）分为七段：Appearance、Terminal、Notifications、Core Runtime（核心版本、会话、socket、`hc` 路径、运行时间与资源）、Templates（`hc templates` 清单与本应用保存的布局模板）、Machines & Network（机器连接状态与 Iroh 网络邀请）、About & Shortcuts（应用与核心版本、只读快捷键卡片与快捷键面板入口）。

### 9.2 提醒与提示

`crates/workspace/src/toasts.rs`：`NoticeKind::{NeedsAttention, Finished, OutputMatched, UpdateInstalled, Other}` 决定驻留时长（8s / 5s / 5s / 3s / 5s）；当前由状态迁移产生的是 `NeedsAttention` 与 `Finished`，其余变体保留给已匹配输出与本机更新提示的扩展点。，`StatusTransitionTracker` 从快照状态变化推导提醒（同一终端的状态迁移只触发一次），`ToastQueue` 去重与排序。投递方式跟随 `ToastDelivery::{Off, Herdr, System}`：应用内卡片由 `crates/ui/src/toasts.rs` 渲染，系统通知由 `crates/app/src/notifications.rs` 在后台线程调用系统工具。提醒面板见 `crates/ui/src/reminders.rs`，取消提醒不会关闭终端。

### 9.3 设计令牌

`crates/design`：

- `Palette`（`palette.rs`）：语义化亮/暗令牌；`window_colors(dark, window_active, ...)` 按状态调整（失焦只换选中底色）。
- `Theme`（`theme.rs`）/`HerdrThemes`（`herdr.rs`）：控件主题与 Herdr 主题，`herdr_themes(light, dark)` 解析内置调色板（上游 `herdr_palettes.json` 与本地 `local_palettes.json`/`local_ansi.json` 编译期嵌入）与用户配置，`HerdrThemes::sync_to` 同步到 gpui-component 控件。
- `monokai_pro.rs`：Monokai Pro / Light 调色板与选区公式；`local_palettes.json`：Everforest、Flexoki、Ayu 的亮/暗调色板与 ANSI 颜色。来源见 `crates/design/herdr-ATTRIBUTION.md` 与各自许可证。
- `shape.rs`：`shapes(window)` 按同心圆角派生（`gap = 8`、`panel = max(10, window - gap)`、`row/card` 内缩、`popover = 12`、`menu_item = 8`、`dialog = max(16, panel)`），`window_corner_radius()` 在 macOS 26+ 取 26、更早系统取 10。
- `agent.rs`/`assets.rs`：`Icon`（59 个 Lucide 图标）与代理品牌 logo（20 个，含亮/暗双版共 40 个文件）经 `rust-embed` 嵌入；`agent_mark` 按核心报告的代理身份选图，未知代理回退 `bot`，普通终端用 `terminal`。

### 9.4 可访问性

普通 UI 文字 ≥ 4.5:1、必要控件边界与焦点环 ≥ 3:1 是令牌层面的约束（`palette.rs` 与其测试）。状态同时用**形状不同的标记**表达，不只靠颜色：`crates/ui/src/status_mark.rs` 在减少动态效果时保持静态形状；控件带可访问名称与焦点环，装饰图标不重复朗读。字体、行高、最小对比度都由 `Settings` 控制并作用到终端视图与控件主题。

<a id="lifecycle"></a>

## 10. 生命周期、错误与打包

### 10.1 启动

`crates/app/src/main.rs`：clap 解析（`--plain`、`--socket`、`--session`、`--hc-bin`、`--connect`）→ tracing 初始化（默认 `herdr_ui=info,herdr_ui_views=info,herdr_core_client=info,warn`，可用 `RUST_LOG` 覆盖）→ 打开 `PrefsStore`（失败则内存回退）→ Tokio 运行时 → GPUI 应用（`with_assets(herdr_design::Assets)`、`gpui_component::init`、`install_menus_and_keybindings`）→ 启动 supervisor → 建立 `MainWindow` 或 `PlainWindow`。`MainWindowConfig` 传入 Tokio handle、核心目标、prefs 与 `AppPlatformHooks`，窗口经 hooks 把生命周期事件写回注册表。

### 10.2 运行期错误

- 核心未找到 → `DiscoveryError::BinaryNotFound`，标题栏显示失败原因与 “Reconnect to core”；换路径需用 `--hc-bin` 或 `HC_BIN` 重新启动。
- 握手或协议不兼容 → `ClientError::Handshake`，不降级为轮询。
- 文档冲突 → `ClientError::is_conflict()` → 读回 + 三方合并。
- 终端 attach 失败只影响对应窗格，显示原因与重试；状态链路照常。
- 侧栏采集超时不影响终端与快照；结果在下一次刷新补齐。
- 日志经 `tracing` 输出，带 epoch、终端地址等结构化字段，不记录终端正文与粘贴内容，无遥测。

### 10.3 退出

关闭窗口 = 释放本地资源：视图析构结束 `AttachStream`，supervisor 随之退出，`herdr-core` 里的终端与工作区继续存在。`Quit` 动作与 `WindowRegistry` 负责多窗口顺序关闭。

### 10.4 打包与发布

- `packaging/bundle-macos.sh`：组装 `herdr-ui.app`，把 `hc` 作为 sidecar 放进 `Contents/Helpers/hc`（与 `herdr_core_client::resolve_hc_binary` 的查找顺序一致：显式参数 → `HC_BIN`/`HERDR_CORE_BIN` → 可执行文件同目录与 macOS `../Helpers`/`../Resources` → `~/.local/bin` → `PATH`），可选 `--dmg` 生成压缩镜像、`app.tar.gz` 与 `SHA256SUMS`；支持 `--debug`、`--skip-build`、`--version`、`--hc-bin`、`--out-dir`。应用标识 `dev.hergo.ui`。
- `.github/workflows/rust-package.yml`（`workflow_dispatch` 与 `rust-v*` 标签）：macOS 跑 `cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、安装 `hc`、`cargo build --release --locked --bin herdr-ui`、打 DMG；Linux（ubuntu-24.04 + GPUI 依赖）跑测试、构建并产出 `herdr-ui-<version>-linux-x86_64.tar.gz` + `sha256sum`；Windows 同样测试、构建并产出 `herdr-ui-<version>-windows-x86_64.zip` + SHA256。三者都上传 artifact。
- `.github/workflows/pages.yml` 部署 `website/`。
- 版本号取自 `crates/app/Cargo.toml`。

<a id="acceptance"></a>

## 11. 测试与验收

`cargo test --workspace` 覆盖下表中的自动化面；真实窗口行为仍需实机确认。

| 测试面 | 覆盖位置与场景 |
|---|---|
| 线协议与客户端 | `core-client`：模拟 framed 握手、RPC 关联、事件与 attach 流、信用窗口、超限载荷、发现与路径解析 |
| 快照与折叠 | `workspace::snapshot`：订阅快照与增量事件、未知 kind、`missed` 补快照、终端地址唯一性 |
| 文档与合并 | `workspace::doc`/`merge`：版本推进、冲突三方合并、分歧报告、大小上限 |
| 布局与几何 | `workspace::tree`/`layout`/`geometry`：路径、指纹、命中、比例夹取、投影 |
| 身份校验 | `workspace::identity`：迟到结果按 target/epoch/revision/generation 丢弃 |
| prefix | `workspace::prefix`：默认表、状态机、字面转义、平台加速键 |
| 通知 | `workspace::toasts`：状态迁移检测与队列去重 |
| 终端 | `terminal-view`：协议编码、颜色表、查找与选区、copy mode |
| 主题与资源 | `design`：调色板与对比度、Herdr 主题解析、嵌入资源完整性（59 图标 / 20 备份 / 40 文件） |
| 偏好 | `prefs`：读写、迁移、Herdr toast 解析 |
| 侧栏与 diff | `sidebar-info`、`git-diff`：采集超时与取消、模型解析、diff 布局、搜索上限、高亮 |

需要真实环境验证的部分：窗口材质与同心圆角、字体与实际抗锯齿、真实 GTK/Wayland/Windows 端点、IME 与组合输入、服务端滚动与 attach 尺寸同步、真实 `herdr-core` 版本兼容性。测试不伪造这些结论；`design` 的对比度测试只覆盖令牌层面的静态数值。

### 参考依据

- [hc 线协议](../reference/hc-wire-protocol.md)、[hc OpenRPC](../reference/hc.openrpc.json)、[Herdr API schema](../reference/herdr-api-schema.json)：保存的机器可读参考，不保证等于本机版本。
- `crates/` 各模块的文档注释是行为的最终说明：`core-client/src/{wire,client,attach,discovery}.rs`、`workspace/src/{snapshot,doc,merge,identity,layout,tree,prefix,toasts}.rs`、`terminal-view/src/{session,element,colors}.rs`。
- [图标授权](../assets/icons/NOTICE.md)、[Lobe 图标许可证](../assets/licenses/lobe-icons-1.98.0.LICENSE)、[Herdr 配色来源](../crates/design/herdr-ATTRIBUTION.md)、[Monokai Pro 许可证](../crates/design/monokai-pro-LICENSE)、[Everforest](../crates/design/everforest-LICENSE)、[Flexoki](../crates/design/flexoki-LICENSE) 与 [Ayu](../crates/design/ayu-LICENSE) 许可证。
