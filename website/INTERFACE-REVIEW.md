# Scope and Coverage

模式：full。范围：`website/` 中英双语官网，包括首屏、原生应用交互预览、工作流程、原生体验介绍、下载、FAQ、页脚与 404。实现为原生 HTML/CSS/JavaScript；沿用暖白、橙色和系统字体。原生应用预览单独使用应用源码中的窗口配色及紧凑布局。

最终视觉参照为用户提供的真实应用截图，并对照 `crates/design/src/palette.rs`、`crates/ui/src/sidebar.rs`、`crates/ui/src/tabbar.rs`。不修改桌面应用源码，不提交或部署网站。

| Domain | Evidence inspected | Result |
| --- | --- | --- |
| Accessibility | 命名、按钮状态、导航焦点恢复、滚动区域键盘操作；主内容、网站导航、页脚与 404 的 axe 检查 | 已修复可滚动终端缺少焦点的问题；检查范围内无遗留违规 |
| Layout | 实机截图、桌面渲染、320/375/800/1440px 宽度、侧栏与终端比例 | 已修复应用布局失真与窄屏侧栏溢出 |
| Writing | 中英文内容、下载目的地、示例会话说明、筛选空状态 | 无未定义译文；空状态提供恢复操作 |
| Typography | 原生紧凑列表与等宽终端、官网标题及正文、手机搜索字号 | 保留原生密度；手机搜索 16px；官网正文正常换行 |
| Colors | 原生深浅背景、列表选中态、终端文字；axe 对比度检查与符号颜色计算 | 深浅预览均无自动对比度违规；补测符号颜色最低 5.34:1 |
| UI | 窗口控制位置、圆角、标签与视图同步、配色按钮、减少动态效果 | 移除虚构卡片；交互状态同步；减少动态效果时活动动画为 0 |

# Findings

以下为本次实现中已解决的问题，无待处理项。

| # | Severity | Domain | Location | Before | After | Why |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | HIGH | Layout | `website/index.html:65`, `website/native-preview.css:6` | 浅色工作台、跨窗口标题栏、大卡片，与实机结构不符 | 默认深色单终端；侧栏顶部窗口按钮；内容区顶部胶囊标签；紧凑 Spaces/Agents 列表 | 产品主视觉需要准确呈现实际应用 |
| 2 | MEDIUM | UI | `website/app.js:225` | 标签、分屏和 Diff 分别修改局部状态，可能留下隐藏面板 | `setDemoView()` 同步可见面板、活动标签、工具栏说明与按钮状态 | 防止操作后出现空白或状态矛盾 |
| 3 | MEDIUM | Accessibility | `website/index.html:93`, `website/index.html:107` | 可滚动终端输出无法聚焦 | 使用 `tabindex="0"`、区域名称与原生键盘滚动 | 保证键盘能查看全部输出 |
| 4 | MEDIUM | Layout | `website/native-preview.css:50` | 窄屏侧栏内容撑出窗口底部 | 侧栏允许收缩，Spaces/Agents 独立滚动，底部栏保持窗口内 | 防止内容溢出背景并影响可读性 |
| 5 | MEDIUM | Writing | `website/index.html:79`, `website/app.js:263` | 筛选无结果只显示空白 | 显示无匹配结果及清空搜索说明，播报可见数量 | 让用户理解空状态并能够恢复 |

# Considered but Rejected

| Location | Candidate | Rejected because |
| --- | --- | --- |
| 原生应用预览 | 直接发布用户提供的实机截图 | 截图包含实际工作内容；使用不含用户信息的示例输出，保留原生结构 |
| `website/native-preview.css:6` | 将原生界面一起改为暖白橙色 | 会继续偏离用户要求的真实产品；暖白橙色用于官网外层 |
| 窄屏应用预览 | 将侧栏变成横向项目按钮、上下堆叠终端 | 会改变真实窗口结构；保留窗口，提供横向查看提示和键盘滚动 |
| 交互预览 | 接入真实 Herdr 服务以执行输入 | 官网只需要展示产品，不应依赖访问者本地服务；页面已明确标注示例会话 |

# Verification

已执行：

| Command or steps | Observed result |
| --- | --- |
| `node --check website/app.js` | 通过 |
| Python `HTMLParser` 分别解析 `index.html`、`404.html`；检查本地 `src/href`、片段目标与重复 ID | 20 条本地资源引用有效，片段目标存在，无重复 ID |
| `chrome-use --session hergo-redesign set viewport 1440 1100`；分别查看中文、英文与原生窗口截图 | 完整桌面布局已查看，默认深色，应用主视觉与参考布局一致 |
| `set viewport 800 1000`、`set viewport 320 900`、`set viewport 375 900`；读取 `document.documentElement.scrollWidth` | 页面宽度分别为 800、320、375，无页面横向溢出；原生窗口在独立区域横向查看 |
| `click '[data-terminal-tab="2"]'` → `click 'button[data-mode="split"]'` | Shell 标签只显示 Shell；随后分屏同时显示 Droid 与 Shell |
| `click '[data-terminal-tab="3"]'` → `click 'button[data-mode="workspace"]'` | Diff 对应标签 3；切回专注恢复 Droid 与标签 1 |
| `fill '#demo-filter' 'nomatch'` → `fill '#demo-filter' ''` | 无结果时数量为 0、显示恢复说明；清空后恢复六个工作区 |
| `click '[data-workspace="website"]'` | 项目、路径与分支同步为 website、`~/code/website`、`feat/landing` |
| `click '#language-toggle'`；检查 `[data-i18n]` 与所有图片 | 中英文切换正常，无 undefined 文案，无破图 |
| 手机 `click '#menu-toggle'` → `press Escape` | 打开时焦点进入第一条导航；关闭后焦点返回菜单按钮 |
| `press ArrowRight --selector '.native-viewport' --hold 150` | 预览区域获得焦点，横向滚动 40px |
| `press End --selector '.native-primary > .native-output'` | 输出区域获得焦点，输出滚动 62px |
| `a11y --selector '#main-content' --tags wcag2a,wcag2aa --json` | 桌面默认深色、浅色、Diff，以及手机深浅色状态均为 0 violations |
| `a11y --selector '.header-shell, .site-footer' --tags wcag2a,wcag2aa --json` | 0 violations |
| `open http://127.0.0.1:4173/404.html`；`a11y --selector 'main' --tags wcag2a,wcag2aa --json` | 0 violations，返回链接指向网站根路径，无手机页面溢出 |
| `set media light reduced-motion`；读取 `document.getAnimations()` | 减少动态效果启用，活动动画为 0 |
| 对 axe 标记为人工检查的符号读取计算样式，合成祖先背景并计算 WCAG 对比度 | 深色终端符号为 8.07–10.27:1；页面其余符号为 5.34–7.61:1。axe 的 incomplete 不能等同于违规 |
| `git status --short` | 仅 `?? website/`；未修改原生应用文件 |

浏览器命令均使用独立会话 `hergo-redesign`。自动检查限定网站自身主内容、导航与页脚，避免将浏览器扩展注入内容误判为网站问题。

视觉证据保存在仓库的 `.build/website-preview/`：

- `final-native-window.png`：最终原生窗口。
- `final-desktop-zh.png`、`final-desktop-en.png`：中英文桌面整页。
- `final-mobile-375-zh.png`、`final-mobile-320-en.png`：手机布局。
- `final-mobile-hero-zh.png`：手机首屏。

Not verified：

- Safari、Firefox、真实 iOS/Android 设备及屏幕阅读器实测。
- 200% 浏览器缩放、强制颜色模式与 10% 速度动画回放。
- GitHub Pages 线上托管、线上自定义 404 分发、安装包下载与安装。尚未部署。
- 此为浏览器中的产品演示，不是原生应用运行测试；终端内容不执行命令。

# Verdict

本次确认的问题均已修复，以上已声明的浏览器检查范围通过。未验证项目不代表已获得跨平台或完整无障碍认证。

Approve
