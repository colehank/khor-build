# 守门:什么必须走 token、有哪几道门、怎么加新档

> 2026-09-25 从旧 `docs/DESIGN.md` 第一至三节原样搬来(设计系统换成 `docs/design-system/` 时,这几节没有别处可去)。
> 文中「这份文档」「第二节」指的就是这一份。`npm run gates` 读这份文件:**每个 `npm run` 入口都必须在这里被点名**。

通过 `npm run history-reader` 运行的 `node scripts/check-chat-mount-range.mjs` 覆盖聊天虚拟行在 30 次短距离往返、大跳转、改变窗口和缩短列表时的挂载范围，检查可视行、相邻行及数量上限。安装版帧间隔另测。

补充：`npm run scroll-surfaces -- --material` 对照固定列表标题的实际背景色像素，覆盖浅深主题与 Chromium/WebKit；`SCROLL_SURFACES_MATERIAL_DIR` 可保留颜色测量与截图。它使用既有正式共享组件夹具，不模拟原生窗口材质。

`node scripts/check-committed-callback.mjs` 检查稳定控件事件只使用最新已提交的表单状态，未提交或中断渲染不能替换事件归属。`NEW_SESSION_RENDER_OUT=/abs node scripts/check-new-session-render-ui.mjs` 在 Chromium/WebKit 的真实 SDK 控件中对照 30 次无关父更新：原控件仍反复拟合 rim，新建表单未变化的头、名称、目录、机器控件不拟合；随后验证真实字段输入、类型选择、语言、resize、主题、按压和最新回调。`NEW_SESSION_RENDER_BASELINE=1` 强制夹具两边都走原控件，必须在无关更新门变红。该门不替代安装版 S5 的 30 轮帧间隔与真实交互门。

`IMPORT_RENDER_OUT=/abs npm run import-controls-render-ui` 在 Chromium/WebKit 对照实际导入头控件的 30 次父更新，再做 30 次真实目录／最近切换；未变化的返回、机器、筛选、搜索、刷新、确认控件不重复拟合。原控件反例保留（`IMPORT_RENDER_BASELINE=1` 应在无关更新门变红）。随后检查最新选择的 Apply、切机器清除筛选、Refresh 所属、batch 禁用与 loading、语言、真实 resize/theme/按压及原 DOM。该门不关闭 SDK 动效、不替代完整导入功能门或安装版 S5。

`node scripts/check-navigation-seats.mjs` 执行 App 实际导航项派生，检查无关提交引用稳定、当前顺序、语言、badge 与溢出降零；与 `check-navigation-feedback.mjs` 一起通过 `npm run frontend-async-lifecycle`，pending 旧路由不能折叠错误页面的反断言保留。`NAV_RENDER_OUT=/abs npm run navigation-render-ui` 在 Chromium/WebKit 的真实宽导航中对照 30 次父更新，再做 30 次实际选中：只有正在切换的 SDK 控件更新，More 不重复拟合。继续验证最新事件、More 三类动作、badge、顺序、语言、主题、真实 resize、DOM 与原生材质能力切换。`NAV_RENDER_BASELINE=1` 应在父更新门 stage 2 变红；该门不替代完整导航手势／设置草稿门或安装版 S5 的 30 轮数值门。

导入／导航主题门按真实 main edge skin 检查：其 SDK rim lighting 为零，透明纹理可以合法不变，实际主题边缘由 `::after` 绘制。门要求 light→dark 后该真实边缘 paint 改变、材质仍连接且几何不变；导入同时要求未抑制的确认按钮 SDK rim 与 lighting 实际改变。随后真实 resize 仍必须改变尺寸与 SDK rim，按压门保留。导航只点击可访问的真实 tab，不能点击 SDK 镜片内的展示副本。`node scripts/check-control-theme-contract.mjs` 检查这些主题证据、零同值写、断连／几何拒绝、清理与数字隐私，随原 feedback gate 接入。

`npm run lab:workbench` 启动 Storybook 验收工作台；`npm run lab:workbench:build` 构建静态工作台，嵌入完整正式 App Lab，设备尺寸与环境参数仅用于预览。

## 一、什么必须走 token

`npm run frontend-async-lifecycle` 在真实生产模块和组件、受控 transport／hook 调度边界检查启动存储拒绝、取消后的迟到回执、账户能力失败重试和目录版本乱序；接入 unit，不声称浏览器绘制或原生验收。`npm run scroll-owner-lifecycle` 在真实 Glisse ScrollArea 上计量正文更新不得重复发现未变化的标题所有者，并检查真实标题 resize、逻辑前置内容和替换视口；接入 glisse-ui。均保留结果 JSON。

`npm run deck-contact-lifecycle`（`node scripts/check-deck-contact-lifecycle.mjs`）使用真实 DeckBand／React／门户浮层，在 Chromium、WebKit 的顶部会话身份和底部文件甲板检查控件外结束、两种 touchstart／pointerdown 顺序、所属／无关手指、未知接触消失、捕获取得／释放异常、失焦、离页、Escape、捕获丢失和卸载。主动切换、新建、全部只提交一次，取消和重复结束不产生动作；Chromium另用CDP真实触摸。捕获异常与事件顺序为受控注入，WebKit不冒充物理iPhone。加入 session-navigation-ui 和 test:interaction，证据通过 DECK_CONTACT_OUT 保留。

`LAB_CHECKS=frontend-maturity node dev/lab/check-app.mjs` 复用 `LAB_BUNDLE`／`LAB_REPORT`：完整 App 在 Chromium／WebKit 检查设置外部导航的草稿决定（取消不得产生半次路由或标签写入），以及导入预览始终保留一个发现实例、返回手势中间与取消／完成时的机器、过滤、勾选及 DOM 所有者。触摸事件检查不代替物理 iPhone 手势合成与惯性验收。`npm run atlas` 的 retained 场景另外计量 1／4／12 个真实 WebGL terminal 共享同一 atlas 时的 clear、模型和 refresh 调用量；没有字体而跳过不作通过。

`node scripts/check-menu-release.mjs` 是 `glisse-ui` 的公共菜单手势门：鼠标、触控、键盘、关闭后卸载、异步拒绝、取消、内嵌表单和下一次主动点击。`LAB_CHECKS=menu-activation node dev/lab/check-app.mjs` 在正式 App 复验复制 ID／复制目录路径不打开背后列表行，沿用 `LAB_BUNDLE`／`LAB_REPORT`；iPhone 上的真实长按及兼容事件合成另做真机验收。

`LAB_CHECKS=scroll-edge-ground node dev/lab/check-app.mjs` 检查正式 App 的顶部渐隐截图像素、真实滚动视口与范围，以及全局原生磨砂策略；覆盖深浅主题、宽窄屏和两种浏览器，沿用 `LAB_BUNDLE` 和 `LAB_REPORT`。

`LAB_CHECKS=session-read-errors node dev/lab/check-app.mjs` 检查正式 App 的锁忙／连接失败分类、最近成功列表保留、跨页状态归属与恢复；不是另一份轮询模拟。沿用 `LAB_BUNDLE` 和 `LAB_REPORT`。

`node scripts/check-lab-local-reads.mjs` 验证可选本机只读 Lab 数据源的读取白名单、凭据隔离、并发合并、缓存、进程查询范围及错误，不连接真实账号；已纳入 unit 入口。真实数据仅由可信 runtime 开启，普通夹具验收保持隔离。

`node scripts/check-attachment-paths.mjs` 检查 GUI 与 Khor 持久附件路径格式的往返及普通正文保留；已纳入 unit 入口。`LAB_CHECKS=sent-attachments node dev/lab/check-app.mjs` 使用既有 `LAB_BUNDLE`／`LAB_REPORT` 检查真实发送、叠片归属、展开位置、键盘、草稿预览与原文件打开，默认完整 App 检查也运行。开发阶段只针对本次附件链路冒烟。

完整 App Lab 的 `LAB_CHECKS=streaming-disclosures node dev/lab/check-app.mjs` 沿用 `LAB_BUNDLE`／`LAB_REPORT`，默认完整检查也运行。它检查 ACP 与 Khor 流式结束时用户选定的工具展开状态、原 DOM、正文锚点及工具内滚动位置保留；用户未操作的过程仍正常归档，完成后主动收起仍有效。开发迭代只运行该 helper 的针对性检查，完整浏览器矩阵留待批次验收。

字号、行高、字重、圆角、间距、像素尺寸、动效时长——组件里出现这几类的
字面量就是在 tokens.css 之外新开了一个出处。写法上:

- 字号/行高:`text-xs/sm/base/lg/hero` 或语义层 `text-title/fact/aux`,
  每档自带行高;
- 字重:`font-body/label/title`,**不用数字名**(`font-medium` 这类)——
  数字说的是「多重」,语义层说的是「这行是什么」,前者每个人手感不同,
  后者查一次表就一致;
- 读数(百分比、token 数、字节、时刻)一律加 `tabular-nums`:
  数字不齐列,扫读就得逐个对齐小数点;
- 动效时长:CSS 侧 `--time-yield`,TS 侧 `lib/tempo.ts`——同名同值,
  型式守门核对(setTimeout 读不了 custom property,这是那对双胞胎
  存在的原因,不是允许再生一对的先例);
- 触控热区:凡手指要落的控件,热区不低于 `--touch`
  (`min-h-touch`/`min-w-touch`;依据与出处在 tokens.css 注释)。
  **扩的是热区不是图形**,且按下/选中的底色要画在扩后的盒上——
  否则手指找得到的目标,眼睛没被告知过。

**它挡不住的**:选错语义档(标签穿成标题)编译照过、守门照绿——
那要靠「一个块一个 title」的版式判断,写在 tokens.css 的 ink weights
注释里,没有机器能替人读意图。

## 二、守门不止两道——能跑的清单在 package.json,判据在这儿

新增会话运行时回归：

| 入口 | 验证 |
|---|---|
| `npm run session-directory` | 实际会话目录 planner：完整父目录事实才判缺失，输入阶段无写入，创建时逐级 mkdir；权限、离线、截断、并发创建、取消与 App Lab 传输一致性 |
| `npm run viewport-resume` | 实际 visual viewport 监听：后台键盘旧高度恢复，pageshow/focus/原生前台事件重新测量，保留原输入和焦点并清理监听 |
| `npm run workspace-navigation` | 正式工作区导航：普通目录不显示 Git 历史，Git 目录显示；Lab 普通目录、子目录、相邻路径与跨机器仓库事实一致 |
| `npm run page-exit` | Android C1 单出口回归（`PageExitBroker` 与 held ledger，native IPC promises 受控）：出口切换的顺序与 epoch、同出口幂等、关页/丢 borrow/重定向 tab 的先后、失败与迟到回执；只验证前端 broker 顺序，不冒充真实 WebView/代理验收 |
| `npm run subscription-import` | 正式额度登记弹窗：复用会话导入控件、机器搜索／多选／全部、订阅搜索、逐机发现、已登记排除／空／不通／旧版本、重试、点行导入、失败保留筛选、防止重复提交、计费登记回归；隔离 API fixture，不读取真实登录 |
| `npm run recent-places-ui` | 正式最近访问行：长网址、路径与机器名；160–900 宽度，鼠标与触摸，Chromium/WebKit；无横向溢出，文字不侵占关闭按钮，打开与逐项移除保持独立 |
| `npm run session-content` | 正式 App + 独立节点/PTY：内容原地转换、自动保存、预览保持、会话隔离、CLI 同步与持久化、放大/恢复、拥挤时头像与两个 ＋、桌面临时浏览与无空记录、来源按钮与菜单尺寸对齐、无图标浏览标签、共享返回与草稿、手机单甲板与 PTY 位置保留、首次／最近文档恢复、逐级返回、两层标签入口和末尾新建行、临时查看与原地保留、目录滚动、真实触控取消与会话隔离；需先构建 CLI 与 bridge，可用 `CARGO_TARGET_DIR`、`CONTENT_CHECK_DIR` 指定外置盘 |
| `npm run session-cwd` | cd、活动 pane、地点筛选/搜索、工作区归属、旧附栏恢复、默认跟随与主动固定目录 |
| `npm run terminal-colors` | 统一终端外观解析：浅深 ANSI、自动／固定／DIY、保护默认与关闭迁移、跨窗口、重载、CSS 表面同步、预览隔离和标准扩展色表；DIM 完整目标、按格子取色的光标、渲染器回退、缓冲与调色板隔离 |
| `npm run terminal-startup` | 独立节点、真实 PTY 与正式 App：延迟接入超过 250 ms 时命令仍待执行，仅连接 socket 不释放；xterm 初始回放结束后实时应答 OSC 10/11、保留显式背景；创建重试、重开、重载与重复就绪确认只执行一次。先构建 CLI 与 bridge，可用 `CARGO_TARGET_DIR` 指定构建目录；截图与探测结果保存在输出中的临时目录 |
| `npm run avatar-ring` | 正式 FaceMark / TabStrip 的 102 个列表、18／22 标签与 72 大头像状态环：头像和光环 SVG 共用 viewport；macOS 原生 WKWebView 在四个分数位置的像素质心同心检查，保留截图。其它平台仅验 Chrome 几何，不宣称原生通过 |
| `npm run terminal-links-app` | 正式 App 的会话终端链接：绑定可见会话与来源机器，单击在当前 Khor 内容标签打开、Cmd/Ctrl+单击由客户端系统打开；覆盖会话切换、滚动与重新接入后的候选归属。隔离 API/PTY 夹具，真实系统浏览器唤醒另做原生验收 |
| `npm run terminal-drop` | 正式拖放监听：Mac/GTK 逻辑坐标与 Windows 缩放、原生空路径接回内部源机器、dragend/IPC 顺序、取消/离开/新拖清理、DOM/原生去重、保留终端共享分发。真实 Finder 与跨 app 拖动另做原生验收 |
| `npm run native-menu` | 路径导入实际生产 Rust 协议的轻量隔离 Cargo 测试：owner/lease、旧关闭／尺寸／点击、当前候选验证和非法几何；离线、可指定外置临时目录，不链接 Tauri，不纳入默认前端测试 |
| `npm run native-menu-ui` | 正式候选组件与可信快照：共享行样式、SVG／资源边界、限高内部滚动、lease 更新、迟到回执、选择、关闭和监听清理；原生 API 测试边界不代表真实平台叠层已通过 |
| `npm run appearance` | 真实终端与设置的预设、DIY、JSON、跨窗口同步；缓冲/滚动/PTY 不重建；背景只合成一次；能力与输入边界 |
| `npm run scroll-target` | 真 xterm 的内层 mouse 能力、分页累计/反向/停歇、触摸与滚轮不重复输入；连续输出期间每次手势只刷新一次 tmux |

`terminal-drop` 以锁定 Wry 0.55.1 / Tauri runtime 2.11.4 的实际事件形状驱动正式监听；它不等于操作系统拖动验收。另用私有节点的正式 App 前端实际鼠标从 session 工作区拖文件到终端、检查一次 `term_drop`；Finder 的原生路径、跨 app 拖出和 Windows/Linux 真实缩放仍需原生验收。内部来源只属于当前拖放：原生 `Enter` 已确认后，`dragend` 保留 500 ms 的 IPC 尾期，只有原生 `Drop` 能提交；取消、离开、新拖或超时均清理。若整段原生 `Enter` 都晚于 `dragend` 才到，则安全忽略，不能猜一个旧来源去粘贴。

可选实际 Codex 验收：`python3 apps/gui/scripts/check-codex-paging.py`。
依赖本机 Codex 与 tmux，用临时 home、虚构历史和不可达模型端点；不发送输入，
验证分页到顶到底及草稿保留。它不属于默认门。
加 `--codex <真实 Codex 路径> --mouse`，fixture 在启动 Codex 前开启独立
tmux 的鼠标，验证真实 Codex 逐行滚动及反向回到底部（草稿保留），而不只验证 PageUp/PageDown。
真实手机还要验：慢拖、快甩惯性、方向反转、输出中拖动，以及从 khor 新建
shell → 连接已存在的 tmux server → 启动 Codex 的完整流程。
`cargo test -p khor-cli --test codex_launch` 覆盖 tmux 丢环境标记的真实 PTY 启动。

`python3 apps/gui/scripts/check-codex-selection.py` 则通过真实 CLI 导入隔离 tmux
中的默认 shared-daemon Codex，验证同一行在 resume → `/new` → resume 后保持
普通 shell 形态。加 `--native-title` 显式设置 fixture 的标题配置，
另验原生标题随当前线程改变、撤销／重启用配置后同一客户端正确绑定，以及回退为
shell 后同一导入 ID 仍能重新接上 tmux 终端。只发送本地 slash 命令，不提交模型输入；预览归属由 Rust
回归验证。两项实机验收已在 macOS、Codex 0.162.1 通过；Linux/Windows 未实机复验。

**这一节的标题从 2026-08-27 傍晚起改了口,而改口的理由本身值一条判据。**
上一版叫「两道守门,各守半边」,底下就列了 `type` 和 `face` 两条。那不是
省略,是**这份文档在造假绿**:照它办事的人跑完两条,会理直气壮地在提交
信息里写「守门都绿」——**而我当天就是这么写的**,`check-px` / `check-icons`
/ `tsc` 一条都没跑,是别的车道跑自查时替我撞出来的。**「文档说有两道」和
「`package.json` 里有几个」是两件事,我拿前者当了后者。**

**所以这一节只写判据,能跑的那份清单以 `package.json` 为准。** 两者一旦
分叉,分叉本身就是下一个人漏跑的原因——而下面这张表也会过期,**出处是
`npm run`,不是这张表**:

| 怎么跑 | 是什么 | 拿 cargo 锁吗 |
|---|---|---|
| `npm run cm-measure -- <模式> <参数>` | CodeMirror 的提交页、截图与大文件性能测量工具；模式见脚本头，不属于默认回归 | 不拿 |
| `npm run indent` | 编辑器缩进与语法配置的静态检查 | 不拿 |
| `npm run revert` | 撤销／重做与修订视图的静态检查 | 不拿 |
| `npm run connectivity` | `check-connectivity.mjs`：真实地图/矩阵/机器详情，5 机夹具，宽屏与 390/375 窄屏；方向切换、失联来源旧路、不通字样、relay 单线头像、矩阵选择与反向、详情浮层与完整日志（不碰真实 store） | 不拿 |
| `npm run file-face` | 文件各入口默认源码、手动预览、路径/历史版本切换重置、附件只读源码，1200/390 宽度；`.ipynb` 在文件页、git 历史、附件查看器、裸视图默认预览，md → ipynb → md 不被带走；最长行过 64 KB 的文件源码面不换行、普通文件换行（2026-10-20 nb-view，两条旧代码上都红）。打开「…」前等上一个菜单退场（686fb853 上「预览」挪进「…」后，菜单退场时按到正在脱离的项，门本身就红）。**2026-10-21 公式预览滚动**（lane preview-scroll）：自造的公式密集稿（12 节，每节 12 行行内公式、一块宽块级公式、宽表格、宽代码块），挂在生产 `ContentPosition` 里、壳的状态每存一次就整页重画（与 App 同形）。① 指针停在表格格子、代码块、块级公式上滚轮 3 × 200，预览须走 ≥ 300（旧 CSS 0）；② 40 步滚轮走过全文，挂着的文件页至多提交 6 次、存位置的结果等于停下的位置（旧 41 次、40 次存）；③ `speakLang` 同值重复调用不改 `<html lang>`（旧每次都写）。三条各自在只回退对应源文件时红过。 | 不拿 |
| `npm run editor-history-native -- --out <外置盘目录>` | macOS 的真实 AppKit / WKWebView 调用生产 Rust `native_edit.rs` 与嵌入脚本，原生 undo 控制组不改变 CodeMirror；新菜单撤销／重做、实际 ⌘Z／⇧⌘Z 只执行一次，普通 HTML 输入、原生输入及嵌套网页保持各自原生撤销，迟到的回退不作用于新焦点。私有配置、仅向测试 PID 发键；Tauri 外层窗口选择编译检查，探针只替换外层调度。详见 `scripts/editor-history-probe/README.md`。 | 不拿 |
| `npm run editor-history` | 真实 FilePage / CodeEditor 的 ⌘Z、⇧⌘Z：自动保存、源码／预览往返、同一打开标签重新挂载后保留撤销和重做；关闭后重开、路径或机器不同、外部文字不同不恢复旧历史。默认可见 Chrome；`EDITOR_HISTORY_WEBKIT=1` 另跑可见 WebKit。主工作区实际标签切换另由 `FACE_ONLY=save npm run face` 覆盖。 | 不拿 |
| `npm run caret` | `check-caret.mjs`，文件编辑器的光标照 VS Code 默认的 line 光标（2026-10-16）：① 截图里画出来的那一竖宽 `--caret-w`（2）、在字形结束处、画在光标元素自己的盒子里——行末用点击、方向键、End、打字、退格、回车走一遍，带 blame 水印和不带各一遍，WebKit 与系统 Chrome；② 一次闪烁 1000 ms（亮 500、灭 500），按键重新从亮开始，按键间隔 200 ms 时一直亮，停手 750 ms 后是灭的；③ 点行末的 commit 水印等于点行末空白：光标到行末，下一个键落在那里；④ 光标在同一个 commit 的两行之间移动，水印不越出文字栏右沿；⑤ 画出来的那一竖上沿等于所在行（折行时是所在视觉行）的行顶、下沿等于行底（±0.5），行高是在编辑器处解析出的 `--text-mono--line-height`——①的每个行末，加空行、行首、中文行的行首和中间、折行的每一视觉行（Home、End、↓）、它之后回车开的空行，×1、`--ui-scale` 23/17、文件字号 ×1.15 与 ×1.5，带水印和不带（10-16 负责人定照 VS Code 等于行高）。改前先红：① 画出来 1 宽；② 1200 ms；③ 光标留在第 3 列，WebKit 里下一个键整个丢了（DOM 选区落进水印的字里），Chrome 里落在第 3 列；④ 沿用上一行量的宽度，越出文字栏右沿 8.6–80.9；⑤ 是汉字墨迹的高，行高 20 上 WebKit 画 12、Chrome 11.5，27 上 16 / 15.5，23 上 13，30 上 17 / 17.5（248 处全红），改后两个引擎都正好是行框。「行末光标偶发消失」在①的扫行里改前改后都没量到 | 不拿 |
| `npm run merge-face` | `check-merge-face.mjs`，工作区合并里每一处的「保留 / 放弃」按钮的**面**（2026-10-14）：两个主题下按钮自己的底色 alpha 是 1 且等于 `--popover`、被删的代码确实压在按钮下面（否则前一条是空的）、按钮内部画出来覆盖最多的那个像素就是面本身（底色半透时它会是底下那行代码的颜色）、标签的墨在面上仍 ≥ 4.5。改前先红：`--fill-strong` 是 0.1 / 0.15 的半透明灰，实测按钮内部覆盖最多的颜色是 `[200, 151, 148]`——红线代码透过来了 | 不拿 |
| `npm run console` | `check-console.mjs`，真实 Composer 的斜杠、机器与路径补全、命令幂等重试、结构化记录更新与会话跳转；已读仅覆盖前台且在底部实际渲染的消息 id 与版本快照，同毫秒后来消息不被误清，历史、后台和隐藏页保留未读（系统 Chrome，API fixture，不拿 cargo 锁） | 不拿 |
| `npm run test` | `pretest` → `gen` + `check-shim` + `check-px` + `check-icons` + `tsc --noEmit` | **拿**(`pretest` 是两条 `cargo run`) |
| `npm run type` | `check-type.mjs`,静态 | 不拿 |
| `npm run words` | `check-words.mjs`,静态(WORDS-1008:时间的方向只在 `time-ago` / `time-in`、`span` 不出 `words.ts`、延迟一律 `ms`、连不上叫不通、机器列表的筛选和行同一个推导、钱只有一个格式化;也在 `npm test` 里) | 不拿 |
| `npm run face` | `check-face.mjs`,渲染(自起 vite + 系统 Chrome)。`FACE_ONLY=native` 只走第 11 节「像 Mac 的 app」(选字、手、键盘、右键,一分钟);`FACE_ONLY=row` 只走第 12 节「第一行一条中线」(一分钟;2026-09-30 起每一站也量 R0 两行标题的两档行距,名字那一行 18、第二行 14);`FACE_ONLY=filter` 只走「机器、工作区两栏能筛」(一分钟,2026-09-29);`FACE_ONLY=phone` 只走第 18 节「手机不托管」(电脑看手机、本机是手机两臂,两三分钟,2026-10-02,docs/IOS.md);`FACE_ONLY=scan` 只走第 19 节「加入网络的扫码」(没有扫码器、有扫码器两臂,一分钟,2026-10-02,docs/IOS.md 第三步之二);`FACE_ONLY=bar` 只走第 20 节「窄档的会话页」(内容在上、标签与操作在下,鼠标与手指、窄与宽四种,附件键的字节、手指拖动的滚轮报告,一分钟,2026-10-02,docs/IOS.md 第三步 A;bar x(item 62 / 72):390×844 带 34 的指示条、375×667 没有，手指折起后网格止于胶囊上沿之上、胶囊的中心在最后一行的下沿(去掉滚动跟手的半行位移)和视口底的正中 ±1 px,终端字号 14 和 19 各量一次，胶囊中心按下去落在胶囊上;两个字号下「回到底部」和胶囊之间的空都等于抬之前的那段 ±1 px(ux-q,旧代码上先红：8 / 4 / 10.5 / 3.5 对 11 / 11 / 16 / 16));bar y(item 73):键盘起着(开发版的 `__khorKeyboard`)时 CDP 的手指长按再拖，焦点还在终端、格子里是「select me here\nsecond」、两个把手；视口高 120 时网格不重排、选区还在；菜单的「拷贝」(`__khorEditMenu("copy")`)写进剪贴板的是格子里的字、选区结束，压着的重排随后跑;键盘收着时 item 54 照旧：静止时焦点放开，长按不出 khor 自己的选区;bar z(item 74):自动模式下屏幕上没有光标(`?25l`)时，点一下屏幕：键盘收着就升、起着就落；程序要了鼠标时它照样收到这一下(SGR 报告),键盘也照样升;光标显示时点输入区以外、键盘收着，什么都不动(旧代码上红：起着时点一下没落);`FACE_ONLY=store` 只走「存储」(STORE-BRIEF 第一阶段:宽、窄两档的页,换机器,删除那一问,改位置与恢复默认,附栏更多里的位子,两三分钟,2026-10-07);`FACE_ONLY=mchat` 只走「对话里的文件直接传」(STORE-BRIEF 第二阶段:留言的文件卡片每一步、×、落地的路径、重试、「存到」与更改…、智能体对话的「存到」和告诉智能体的落地路径,一分钟,2026-10-08);`FACE_ONLY=bcast` 只走「广播」(STORE-BRIEF 第三阶段:那一行的种类、空白脸、第二行和词,打开后的名字、没有「存到」,邀约卡片的每一步与接收、重试、×,发端的 n/m,说话与上传都对着 `wide/all`,一分钟,2026-10-08);`FACE_ONLY=save` 只走「文件自己保存」(save-a:停手一秒的那一次写、路上只有一次写、存了能撤销、离开就写、✓ 说已保存、盘上被改了停下问、写不出去留着改动自己再试、关标签时能写就写不能写才问,路由后面是守 `write_whole` 规矩的假盘,一分钟,2026-10-08);`FACE_ONLY=notice` 只走「药丸上的通知」(NOTICE-BRIEF:手机的重新连接、长出来的起点框与左缘、一件一行、遮罩的误触、立即重试、失败的传入与件数和详情、减弱动态、宽窗的板与标签回到自己,一分钟,2026-10-09);`FACE_ONLY=afix` 只走「审查的四处 bug」(长词在框里折、诊断页的事实行、灰掉的行的字、ErrorBoundary,afix-a,一两分钟,2026-10-08);`FACE_ONLY=quota` 只走「额度页的三档两主题」(UX-53:1280 / 390 / 375 宽、亮暗两主题、两部手机用手指——列表每行的仪表盘同一个 x、和两行字一样高、钱包和读不到的行没有仪表盘,账户页每一行不折、bar ≥ 36、不越过右边线、手机没有表盘,中位线的墨和对比,model 的颜色,手机的表三列不截,三四分钟,ux-q3,2026-10-08);`FACE_ONLY=import` 只走「导入是一次搜索」(imp-a:打开时焦点在框里、只列连得上的机器的、最新的在前，打字当场筛标题 / 目录 / 机器 / 正在跑的命令、没有匹配时一句「没有匹配项」且列表不变高，机器标签「全部」默认按下、不通的机器标着且不在「全部」里、两枚是「或」，命令只画在终端行，点一行只导入那一个并关掉面板，一个也没有时一句话、没有标签和注，宽窄两档、两种主题，一分钟,2026-10-09);`FACE_ONLY=iphone` 只走第 21 节「真 iPhone 报的三处界面」(窄档回到列表没有选中行、会话行不写来自哪台机器、状态栏与主屏指示条下面的两条带子是 app 自己的底——四种手机 / app 主题组合,一分钟,2026-10-02 fix 车道,docs/IOS.md「真机报的五处」);`FACE_ONLY=term` 只走第 15 节「终端的键」(拼音下的符号 a–d、粘贴 e–h(item 55),以及拖文件进终端 i–v(item 60):开着两个终端、一个藏在同一个框里时一次放下只给露着的那个 `term_drop`(旧代码上红),框外放下不算，放的时候药丸的线按 `term_drop_progress` 填到那一格、完了就没，被拒时那句话写在终端角上，从清单里拖出来的行带着它的机器;OS 的拖放走开发版的 `khor:window-drop`(`src/lib/window-drop.ts`),真拖放在真 app 清单里;手机上的 📎 文件面板 vi 起(item 60 第 3 部分):机器单里会话所在的机器排第一、标着，不托管的机器(手机)不列;vi 还量键行右端(item 72):「…」是横滑区的最后一个，摇杆单独钉在最右，它的标记 26×26(`--key-pad-glyph`);vii 在机器的清单里点一个文件就是这个终端的一次 `term_drop`,带着路径和那台机器(本机是 null);viii 照片的隐藏 input 收到一个文件：先 `term_drop_stage` 一次(名字和字节数),再从本机 `term_drop` 暂存的路径，药丸的线立着；超过 200 MB 的在终端角上说、什么都不暂存;粘贴图片 ix–xi(item 60 第 4 部分):剪贴板里只有图片时 ⌘V 先 `term_drop_stage` 一次(名字是 `paste-<时间>.png`),再从本机 `term_drop` 暂存的路径、不打字;图片和文字一起时只贴文字、什么都不暂存;右键菜单的粘贴读到图片(`navigator.clipboard.read` 打桩)也走同一条路;xii(item 60 第 5 部分)文件面板里文件行的菜单(长按，这里用右键):shell 的当前目录已知时有「放到终端」和「放到当前目录」,后者是一次带 `into` 那个目录的 `term_drop`;目录不知道时只有「放到终端」;文件正在传入时的药丸(item 71):iii 里 Mac 的标签脸位是上传标记(`data-icon="upload"`)、名字去了扩展名、↻ 那个座位是 ×;xiii 手机甲板上一个长名字的文件传入时，脸位是上传标记、标题是去了扩展名的名字从中间对半截断、第三个座位是 ×(`data-term-drop-stop`),按 × 问一次 `term_drop_cancel`,药丸立刻回到会话自己的名字和 ↻,`term_drop` 随后答「已取消」时角上不说话、什么都没打;xiv 暂存途中按 ×:正在上传的那一个传完，不再暂存、不 `term_drop`,已经暂存的交给 `term_drop_cancel` 删掉(在 11cbac58 草稿上红：三个都暂存了、取消不带暂存的路径)) | 不拿 |
| `npm run read` | `check-read.mjs`,对话是不是还读得下去:行长、正文档位、行高、正文墨的对比,两个主题两个姿势两张对话脸(自起 vite + 系统 Chrome) | 不拿 |
| `npm run md` | `check-md.mjs`，Markdown 渲染（会话与文件预览同一套，lane md-render，2026-10-19）：会话里原始 HTML 是字（`<script>`、`onerror`、`<iframe>`、`javascript:` 都不成元素、不留属性）；文件预览走 GitHub 白名单（同样的攻击不剩，`<details>` `<kbd>` `<sup>` `<p align>` 和文件旁边的图片成元素，https 图片成带地址的 img，http 图片不成、`srcset` 不留）；会话里 `$5 和 $10` 不成公式、`3~5` 不划线，`$$…$$` 与 `\(…\)` 成公式，文件里 `$…$` 成公式；会话里单个 `$` 按 pandoc 规则（价格、区间、`\$`、行内代码、4 空格缩进代码是字，`$x^2$` 等是公式，逐字流入不出错；只开 singleDollarTextMath 时先红 3 条）；已收尾的块不重画（给 5 万字的回复再追加一句只重画 ≤ 2 块，逐块流入总共 ≤ 块数 × 2 + 片数）；边长边切和整段切处处一致；半截 `**` `` ` `` `](` `*` 不露记号；未收尾的代码块不上色、mermaid 不画，收尾后上色、画出的图没有脚本和 `on*`，`layout: elk` 的图显示源码；提示块、标题锚点（点了能跳）、脚注、源码行号、表格对齐、有序列表起始号、任务框都到 DOM。改前先红：在 85080607 的渲染器上 21 条红（自起 vite + Playwright WebKit，`PLAYWRIGHT_BROWSERS_PATH` 不指向 WebKit 时用系统 Chrome） | 不拿 |
| `npm run nb` | `check-nb.mjs`，`.ipynb` 的只读预览（lane nb-view，2026-10-19，`components/Notebook`）：每个输出按 nbconvert 的顺序只画一种（HTML 先于文字、图片先于文字、只有脚本才能画的输出用它的图片或文字备份）；`text/html` 输出里没有 `script` `iframe` `style` `form` `object`、没有 `on*`、没有 `javascript:`、没有带网络地址的图、`<style>` 的规则不留成字、页面不向网络发任何请求、攻击想设的全局变量没被设，表格和内联的 `data:` 图在；SVG 输出是 `data:` 的 `<img>`、页面里没有 `<svg>`；Plotly 有 png 用 png、没有就文字加一句、widget 文字加一句、bokeh 只有一句（共三句）；traceback 的 ANSI 颜色在浅色 / 深色 / 深色 app 的浅底 / 浅色 app 的深底四种下分别是 latte / mocha 的红、粗体、xterm 208、RGB 原样，`\r` 只留最后一态；markdown 单元格的 `attachment:` 图、KaTeX、`<script>` 不成元素；代码单元格有 Shiki 颜色和 `[n]`；nbformat 3 与坏 JSON 各一句；390 宽页面不横向撑开、宽输出在自己框里滚；300 个单元格打开时只画屏幕附近、滚到底最后一个画出（耗时打印不判）。先红：把 HTML 输出的清洗换回文件面 schema、去掉脚本输出跳过 HTML、对调 ANSI 的明暗，15 条红（自起 vite + Playwright WebKit） | 不拿 |
| `npm run day` | `check-day.mjs`,会话那条「一天」真的上没上屏,以及它作为控件的样子(2026-09-29 ⑥:胶囊与 2 px 的空、一格不窄于一颗点加它的空、指着的读数与按开的浮层说同一段、手指点得开、一个 Tab 停点、热区不越出自己那一行,宽窄两档)。**同日 ⓪:默认收着**——新的浏览器里没有这一行也不留位;前标签的提示(查看 / 收起 / 没有记录)与 `aria-expanded`;按脸、按名字、⏎ / Space 开合;每一帧采样确认双击名字只改名、带不动;重载后记得;没有记录的一天(把 fixture 的 `tui/quiet` 在线上改成全「未查看」和没有这一项两种)不画、按了也不落;扣住 `day_strips` 时是骨架,和真带同一行同一高;窄档点底栏里前面那枚标签开合(2026-10-02 起;以前是点窄档头里的脸和名字);**落下来浮在会话上**——会话的上沿和高度一个像素不变,这一行上胶囊以外的一点落到会话(同日傍晚,旧代码上红)。其余各节都在按开之后读(自起 vite + bridge + 自备一天的数据) | 不拿(但**要求先构建**:`cargo build -p khor-gui-core --bin bridge -p khor-node --example day_fixture`) |
| `npm run acp` | `check-acp.mjs`,ACP 那一面有没有真的到屏幕上。两批:**协议里带状态的帧**(`tool_call_update` 折进对应那一行、三个状态三种看得出的墨、失败穿 `失败` 自己那支、关掉动效之后事实还在);**新会话(UX-45 起是新标签页的页面)里的注册表与历史对话**(「还没问过 / 它答不了 / 它说它没有 / 它列出来了」是四句不同的话且两两不同、坐着两个轮询周期一次 `agent_ask` 都不许发出去而按一下正好一次、发二进制的那些不长「接进来」、「接进来」和「点开一段」真的把 id 送上了线)(自起 vite + 系统 Chrome) | 不拿 |
| `npm run fast` | `check-fast.mjs`,「快」那三行(`30-behavior.md`):bridge 下挂一块 `statfs` 要 10 秒的**假**卷(`BRIDGE_SLOW_VOLUME_MS`,不碰真盘),机器页 1 秒内列出这台机器、1 秒内出带读数的卡片;离开再回来,**第一帧**就有卡片、读数和进程行(自起 vite + bridge + 系统 Chrome) | 不拿(但**要求先构建**:`cargo build -p khor-gui-core --bin bridge`) |
| `npm run rail` | `check-rail.mjs`,导轨的几何与图标 | 不拿 |
| `npm run native` | `check-native.mjs`,**AppKit 画的东西**:在临时 `KHOR_HOME`(不碰负责人的 store)里起**构建好的** app,用 `khor config set theme` 切深 / 浅 / 跟系统再把窗口切回前台,每一步截窗口量两件事——三颗窗口按钮左缘在 `traffic::X`、中心在第一行中心;左块的材质与板的深浅跟着主题。只在 macOS;不动鼠标,但会把窗口提到前台几秒(2026-09-27 左块变白、按钮跑位之后加的)。**2026-09-28 起多一段键盘**(`NATIVE_ONLY=keys` 单跑、`=theme` 只跑上面那段):按 pid 读菜单栏(五个菜单、编辑菜单那六项、每项写着的快捷键)、用 AXShowMenu 问右键(页面与 R0 标题 0 个菜单,搜索框 1 个)、**按键只投给临时 app 的 pid**(⌘5、⌘N 两下、⌃⇥、⇧⌘[、⌘W、⌘1、没有标签时的 ⌘W),数临时 store 的 `.khor/tabs.json`——一次按键跑两次藏不住;再从菜单栏点一次「新标签页」,正好多一个。同一段还读**菜单栏的名字与语言**:app 菜单的粗体标题是「khor」(不是进程名 khor-gui),编辑、窗口的每一项——AppKit 自己加的那些也算——中文里没有拉丁字母;末了以 `lang en` 重起一次再读,不许有汉字(只读、不按键、不提到前台;在中文桌面上守住「跟 khor 的语言,不只跟系统」)。2026-09-28 旧代码上红过:「khor-gui」、编辑 3 项与窗口 8 项英文。⚠️ 读菜单**不用 System Events**:它按进程名找进程,本机每个 khor-gui 都叫 khor-gui,第一版读到的是负责人自己那个 app 的菜单 | 不拿(但**要求先构建**:`npm run build` 再 `cargo build --profile local -p khor-gui -p khor-cli`) |
| `npm run mobile` | `check-mobile.mjs`,**app 还编得过 iOS**:`cargo check --target aarch64-apple-ios -p khor-gui`,外加 `run` 还带着 `tauri::mobile_entry_point`(没有它库照样链接,手机上的 app 起来什么也不跑)。桌面构建看不见另一半:`desktop` 是 tauri-build 在桌面上设的,`#[cfg(not(desktop))]` 那一半从没被编过——2026-10-02 量到它已经烂了,四个只在桌面的命令照样注册、`run` 照样调只在桌面存在的 `menu`,九个错(旧代码上红,docs/IOS.md)。只在 macOS;要 `rustup target add aarch64-apple-ios` 和构建好的 `dist`;第一次把所有依赖为 iOS 编一遍(几分钟)。**2026-10-02 起多两条静态的**(fix 车道,旧代码上红):④ 同步的 `#[tauri::command]` 都在 `QUICK` 名单上(只碰内存、本机一个文件或 AppKit),会等的(网络、远端机器、进程起来、冷读盘)一律 `async` 经 `off_main`——tauri 把同步命令放在主线程上跑,`term_open` 在那里等一台掉线的机器,整个 app 就停着;名单两个方向都红;⑤ `set_window_theme` 有 iOS 那一半、设 `overrideUserInterfaceStyle`(状态栏的墨跟 app 的主题) | **拿** |
| `npm run palette` | `check-palette.mjs`,两个主题下的可读性；`PALETTE_ONLY=rows` 只测会话行的可读性、状态与头像未读角标，跳过主操作、终端和头像像素扫描 | 不拿 |
| `npm run tabs` | `check-tabs.mjs`,浏览外壳的契约面 + 标签,**真连**(两个 home 走真 UDP) | 不拿 |
| `npm run smoke` | `smoke.mjs`,整条验收,**真连**(三个 home) | 不拿 |
| `npm run web-face` | `web-face.mjs`,浏览器脸,**真连**(真的 `khor serve`) | 不拿 |
| `npm run windows-installed` | `check-windows-installed.mjs`，由 Windows MSI 安装验证传入 WebView2 调试端口及测试会话，检查会话、工作区、浏览器与窗口控件 | 拿 |
| `npm run gates` | `check-gates.mjs`,守门自己够不够得着、写没写下来 | 不拿 |
| `npm run bytes` | `check-bytes.mjs`,源码里有没有**字面**控制字符(写成转义的不算) | 不拿 |
| `npm run boot` | `check-boot.mjs`,第一帧的五个颜色和窗口的两块底是不是都来自 `--background` / `--card`——白屏一闪是主题还没到就画了 | 不拿 |
| `npm run shim` | `check-shim.mjs`,借网页面里那两个漏真实 IP 的 API 还在不在(静态:把注入脚本放进一个 `vm` 里跑) | 不拿 |
| `npm run wk` | `check-wk.mjs`,同一段注入脚本在**真 WebKit** 里到得了哪几个 realm(起一个 `WKWebView`,同一页加载两遍、一遍不带 shim)。**macOS 专有**,要 `swift` 和一个窗口服务器;别的平台上它说一句「这儿量不到」就停,不算通过 | 不拿 |
| `npm run replies` | `check-replies.mjs`,终端对查询的应答(DA、OSC 颜色、DECRQSS、`CSI ? u`……)和按键、粘贴、鼠标报告分得开(`src/lib/term-replies.ts`;重放时只静音应答,一个键也不吞)。静态,也在 `npm run test` 里 | 不拿 |
| `npm run attachments` | `check-attachments-model.mjs`，生产附件选择和暂存逻辑：跨来源父子包含、Windows 路径、目录层次与空目录、暂存归属、取消；正式界面另跑 `FACE_ONLY=term npm run face`（读取不发送、只读原文、多机器选择、目的地、目录上传、取消和失败重试），甲板与键行回归 `FACE_ONLY=bar npm run face` | 不拿 |
| `npm run keys` | `check-keys.mjs`,程序(或替它的 tmux)要了扩展键之后，带修饰的键发什么(`src/lib/term-kitty.ts`,item 39):什么都没要时交给 xterm，只有 ⇧Enter 发 `ESC CR`(item 59,即 Meta+Enter);xterm 的 modifyOtherKeys(`CSI > 4 ; 2 m`,tmux 对带 `extkeys` 的外层终端要的就是它)下 ⇧Enter 发 `CSI 27 ; 2 ; 13 ~`,⌃/⌥ 组合同理，第 1 级不动有自己控制字符的组合,`CSI > 4 m` 和 RIS 关掉;kitty 标志(`CSI > 1 u`)在时 kitty 优先发 `CSI 13 ; 2 u`。按键条的「换行」键(⇧⏎,item 40)在每种状态下发的都和 ⇧Enter 一样，并且按住会连发。⌃ 和 ⌥(item 69):按一下等一个键，连按两下锁住、之后每个键都带它，再按一下松开，第二下来晚了就是松开、什么都不发。Node 里跑真 xterm,不开浏览器；也在 `npm run test` 里。穿过真 tmux 的那一半是 `cargo test -p khor-node --test tmux_extkeys` | 不拿 |
| `npm run dial` | `check-dial.mjs`,我的 khor 表盘的算法(`src/lib/dial.ts`、`src/lib/latency.ts`,UX-26):每毫秒落在哪个半径(0 在内圈、30 和 120 是两个圈、≥300 和不通在外圈,对数刻度、单调)、名字按角度落在脸的哪一侧(背着圆心,正侧方落到脸下)、路从第一张脸边外 3 到第二张脸边内 3、四档延迟(30 / 120 的边、四支墨是四个 token)、按名字均匀排开且记住的角度保留、两台机器之间认什么路(本机的线两头同读、别的机器读它们写的、老机器没写是未知不是不通)。Node 里跑,不开浏览器;也在 `npm run test` 里 | 不拿 |
| `npm run tokens` | `check-tokens.mjs`,token 数的缩写(`src/lib/tokens.ts`,UX-50,负责人 2026-10-08):千进位,K / M / B,哪种语言都一样——不用字节的 G,中文也不换成万 / 亿;用量半页(轴、合计、表、悬停)和输入框的上下文读数都从这一个函数走,不许各自再写一个。Node 里跑;也在 `npm run test` 里 | 不拿 |
| `npm run tap` | `check-tap.mjs`,自动模式下点哪里会弹键盘(`src/lib/term-marks.ts` `inInput`,item 43),Node 里跑真 xterm 的缓冲区:Claude Code 的输入框(`─` 上下沿夹着 `>` 那行)算框加上下各两行,再多不算——框下面空着也不算到屏底;光标裸露一行时算那行加上下各一行;没标记的 shell 在提示符上时算那行、上一行和下面的空白(item 28 的裁定);tmux 状态行在最后一行不碍事;点一下要键盘做什么(`src/lib/term-tap.ts` `tapAsks`,item 49):自动模式点输入区弹、点别处收,屏幕模式哪里都弹从不收,按钮模式不管;屏幕上没有光标时自动模式是「收着就升、起着就落」(item 74),光标的显隐按 xterm 解析到的 DECTCEM 读(`watchesCursor`),RIS、DECSTR 之后算显示 | 不拿 |
| `npm run snapshot` | `check-snapshot.mjs`,主机留的屏幕快照(`crates/node/src/host.rs` `Model::snapshot`,item 46,`khor-host/3`)喂给真 xterm 之后,和把原始字节喂给另一个 xterm 一模一样:每行文字、每格颜色与属性、每格的 OSC 8 链接(item 66)、折行标记、光标、主屏/备用屏、鼠标与粘贴模式;素材在 `scripts/fixtures/snapshot/`(`<名>.raw` 程序的字节,`<名>.snap` 主机的快照,由 `cargo test -p khor-node --lib writes_snapshot_fixtures -- --ignored` 写出) | 不拿 |
| `npm run peek` | `check-peek.mjs`,一块输出算不算「数据」(`src/lib/term-peek.ts`,roadmap 3.4):真的表格、JSON 读成数据,真的普通输出读成文字。静态,也在 `npm run test` 里 | 不拿 |
| `npm run atlas` | `check-atlas.mjs`,xterm WebGL 的字形图集(item 24):先证明探针看得见故障(不带模块时一个终端清图集会改掉另一个的画面),再量一个终端清图集不动邻居、晚到的字体画出来的 CJK 和新开的终端一致、丢了 WebGL 上下文立刻换 DOM 渲染、回来画得一样(真 xterm,系统 Chrome 带 WebGL) | 不拿 |
| `npm run links` | `check-links.mjs`,终端输出里的路径和网址(`src/lib/term-links.ts`,item 53 补充):网格折行的路径从任一行都是一个链接、行号列号还在;折行的网址点第二行也是整个网址;任何文字的名字(`报告/图.png`)和带空格的引号名字都算路径;机器上没有的不算(真 xterm,node;`npm test` 里有) | 不拿 |
| `npm run select` | `check-select.mjs`,手机上的选字是 iOS 自己的(`src/lib/term-select.ts`,item 54):盖在网格上的透明文字层，三种字号、带中文宽字和折行，每个格子的左、上、宽都和 xterm 画的格子差不到半像素，缩放重排后也一样;菜单的「拷贝」取格子里的字(折行接成一行、行尾空白去掉),不取层的行;键盘收着时终端静止不拿焦点(WebKit 在手指落下时就决定长按是选字还是进输入框),硬件键盘的字和 Enter 照样到终端;选区在时 Esc 结束且不发、打字结束且发;键盘起着时选字不放焦点、键盘不落(item 73):按住 400 ms 在 xterm 的格子里选中手下的词、两个把手，接着拖就延长，拖尾把手改终点，抬手把格子里的字和菜单的位置告诉面板，点选区再出菜单，点选区外或 Esc 结束，都不动焦点、不发字，双击三击也一样(旧代码上红：按住就放开了焦点);双击取词、三击取折行的整行;块的提示行长按出块菜单、不可选(真 xterm,系统 Chrome;`npm test` 里有) | 不拿 |
| `npm run scroller` | `check-scroller.mjs`,终端历史走页面自己的滚动(`src/lib/term-scroller.ts`,items 29、30、36、49、50、52、61):框像键盘升起那样一步步变矮之后还在底部;Ink 式的 40 行画面以 10 Hz 重画时手指往上拖,抬手前滚动位置只有手指动过,抬手后只放一次;程序拿着鼠标时 300 px 的拖动是 18 格滚轮;收键盘的下滑(`src/lib/term-swipe.ts`,item 49)是任何往下的一划——出了 10 px 死区、竖多于横就收,屏幕高处 20 px 也收,再慢、中途停过也收,只收一次;死区以内、横多于竖、往上、先按住成了选择、键盘没起、从吧台起手的都不收;手指收起卡座(`swipeFolds`,item 50):往下 60 px 收一次,往上 30 px 展开,折返从手指最远处算;太短、横着、先按住、从吧台起手、键盘起着的都不报;每一划写一行给诊断的「终端」行(item 61 a):方向、距离、抬手时的速度、报了什么或被哪条规则挡下、卡座前后的样子,点按不写;一甩就收(`FLICK` 0.2 px/ms,item 61 b):照模拟器实际送来的触摸流(60 Hz,26–93 ms 里 15–30 px)合成的甩动收起卡座、往上甩展开,450 ms 才走 30 px 的慢拖、抬手前停了 150 ms 的、横着的、键盘起着的都不报;「新输出」只数行(`src/lib/term-gain.ts`,item 52):翻在历史里时,原地重画的提示符、缩放后的重画、光标开关、标题、清屏都不算,真的多出三行才算,历史满了在顶上裁行时也算(真 xterm,系统 Chrome) | 不拿 |
| `npm run softdel` | `check-soft-delete.mjs`,iOS 系统键盘的删除键按住会一直删(`src/lib/term-soft-delete.ts`,item 35):把模拟器录下的事件(`scripts/fixtures/ios-delete.json`)重放进真 xterm,按住 40 下发 40 个 DEL、加速到删词发 ⌃W、拼音上屏不变、硬件键盘照旧、占位字符一个也不进终端;不带模块时按住只删一个(旧代码上红);以及 item 37:拼音拼到一半键盘收起(没有 compositionend)时组字被丢掉、一个字母也不进终端、下一个键干净(不带模块时下一个键会带出半截拼音)(系统 Chrome) | 不拿 |

**最后那批「真连」的和上面几道之间有条分界,值得写下来**:有入口的前几道
都是「一台机器上自己跑得起来的」,真连那三道要**真的起网**——所以跑它们
之前先问一句机器上有没有别人在跑。

**墓碑:上一版这里写的是「最后三行没有 `npm run` 入口」。** 那是真的,而且
它比「文档说二」更糟一档:这份文档第四节自己写着「守门在
`scripts/check-tabs.mjs` 第 0 节」,而 `npm run tabs` 答的是
`npm error Missing script: "tabs"`——**一个被文档称作守门、而 `npm run`
起不动的东西,读起来就像它不存在**,连「我漏跑了」的机会都不给。
2026-08-27 傍晚补齐了三个入口,**并且加了 `npm run gates` 来守它**:
下一个人加第十个脚本而不给入口,那道守门会红。

### 跑哪几道:按你动了什么,不按印象

- **动了 `src/` 里任何一行** → `npm run test`(px / icons / tsc)。它是唯一
  一条「不管改了什么都要跑」的,**也是唯一一条要 cargo 锁的**——见下面那个数;
- **动了字号/字重/圆角/间距/热区,或它们的 token** → 加 `npm run type`(静态)
  和 `npm run face`(渲染)。**两条都要**:一条证明没人写字面量,另一条证明
  规则真落到了屏上,少任何一条另一条都只是一半;
- **动了颜色或 `tokens.css` 的调色板** → 加 `npm run palette`;动的是底(`canvas` / `side` / `card` 一张底)、`popover`、`hairline`、`glass` 时再加 `npm run rail`(图标条的字形量在玻璃上)、`npm run read`(对话的墨量在底上)和 `npm run face` 的 4I(真浮层比板高 4、板四周与板同色)——2026-10-02「一张底加灰线」;
- **往源码里写过任何非文本的字符**(分隔符、哨兵、终端序列)→ 加 `npm run bytes`。
  它守的不是「程序里能不能有这个字符」——`lib/model-band` 里那个分隔符运行时
  就是它,写成转义,完全正确。**它守的是这份源码还搜不搜得动**:
  2026-09-08 `UsageHalf.tsx` 里四个字面 NUL 让 `file` 判它是 `data`,而带 `-I`
  的 `grep` 静默跳过整个文件,于是那一晚三条「grep 没找到」的结论全是猜的。
  **「我没找到」和「我没看」是同一个输出**,而这条把它们分开。
- **动了会话那条「一天」(`DayStrip`、`use-day-strips`、`use-day-shown`,标签条的 `again`、`EditableName` 的 `useSinglePress`),或它背后的 `khor_node::day`** → 加 `npm run day`。
- **动了 `cagent`/`codexagent` 往外发的 `SessionUpdate`,或 `ChatView` 那个 fold** → 加 `npm run acp`。
  它守的是**协议的状态有没有到屏幕上**:今天 khor 自己的垫片是唯一的来源,接了注册表里的 agent 之后,
  同样的字段会从线上真的来——那时候「掉在 `default` 分支里」就不是「还没做」,是**收到了然后扔掉**。
  它守的是别的门**结构上看不见**的那一样:那条带子有没有真的画在屏上。
  它立于 2026-08-30——那条带子发出去过一版**一格都没画**,而当时
  `cargo test`、`tsc`、`check-px`、`check-icons` 全绿、`pageerror` 为空。
  没有任何一道门退化了,它们从来就量不到这件事;
- **动了新标签页的页面(`views/NewSessionPage`,原来的新会话对话框)、`khor_gui_core::agents`、或注册表快照** → 也加 `npm run acp`
  (2026-08-31 起它多了第二批)。这一批守的不是「画没画」,是**四种答案有没有被压平**:
  「还没问过」「它答不了」「它说它没有」「它列出来了」在屏幕上必须是四句不同的话,
  而一个空列表会把前三种画成同一个样子——人的下一步却是去问 / 别再问 / 开新的,
  三个方向。**「两两不同」那半才是扛事的那半**:三个分支印同一句话,逐句检查全过。
  它还守着那条最贵的:**问一次要起一个真进程(对真 `@claude-acp` 实测 1.5 秒,
  npm 包没缓存时 5.64 秒),读记下来的同一个答案 0.017 秒**,
  所以坐着两个轮询周期必须一次 `agent_ask` 都发不出去;
- **动了 `apps/gui/core/src/page_shim.js`、`open_page`,或任何一端新建被浏览
  页面的 webview** → 加 `npm run shim`。它守的是**一件不会自己喊的事**:
  借网页面里 `WebTransport` 和 WebAuthn 走的是这台设备自己的网,不是借来
  的那条——**不报错、页面照常用**,唯一看得出来的地方是别人日志里的一个
  地址。所以这道门坏了不会有任何症状。它带一条对照臂(`credentials.get`
  的 `password` 分支必须放行),否则「拒绝一切」和「拒绝那条漏」在另外三条
  上出的是同一片绿。
  **两道门分工不同,都要跑**:`shim` 是静态的,答「规则写对了」;`wk` 起一个
  真 `WKWebView`,答「WebKit 拿这段脚本会怎样」——删得掉吗、进得了哪几个
  realm。后者带一条不带 shim 的对照臂,没有它,「WebTransport 没了」和
  「这个 WebKit 本来就没有」出的是同一片绿。
  **两道都答不了的**:khor 自己那个 page webview 里 WebKit 有没有真把脚本
  交出去。`wk` 建的是它自己的 `WKWebView`,不是 tauri 建的那个;tauri 那条
  路只核到源码级。真答它要起 app,而这仓所有浏览器守门跑的都是网页脸,
  够不着原生子 webview。
- **动了列表的筛选**(`src/lib/list-filter.ts`、`lib/session-filter.ts`、`DevicesList` / `WorkspacesList` / `QuotaLanding` 的轴、`PaneBar` 的筛选菜单、`Omnibox` 的小标签) → `FACE_ONLY=filter npm run face`,再跑一遍整个 `npm run face`(会话那几节和额度的 8a 筛选在走查里,不在这一段);
- **动了额度页**(`views/QuotaLanding`、`views/UsageHalf`、`lib/model-band`、`--model-*` / `--chart-median`) → `FACE_ONLY=quota npm run face`(UX-53 的三档两主题),再跑 `FACE_ONLY=walk npm run face`(走查那一大段,额度原来的几节都在里面)和 `FACE_ONLY=corners`(corners c),节点那一半(`khor_node::usage` 与账本)→ `cargo test -p khor-node --lib usage` + `cargo test -p khor-node --test usage`;
- **动了导轨** → 加 `npm run rail`;
- **动了第一行**(`--pane-head`、`--tab-lip`、`src-tauri/src/traffic.rs`、标签条的签与脚、R0 的标题) → `npm run boot` + `FACE_ONLY=row npm run face`,构建后加 `npm run native`;
- **动了 R0 的第二行或名字旁边的字**(`PageSubtitle` / `PageTitleAside` 的座位、各页写进去的事实) → `FACE_ONLY=row npm run face`(行距与中线),再跑整个 `npm run face`(4l 读工作区那两处的字,额度那一节在 R0 里读套餐与读数年龄);摆放看 `30-behavior` 的真 app 清单;
- **动了会话的形态**(`crates/node/src/live.rs` 的座次与 `seat`、`adaptor::claude::hook` 的 `KHOR_SESSION` 路由) → `cargo test -p khor-node`(三条「形态随进程变」的假进程树测试,docs/SESSION.md),侧边栏怎么跟着变看 `30-behavior` 的真 app 清单;
- **动了主题、窗口外观、`src-tauri` 里的窗口或标题栏** → 构建后加 `npm run native`;
- **动了 `src-tauri/src/lib.rs` 的命令表或 `run`、任何 `#[cfg(desktop)]`、`src-tauri/Cargo.toml`,或 `khor-node` 里按平台分叉的地方** → 加 `npm run mobile`(拿锁);新命令只在桌面有的,旁边给一个 `#[cfg(not(desktop))]` 的另一半;
- **动了「能不能托管」读到的地方**(`DeviceRow.hosts`、`src/lib/here.ts`、读它的入口:新会话、机器页的按钮与进程表、钩子、VS Code、拉过来、导入、安全页的钥匙、设置的打开、锁屏;节点里的 `refuse_unless_hosting` 与 `Discovery` 关死) → `FACE_ONLY=phone npm run face` + `cargo test -p khor-node --lib -- cannot_host refuses_a_session checklist_is` + `cargo test -p khor-node --test no_host`,再加 `npm run mobile`;摆放看 `30-behavior` 的真 app 清单(2026-10-02 那一段);
- **动了加入网络或扫码**(`src/views/JoinMachine.tsx`、`api.ts` 的 `scanTicket`、`styles/pairing.css` 的相机透出区域、`scanner_here`、`src-tauri/capabilities/scan.json`、Info.plist 的相机那句) → `FACE_ONLY=scan npm run face` + `npm run mobile`,再跑整个 `npm run face`;真机扫码看 `30-behavior` 的真 app 清单(2026-10-02 第三步之二);
- **动了前后台**(`khor_node::link` 的 `resume` / `serve_resumable` / `fresh_ears`、`ipc::Op::Rejoin`、`khor_gui_core::rejoin` 与终端、对话的读线程、`src-tauri` 的 `watch_the_front` / `lifecycle_act`、`use-woken`) → `cargo test -p khor-node --test resume` + `cargo test -p khor-gui-core --lib` + `npm run mobile`,动了 ipc 再加 `cargo test -p khor-cli`;模拟器里切后台再回来量一次(docs/IOS.md 第三步之二);
- **动了宽档的标签条或新标签页**(`browse/TabStrip` 与 `MidName`、`browse/Tabs`、`hooks/use-session-tabs` 的 `new-tab:` 与 `become`、`App` 的 `openNewTab` / `leaveNewTab` 与每一条进新建会话的路、`views/NewSessionPage`、`FaceMark` 的文件脸、`--tab-w-even` / `--tab-w-floor` / `--container-tab-*` / `--new-tile`) → `FACE_ONLY=tabs npm run face`(UX-45:等宽与最窄、×、＋ 与新标签页、取消回到原处、路带来的预填、按着关时不动、文件的脸、`MidName`),加 `FACE_ONLY=side`(附栏头的位子条、宽档 side e)和 `FACE_ONLY=phone`(新标签页上的机器与类型);改了页面的注册表加 `npm run acp`;摆放看 `30-behavior` 的真 app 清单(2026-10-07 UX-45 那一段);
- **动了存储**(`views/StorePage`、`DirPicker` 的 `fixed`、`DeviceRow` 的 `receive_*`、`App` 的 `moreStore` 与附栏的 `store` 位子、`khor_node::road` 的 `receive_place` / `follow_receive_dir`、`TransferKind::close`、`khor_node::watch` 的 `unreported`、`IconStore`) → `FACE_ONLY=store npm run face`(宽、窄两档的页、换机器、删除那一问、改位置、附栏的位子、g 只在变了的时候重读、h 下拉刷新),加 `FACE_ONLY=side`(更多菜单、side l 的存储);动了节点再跑 `cargo test -p khor-node --lib -- road:: closing_a_transfer` + `cargo test -p khor-node --test transfer` + `cargo test -p khor-sync --lib receive`;摆放看 `30-behavior` 的真 app 清单(2026-10-07 存储那一段);
- **动了对话里的文件**(`views/MachineChat` 的 `FileChip`、`views/chat-files` 的 `SendInto` / `usePendingFiles`、`ChatView` 的「存到」、`api.ts` 的 `uploadFile` / `chatPut` / `chatPutPaths` / `retryTransfer` / `stopTransfer`、`khor_sync::chat` 的 `into` 与 `Fate`、`khor_node::link` 的 `take_arrived` / `run_take` / `take` / `stop_take`、`khor_gui_core` 的 `into_arg` / `chat_put*` / `deliver_blocking`、CLI 的 `send --into` / `retry`) → `FACE_ONLY=mchat npm run face`;动了节点或记录再跑 `cargo test -p khor-sync --lib chat` + `cargo test -p khor-node --lib` + `cargo test -p khor-node --test transfer` + `cargo test -p khor-cli --test drop_road --test pull_road --test chat_upload` + `cargo test -p khor-gui-core`;smoke 25j(右下角)走的是这条路:往一个还没有的目录发、中断、建目录后 `khor retry`;摆放看 `30-behavior` 的真 app 清单(2026-10-08 那一段);
- **动了广播**(`khor_node::wide`、`khor_sync::chat` 的 `WIDE` / `board_dir` / `set_fate_of` / `home`、`khor_node::link` 的 `known_wide` 与 `with_doc!` 的 `wide/` 那一臂、`take_local` 里广播的那几行、`road::sent_key`、`list::GROUP_KHOR`、`khor_gui_core` 的 `wide_log` / `tell` / `send_path`、`views/MachineChat` 的 `wide`、`BrandIcons` 的 `broadcast`) → `FACE_ONLY=bcast npm run face`;动了节点或记录再跑 `cargo test -p khor-node --test broadcast` + `cargo test -p khor-sync --lib chat` + `cargo test -p khor-node --lib` + `cargo test -p khor-node --test transfer`;动了对话卡片再加 `FACE_ONLY=mchat`;摆放看 `30-behavior` 的真 app 清单(2026-10-08 广播那一段);
- **动了会话的附栏**(`views/SessionSide`、`SessionPlaceSheet`、`SideRecent`、`SideWorkspace`、`components/SideFind`、`BrowseLanding` 的 `bare`、`FilePage` 的 `docked`、`hooks/use-session-side` 的位子与 `keepSidePlace`、`App` 的 `resumeSide`) → `FACE_ONLY=side npm run face`(宽档那一栏;side l 是 UX-47 的「再开回到离开时的地方」)和 `FACE_ONLY=bar npm run face`(手机的面板,bar p),再跑 `npm run day`(⓪ 读「过去24小时」);动了附栏或工作区会话栏的开合与窗口(`App` 的 `sideHold`、`api.ts` 的 `widenWindow` / `giveBackWindow`、`src-tauri/src/room.rs`) → 加 `cargo test -p khor-gui --lib room`,负责人空闲时 `NATIVE_ONLY=room npm run native`;摆放看 `30-behavior` 的真 app 清单(2026-10-07 UX-40 那一段);
- **动了窄档的会话页或触屏的东西**(`components/SessionBar`、`views/TermKeys`、`TabStrip` 的 `at`、`lib/viewport`、`index.html` 的 viewport、`--key-row` / `--safe-*`、`TerminalPane` 的按键与拖动、对话输入框的座位) → `FACE_ONLY=bar npm run face`,再跑整个 `npm run face`(§12 窄档、4J (b)、8b、第十四轮 (e)、列表 (6) 都读窄档的会话页)和 `npm run day`(⓪g 按底栏的标签);动了 `src-tauri` 或 Rust 再加 `npm run mobile`;摆放看 `30-behavior` 的真 app 清单(2026-10-02 第三步 A 那一段),手机上的事只有模拟器或真机看得到;
- **加了、改了 `src-tauri/src/lib.rs` 里的命令,或命令背后会不会等**(网络、远端机器、起进程、冷读盘) → `npm run mobile`(第 4 条读同步命令的普查:会等的写成 `async` 经 `off_main`,不等的加进 `QUICK`);动了 `khor_gui_core::term::term_open` / `chat::chat_open` 的锁或 `landing` → `cargo test -p khor-gui-core --lib`;动了 `host::connect_at` → `cargo test -p khor-node --lib handshake`;卡不卡在模拟器里量(rAF 的空档,docs/IOS.md「真机报的五处」);
- **动了远端怎么够到一行的终端**(`Request::Reach`、`LiveKind::terminal_address`、`Node::attach_tmux` / `session_dir` / `is_hosted` 在不能托管的机器上) → `cargo test -p khor-cli --test far_view`,再加 `cargo test -p khor-node --test no_host`;
- **动了列表的选中(`SideList` 的 `data-selected`、`FileTree` 的打开文件)、会话行的第二行、窄档的安全区(`data-safe-top`、`--safe-*` 落在谁身上)** → `FACE_ONLY=iphone npm run face`,再跑整个 `npm run face`;状态栏的墨(`set_window_theme` 的 iOS 那一半)→ `npm run mobile`,看模拟器截图;
- **动了快捷键(`src/lib/shortcuts.ts`)、菜单栏(`src-tauri/src/menu.rs`)、`[menu]` 的字、选字或光标的规矩** → `FACE_ONLY=native npm run face`,构建后加 `NATIVE_ONLY=keys npm run native`(它按键,只投给临时 app);
- **动了一个时间、延迟、金额或机器连接的说法**(`src/words.ts` 的 `ago` / `agoOf` / `until` / `lasting` / `latency` / `money` / `moneyIn` / `connectionKey` / `downWord`,或 `zh.toml` 里带时间、`ms`、连接状态的句子) → `npm run words`;动了行上的词再跑 `FACE_ONLY=corners`、`FACE_ONLY=entity` 和 `FACE_ONLY=filter`(机器列表的「连接方式」);
- **动了药丸上的通知（`components/PillNotice`、`lib/pill-notices`、`SessionBar` 的甲板、`TabStrip` 的当前标签，或终端 / 对话里出通知的地方）** → `FACE_ONLY=notice npm run face`,再跑 `FACE_ONLY=bar` 和 `FACE_ONLY=term`;
- **动了对话的气泡与正文（`MachineChat` 的 `data-msg-text`、`ChatView` 的 `data-chat-column` 与工具行标题）、「…」页的事实行（`MoreFact`）、列表行的灰（`SideList` 的 `dim`、`MeshNow`）或一处接缝（`components/Fault` 与 `App` / `main.tsx` / `ui/dialog` / `SideHead` 里用它的地方）** → `FACE_ONLY=afix npm run face`;动了 `MoreFact` 再跑整个 `npm run face`(4I 量设置行的右缘和行高);动了 `dim` 再跑 `FACE_ONLY=corners` 和 `FACE_ONLY=entity`;
- **动了任何列表一行的四个角(`SideList` 的 `Corners` 与 `data-corner-keep`、机器 / 会话终端行 / 额度 / 工作区 / 最近 / 浏览器的 `sub` 与 `corners`、`DoingLine`、`DeviceRow.since_ms`、`WorkspaceRow.git`)** → `FACE_ONLY=corners npm run face`(UX-48:每个列表宽窄两档读左下、右上、右下,离线、空闲的 shell、游离 HEAD、普通文件夹;UX-50:机器名后的延迟小一号、`secondary`,左下最多三项(CPU、内存、有显卡是 GPU 否则磁盘)标签 / 值两支墨、`gap-row` 隔开不带「·」,默认列宽三项都在,两种机器各把一行逐 2 px 收窄量出先去第三项、再内存、CPU 不走、不裁一个数;UX-51 的 corners d:工作区的分支在名字后面、次级墨小一号、窄档从中间裁,右上逐个符号的 token 和颜色、五个操作词、无改动／未获取的中性状态、⇡,亮暗两个主题在底和选中行上 ≥ 4.5),再跑 `FACE_ONLY=entity`、`side`、`walk`(4f、4o 读工作区行);动了 `khor_node::git::segment`、`GitSegment` 或三支 `git-remote` / `git-untracked` / `git-stash` → `cargo test -p khor-node --test workspace_facts`(操作词、没有上游的 ⇡)、`cargo test -p khor-node --lib workspace::`(普通文件夹的新建 / 修改)和 `npm run boot`;
- **动了终端行的第二行(`components/DoingLine`、`Doing.last_line`、`commands::Tail`)或活着的 shell 的失败(`live::failed_command`)** → `FACE_ONLY=corners npm run face`(corners b 的八行),`cargo test -p khor-node --lib commands::` 和 `--lib live::tests::a_shell_whose_last_command_failed`;
- **动了终端的历史命令(`views/TermHistory`、`TerminalPane` 的 `__history`、`Doing.pane_unmarked`)** → `FACE_ONLY=term npm run face`(history a、b 两例:人自己的 tmux 前面那格不发命令标记时只有启用标记的那一行和复制,没有列表和搜索;发标记或不知道时照旧搜索,SESS-BRIEF 3,2026-10-07);
- **动了终端的查找条(`lib/term-find`、`TerminalPane` 的 `look` / `toggle`)或会话的铃声标记(`lib/bell-marks`、`components/BellMark`、`Doing.bell_ms`)** → `FACE_ONLY=term npm run face`(term find:区分大小写与正则两个开关、没写完的正则是没有匹配项、按设备记住、开关不抢光标,item 70;term bell:不在屏上的会话响铃后行上有徽标的点,在屏上的没有,第一次看到之前的铃不算,item 67);
- **动了 `src-tauri/Info.plist`、`src/main.rs` 里嵌它那一行、或 `menu::speak_at_launch`** → 构建后 `NATIVE_ONLY=keys npm run native`;往 Info.plist 里加 `CFBundleIdentifier` 之前先读 `30-behavior.md`「菜单栏」——它会把页面的 localStorage 挪到一个空目录;
- **动了 notebook 预览**(`components/Notebook`、`lib/nb/*`、`Markdown` 的 `HtmlFragment` / `attach`、`lib/md/file` 的 `fragmentSchema`、`components/Notebook.css`) → `npm run nb`,动了 `Markdown` 再加 `npm run md`;
- **动了 `src/browse/`** → 加 `npm run tabs`;
- **动了协议、后端、或 `khor serve`** → `npm run smoke` / `npm run web-face`,
  而这两条要起真网,先问一句机器上有没有别人在跑;
- **往 `scripts/` 里加了东西,或改了 `package.json` 的 scripts** →
  `npm run gates`。

**这张表不再只靠人记得。** `npm run gates` 守住两件事:`scripts/` 里每个
`.mjs` 都有入口起得来(或者被一个有入口的 import 到),以及**每个入口都在
这一节里被点过名**——所以加一道守门而不写进这张表,会红。

**它仍然挡不住的**:这一节说的话**是不是真的**。`gates` 认的是
「`npm run face` 这个串出现过」,不是「关于 face 那句描述没过期」;
**一句写反的描述照样过关**。那还是只能靠读。

### 「我这条很轻」在有锁的世界里不是一个量纲

2026-08-27 由 `lane-ui2` 实测那条**最轻的生成命令**(数字从它的输出里抄,
不是我跑的——为了核一个 42 秒的锁再去占一次那把锁,正是这一节要防的事):

```
cargo run -q -p khor-catalog --bin gen_ts
0.06s user  0.04s system  0% cpu  42.246 total
```

**自己只烧 0.10 秒 CPU(0.06 user + 0.04 sys),墙上 42.246 秒——42.1 秒
在等锁和 setup。** 比这仓原来记的那个样本
(`cargo test -p mandala-core --lib landing`,1m36s / 4% CPU)更极端。

**它直接决定上面那条「任何改动都跑 test」怎么读**:`pretest` 是
`npm run gen`,`gen` 是两条 `cargo run`——所以 `npm run test` **每一次都去排
那把锁的队**,而队伍有多长跟你改了多少行毫无关系。要只跑静态那几条又不排队,
就绕开 npm 直接 `node scripts/check-px.mjs`(这也正是本节那次事故之后
我复跑用的走法)。

**判词**:轻的是你的活,贵的是那把锁。**开跑之前先问一句机器上有没有别人在
编译**——你抢不到锁的时候,别人也抢不到。

### 字型那两道各守哪半

上面那张表说的是**有哪些、怎么跑**;这一节往下说的是**各自守什么、挡不住
什么**,而它只讲 `type` 和 `face` 这一对——这份文档管的是设计系统,别的几道
(px / icons / rail / palette / tabs)的判据写在各自那个脚本的头上。

- `npm run type`(`scripts/check-type.mjs`,静态):源码里 token 之外的
  字号/字重/圆角字面量、数字名字重类、tempo 双胞胎漂移 → 红。
  **挡不住**:规则写了但没落到屏上(层叠被盖、字体缺重、purge 误删)。
- `npm run face`(`scripts/check-face.mjs`,渲染):真页面上量——
  token 类逐个 computed 核值,注入几行数据后列表标题必须是 title 重,
  全脸 weight 分布必须含 {400,500,600},opt-in 了 `tabular-nums` 的
  元素必须真的拿到,**整张脸上每一个可点元素**的热区在窄宽两档姿势下都
  不低于 `--touch`(阈值从页面上读回,不在守门里抄第二份),**每一个按下去有
  反应的东西都在 DOM 里说了自己是目标**,以及**一屏够密时必须
  有阅读顺序**:主页那两半各自量,行数过两打的那一半里,占比最大的那个
  字号不许超过 85%、最大字号要比它大 1.25 倍以上。**挡不住**:没 opt-in
  的读数(它只验声明了的),以及注入样本与 SessionRow 形状漂移——那会以
  「行画不出」的红出现,是响的那种漂移。

  最后那条是 2026-08-27 补的,补它的理由值得记:**原来那条「全脸 weight
  分布必须含 {400,500,600}」是真的、也真的会红,但它守的是「这一页上某处
  有层级」,不是「每一屏都有层级」**。于是主页可以摆着 537 个文本节点、
  其中 535 个同一个字号,而守门全绿——用户的原话是「一堆字表达什么不清楚,
  看着费劲」,说的正是它刚刚放行的那一屏。这是这个仓的假绿家族里的一支:
  **断言成立,只是成立在别处。**

  补的时候又栽了一次同样的坑:第一版在整个主页上量,而另一半里一个
  17px 的机器名就把旁边那堵 30 行同号的墙盖过去了,照样绿。所以判据是
  **按半区量**,而且半区是**按结构找**(`> div > div`)不是按名字列——
  按名字列的守门只守得住有人记得写进去的那几块;结构变了它找不到半区,
  会以「探针死了」红出来,不会静静放行。

字型那两道都在出生时证明过会红(静态半:首跑抓到三处存量违规;渲染半:
把 title 调回 400,两条断言当场咬住)。改守门的人要重做这一步——
拆掉不算,要造一个它声称能抓的错(见 memory: 新守门怎么证明它会红)。

### 守门的作用域,必须和它的名字读起来的范围一样大

上面密度那一条记的是「断言成立,只是成立在别处」。**同一个形状 2026-08-27
当天又犯了一次,这一次犯在热区上**:那一节量的是 `[data-rail-item]`
——**六颗按钮**——而它在输出里、在文档里、在人脑子里都叫「热区守门」。
于是搜索框 18 高、每行的置顶 30×30、机器卡三个动词 24 高、日账七行 29 高,
全程绿灯。**断言是真的,它守的是导轨。**

两次犯的是同一个错,所以它是一族不是一次意外。**这一族的认法**:把守门的
名字和它的选择器并排读一遍——「每一屏都有层级」对上的是「这一页某处有
三档」,「整张脸的热区」对上的是「导轨的六颗」。**对不上的那一半,就是它
放行的那一片。**

改法有三条,都是这次撞出来的:

1. **按结构走遍,别按名字列。** 热区那一节现在走导轨能到的每一个落点
   (会话/机器/文件/浏览器/主页/设置,外加详情与机器卡),在两档姿势下量
   **每一个可点元素**;新加一个落点,它自己就进了名单——靠人记得加进
   名单的守门,只守得住加进去的那几个。
2. **例外要写下理由,不许静静过滤。** 热区那一节有四条例外(没排版的、
   `visibility:hidden` 的、被弹窗 `aria-hidden` 挡在后面的、
   `pointer-events:none` 的焦点哨兵),每条都在守门里写着「手指为什么落
   不到这儿」,而且每一站都把例外的条数打出来。**一个安静的过滤器,正是
   作用域缩回一条的走法**——输出里没有任何一句会告诉你有一类控件不再被
   判了。
3. **走不到要说「探针死了」,不许当成「这儿没问题」。** 每一站带一个锚点;
   锚点不在,守门红的是「这一站没画出来——是走法坏了,不是控件坏了」。
   这条当场就救了一次:机器那一站的锚点原本写的是星图,而窄档那一屏只有
   列表没有星图,守门立刻报了 `probe dead: narrow · devices + map never
   drew`,而不是安安静静地把上一屏又量了一遍。**「找不到」和「没有问题」
   长得一模一样,这是这个仓栽过好几次的坑**(`.nav-badge` 改名之后
   `querySelectorAll` 诚实地返回空数组)。

**它挡不住的**:
- **压在别人底下的目标**:够大、但被盖住,量出来照样合格;
- **裸 `<div onClick>`**——它确实不在这一道里,而它现在**在下一道**(见下
  一节)。**上一版这一行写的是「只打印不断言」**,那是一笔挂账,
  2026-08-27 结掉了。

**墓碑:上一版这里还有第三条,「设置弹窗的身子只判得了弹窗的框」。**
那条是真的,而且它按这份文档自己的规矩把洞写进了那一站的名字里——**写下来
仍然是走到门口就报「这家没问题」**。补一个 `face_choices` 替身之后,那一站
从 1 个可点元素涨到 19 个,当场红出五个 30×30 的色板井
(`views/FaceSettings.tsx` 那颗当时还是 `size-ctl-md` 的
`<input type=color>`,**已补到 44,见下面那条判据的最后一行**)。
**「把洞写在名字里」比数出零违规诚实,但它不是终点**:一个诚实的名字挡住的
是误读,挡不住的是那 18 个从来没被判过的控件。

补的时候第二次用上了「锚点选只有那一屏画得出来的东西」那条:锚点选的是
**最后一根轴里的一个选项**(`[data-face-axis="shape"] [data-face-option]`),
不是弹窗的框。把替身的 `shapes` 清空验过——身子照样画出两根轴和五个色板井,
**14 个控件照样量得出零违规**,而守门报的是
`probe dead: narrow · settings never drew`。**「画了一半」和「画好了」在
数字上分不出来,分得出的是锚点选在哪儿。**

### 例外和豁免不是一回事,合到一处就会烂成一张「这些都没问题」

那四条例外说的都是**手指落不到这儿**(没排版、`visibility:hidden`、被弹窗
挡住、`pointer-events:none`)。2026-08-27 傍晚来了第一条**性质相反**的:
分栏拖把 `data-list-seam` 补上 `tabindex` 之后进了热区判断,量出来 8×900
——**手指落得到,它就是不够大,而地板对它是错的判据**。

**这两种东西必须分开放。** 混在一张单子上,它会慢慢被读成一张「这些都没
问题」的名册,而下一个想加第五条例外的人翻开它时,那张单子**已经读起来像
是宽容的**了。所以守门里是两份:`excuse()`(落不到)和 `UNDER_FLOOR`
(落得到、豁免)。后者和上一节的普查同一个棘轮形状:记名、每跑一次逐条
打印、两个方向都会红——**名单外新来一个不够 44 的是红,名单里的哪天够了
44 也是红**(那时候删行)。

**豁免的理由必须是判据自己的条款,不能是「反正没人碰它」。** 领队最初给的
理由是「宽档独有、永远不是手指目标」,**这条被两件事实推翻**:拖把用的是
`onPointerDown` + `setPointerCapture`,**pointer 事件就是触摸事件**,今天真
拖得动;而守门那一节自己的注释写着它为什么要量宽档——「a desktop is where
a trackpad's imprecision and **the web face on an iPad** both live」,
**「宽档没有手指」正是这道守门当初明确否掉的假设**。

站得住的理由是另一条:**地板管的是尺寸可以自由长大的东西,而这一个的尺寸
不自由**——它是两个窗格之间的缝,每长一像素都是从列表右缘和详情左缘拿走
的,而那儿正是人真的在按的那些行。WCAG 2.5.5 自带的 Essential 例外说的就是
这个,不是在这儿现挖一个口子。

**而豁免必须把「它买不到什么」一起写进去。** 只写「地板对它是错的判据」,
这行字会被读成「这儿没问题」,下一个碰到这个控件的人就信了。所以名单里
每条都带一句:一块宽档触摸屏上手指今天真的够得着这条 8 像素的缝、也真的
难拖,**那是没人设计过解法的债,不是没有问题**;解法是给触摸另配抓手,
不是把缝加宽。

**顺带一条更普遍的**:`tabindex` 让这条缝**进了热区判断**,而它的触摸处境
一点没变——变的是守门看不看得见它。**`PRESSABLE` 是「这是不是个目标」的
代理,`[tabindex]` 又是那个代理里的代理**;一个 a11y 改进因此凭空造出一条
热区红,是代理和判据错位的正常后果,不是谁做错了。**别为了消掉这种红去改
选择器**——把 `[role="separator"]` 从 `PRESSABLE` 里摘掉是个安静的全局过滤器,
以后任何 separator 都白得,而输出里没有一句话会告诉你这儿有个 8 像素的东西。

### 能按的东西必须在 DOM 里说自己能按

**这不是热区,别挂在热区名下。** 热区问的是目标有多大,这一条问的是**除了
鼠标以外还有谁知道它是个目标**。一个裸 `<div onClick>` 只有指针够得着:
它拿不到焦点、键盘走不到、读屏不念——而且**上一节根本量不到它**,因为
`PRESSABLE` 没有任何办法看见它。上一节作用域的每一个洞都长在这一条底下,
所以它值一条断言,不是一句备注。

**判据读的是 handler 本身,不是 `cursor`。** 断言这一条读的是 React 挂在元素上的 props
(`__reactProps$*` 里的 onClick / onMouseDown / onPointerDown / onDoubleClick)
——**handler 是人写上去的,没有装饰性的办法得到一个**。`cursor` 当年只是个
猜「能不能按」的代理,每一站印一个「没有角色却是 `cursor: pointer`」的个数、
永远不断言(一行 hover 样式就能把它变成假红)。

**2026-09-28 起那个计数改了意思,并且断言。** 规矩变成「手指只属于正文里的
链接」(`30-behavior.md` 选字与手):控件一律是箭头,于是 `cursor` 跟「能不能按」
再没有关系,它自己就是一条规矩——每一站、两种姿势,链接(`a[href]`、
`[role=link]`、`data-md-link`、`data-link`)以外任何元素算出 `pointer` 都红,
只报每块手形区域的最上面那个元素,并报出写在哪个文件。落地那天旧代码上红了
77 处,一处一处删掉 `cursor-pointer` 之后绿。

**它是棘轮,不是白纸。** 落地当天跑下来全脸有三个,所以「一律为零」会当场
红、然后当天被人关掉。三个写进守门里的名单,每条带**它的代价**;名单两个
方向都会红:**名单外多一个是红**(有人新写了一个),**名单里的哪天不再出现
也是红**(债还了就删那行,或者走法坏了没走到它)。**一份不会过期的名单,
才是「写下来的例外」和「过滤器」的区别**——和上面那四条例外同一把尺。

名单落地时有三条,**同一天傍晚还掉两条,现在只剩一条**:

| 谁 | 为什么还是裸的 |
|---|---|
| `data-omnibox` | **转发器,不是目标**:handler 只在 `e.target === e.currentTarget`(条子之间那块空白)时触发,只做一件事——把焦点交给它身子里那个 `<input>`。目标在 DOM 里,就是那个 input;这一层只是把它的可按面积扩到字段的内边距上 |

还掉的那两条值得记,**因为棘轮的反方向是靠它们第一次跑起来的**:
`data-session-title`(双击改名是唯一路径)拿到了 `role="button"` + `tabindex`
+ F2/Enter;`data-list-seam`(键盘够不到分栏)拿到了 `tabindex` + 方向键梯子。
两条都不再是裸的,于是守门当场报了两句 `census stale: … carries no bare
press handler on any stop`——**那不是坏消息,那是「债还了,删行」的信号**,
而它是名单里那两行**唯一**会被删掉的原因。**注意它有歧义,而歧义是故意的**:
同一句话也可能是「走法坏了,没走到那一屏」。所以看到它先核一句那一站的
`says-so` 行还在不在,再删。

**它挡不住的**:用 `addEventListener` 挂上去的 handler(`ColorWell` 的
`change` 正是这么挂的)——那种读 DOM 的办法一律看不见。所以这一条配了活
探针:每一站先断言**「有角色的元素上确实找得到 handler」**,找不到就报探针
死了。React 哪天换掉那个 prop 键名,两个计数一起归零、每一站都报一张干净的
成绩单——那正是 `.nav-badge` 那个坑:**空结果读起来是「这东西不存在」,
意思却是「我找错地方了」**。

### 热区判据:扩的是热区,不是图形

判据本身在 `tokens.css` 的 `--touch` 注释里(数和依据都在那儿,这里不抄
第二份),这里只记**怎么穿**,因为这一批四个文件各穿了一遍:

- **在调用点上加 `min-h-touch` / `min-w-touch`,不要去改 `ui/button.tsx`
  的尺寸档。** `size="sm"`(24)是**长相**,是「贴着正文的行内控件」那一档
  (`--ctl-*`);热区是**另一根轴**,tokens.css 明写着它不是第四个 `--ctl-*`。
  改档会把全仓每一颗 `sm` 按钮一起撑高,落进别人正开着的文件里
  ——和 `cargo fmt` 是同一个陷阱。
- **机制**:`min-height` 压得过 `height`,所以调用点加得上;而 `cn()`
  拿不掉 `h-ctl-sm`(tailwind-merge 不认识 `ctl-sm` 是高度,
  `ui/button.tsx` 上有这道疤)。**从调用点只能把地板抬高,不能把盒子改小**
  ——正好是我们要的那个方向。
- **按下/选中的底色必须画在扩后的盒上**。所以这一批加的都是长在按钮自己
  身上的 `min-h-*`,没有一处是「图形小、热区大」的隐形盒子:手指找得到而
  眼睛没被告知过的目标,和热区不够是同一个毛病的两面。
- **横竖两根轴都要看**。「更早」量出来 41×27,**两边都不够**,所以它同时
  吃 `min-w-touch`;只盯高度会漏掉这一种。
- **别指望「热区探出图形」那条路**——它在滚动容器里根本不通:
  `overflow-x-auto` 的容器**两个轴都裁**,比容器高的子元素不会溢出到容器
  外面,只会被裁掉、或者给容器造出一条纵向滚动条(浏览外壳那条车道
  2026-08-27 撞出来的)。地址栏那条横向滚动的面包屑正是这种容器。所以
  上一条(底色画在扩后的盒上)不只是审美判断:**那条替代路本来就走不通**。
- **条形的行(会话行、日账行)是重灾区**:一列 29 高的行,按偏一点就落在
  邻居身上,而它不报错——它执行的是隔壁那一行的动作。
- **有一种控件的图形就是目标,那一种扩的就是图形**。色板井
  (`FaceSettings` 的 `ColorWell`)是今天唯一一个:它没有图标——**井就是
  那块颜色**,浏览器把颜色铺满整个元素,手指瞄的就是它。给它 30 的图形配
  44 的热区,恰恰是上面那条判据从另一面失败(眼睛被告知的是一个尺寸,手指
  摸到的是另一个),而且它连「按下的记号」都没处画:按下去就交给系统取色器了。
  **认法是问一句「这里有没有一个图标,和它的目标是两样东西」**——没有,
  就没有「扩热区不扩图形」这回事。理由写在 `ColorWell` 自己头上。

**它挡不住的**:一个**新写的**控件当然不会自动带上这两个类——这条判据
本身拦不住任何人忘记它,拦住忘记的是守门,不是这段话。所以这两节是一对:
**判据说该多大,守门说谁没做到**,少了任何一半,另一半都只是句口号。

### 概览用画的,细节用写的

同一份读数在这个仓里出现在三处:机器卡(环 + 字节数)、主页星图的每个
落点、主页「机器」那一列。**只有第一处该出数字。**

判据不是「哪个好看」,是**这一屏在被问什么**:总览问的是「谁在忙、谁不
对劲」,一条 bar 不用读就答了;「到底多少」是另一个问题,它有一个一按就
到的落点(机器卡),而在总览里出数字的代价是每台机器多三段等宽等灰的字。
量过的代价:星图上 16 个文本节点全是 12.5px/400,名字、年龄、三个读数
一起到,没有先后。

所以:**总览画 bar(`components/Gauge`),卡里写数**。bar 的 label 仍然
把百分比说出来(`aria-label`/`title`),所以读屏和指针都拿得到——去掉的是
「画出来」,不是「说得出」。

**它挡不住的**:一屏上全是 bar 也会变成另一种墙(六台机器十八条 bar),
那要靠「一个块一个 title」的老判据,不是这一条。

### 一档信息不值得说的时候,它就该不说

`ageIfOld`:读数年龄在还能用秒数的时候一律不画。**阈值不是新判断**,
是 `span()` 阶梯自己的第一级——星图上原来写着「0 秒前的读数」,那读起来
像坏了,而不像新鲜。凡是「这个值总是有,但大部分时候没有信息量」的字段
都适用这条:先问它**从什么时候起开始携带信息**,那个界通常已经在别的
地方被定义过了,不用现编一个。

## 三、加新档的路

先问三句,答不上就不加:
1. 现有档为什么装不下——「差 2px」不是理由,「这一档的语义它不是」才是;
2. 新档的语义名是什么——名字里带数字或带「大/小」的,还没想清语义;
3. 谁是第一个真实用户——没有落点的档是给未来的自己挖的坑。

答上了:值和理由写进 tokens.css(带「它挡不住什么」),tailwind v4 的
`--text-*`/`--font-weight-*` 命名空间自动生成 utility,字型那两道不用改
(它们读 token 不背数值)。


`npm run appearance` 的终端透明检查还覆盖程序 RGB/ANSI/反色背景、文字与 0% 选区可见性、1x/2x、实际上下文丢失的 DOM 备用、GPU 恢复及结束快照。它量每块区域一次的背景合成，不依赖整终端 opacity。

`npm run ime` 在系统 Chrome 中重放真实 TerminalPane 的输入事件链，并检查发往 `term_key` 的字节：未提交的拼音不发送、原生组字编辑保持生效、候选提交一次；覆盖软删除、Kitty、Option、迟到标点和收键盘取消。它不启动真实会话、不拿 cargo 锁；iPhone 原生输入法的事件来源与键盘行为仍需真机确认。

药丸手势的单独回归：`FACE_ONLY=bar FACE_BAND=1 npm run face`，运行 bar u 的真实触摸拖动、阈值、连续换页、取消、重渲染和中断收尾检查；完整甲板与键行仍运行 `FACE_ONLY=bar npm run face`。真 iPhone 验收包括键盘弹出时连续滑动、滑动中切后台再回来、系统中断后再次滑动。


手机内容精修的操作门（独立节点与临时文件，不写真实历史）：

- `npm run content-ui`：正式 App 的附件入口、搜索与 IME 确认、历史实际 API 删除、失联历史选择出口、地址改写、宽窄切换草稿、药丸几何和安全区；截图输出由 `CONTENT_UI_OUTPUT` 指定。
- `npm run attachment-ui`：只读预览、目录包含与取消勾选、队列与发送、延迟暂存和取消确认、清理后重试、空系统选择。
- `npm run content-sheet`：生产高度函数在键盘、安全区和极小视口下的范围与单调性；完整触摸行为由 `npm run session-content` 验证。

前两项需已构建 CLI / bridge，接受 `CARGO_TARGET_DIR`、`CONTENT_CHECK_DIR`、`CONTENT_VITE_PORT` 和 `CONTENT_BRIDGE_PORT`；`CONTENT_HEADED=1` 显示测试窗口。原生系统文件选择器及 WebView 另做真 app 验收。


`npm run session-content` 新增桌面图标盒子与中心坐标回归；`CONTENT_ENGINE=webkit CONTENT_DESKTOP_ICONS_ONLY=1` 运行同一门的 WebKit 桌面段，需设置已有 WebKit 的 `PLAYWRIGHT_BROWSERS_PATH`。`CONTENT_DPR=2` 复测双倍像素。Chrome 默认仍运行完整桌面与手机流程。修复前 WebKit 的新建图形中心比按钮中心偏左 7px，来源切换未使用共同玻璃控件；修复后两种引擎均须居中。

桌面 session 标签专注回归也在 `npm run session-content`：切展示前后 pane 矩形不变、恢复原顺序、列表切换跟随；`CONTENT_DESKTOP_ICONS_ONLY=1` 增加六个长标题 session 在 1000 宽下的 Enter/Space、关闭与外层 ＋，以及三条分隔线同规格、居中并留白的实测。
桌面段另量 90 宽标题先截断、当前至少保留头像与常驻 ×、非当前可缩到头像；悬停／键盘焦点替换关闭位，关闭非当前标签不改选中或专注，并检查内外层连续鼠标关闭和释放。


`npm run content-model`（2026-10-17）：实际 useSessionContent / useContentNavigation hooks，在确定的 API／调度边界下验证打开即持久化、重复打开、慢写焦点与稳定句柄、关闭／编辑／重试竞态、reload 后的最后场景／来源／目录／搜索／地址草稿／滚动。无需浏览器、真实节点或 Rust 构建。网页身份还覆盖磁盘 favicon 恢复、实时图标优先于迟到缓存、重定向／跨站切换的 origin 隔离（2026-10-18）。

本轮手机真实操作继续由 `npm run content-ui` 与 `npm run session-content` 验证：来源／内容药丸横滑、方向锁定、取消、单枚回弹、来源菜单图标、默认不聚焦、输入选区与中文组合输入、两层标签搜索、原地编辑与最新位置恢复。目录头像标题随内容滚动、无重复机器名及无固定顶部分段列入截图验收。

- `npm run content-pan`：生产 sheet hook 在 Chrome／WebKit 的内容滚动交接与取消、真实可编辑 CodeMirror、到顶后无需再次跨过阈值、普通输入保护和原生页进度事件契约。2026-10-21 起另守**只能横滚的框不算文档顶**：在代码块、宽表格、块级公式上起手（文档没到顶）往下拖或滚轮往上，底栏不动、滚轮不被拦（旧 `scroller()` 认 computed `overflow-y:auto`，这三个框的 scrollTop 恒为 0，先红：「drag down from #code pulled the sheet」）。同日修门本身：内联页面原来不带 charset，esbuild 产出的 Unicode 正则在两种引擎里报错、页面不挂载，门在 main 上本就超时。`lab/content-pan.html` 的运行按钮另含真实代码区选字、横向拖动、焦点与停靠后的滚动位置回归；这些是可重复触摸事件，不替代 UIKit 的真实手势验收。原生位移算法测试在 `src-tauri/src/page_sheet.rs`；原生编译运行 `npm run mobile`。


桌面标签精修（2026-10-17）：`npm run session-content` 增加真实鼠标排序、session 顺序 reload、节点内容顺序、焦点不变、Esc 取消与保留预览、双层高亮和整颗内部药丸悬停；专注组只保留内层 ＋、分隔线两侧留白。`npm run appearance` 增加窗口轮廓的默认值、独立开关、点击穿透与背景 alpha 不变。原生 macOS 验收轮廓与装饰、设置唯一入口；Windows／Linux 系统合成器另行核对，不以浏览器代替真机验收。


### 会话已读（2026-10-18）

`npm run session-read`：无浏览器、无真实 home；真实 `useSessionReads` 与版本回执，控制未完成请求、失败重试与旧回包，验证立即消点、消息时间上界、新完成仍未读、其他会话互不影响、卸载释放定时器；持续阅读期间的新完成自动确认，加载／历史／失焦／遮挡不确认，回到可见末尾或恢复焦点继续确认，保留终端与其他会话互不串读。包含在 `npm test`。节点回归与真 app 清单见 30-behavior「已读反馈与同步」。

本轮记录：`npm test --ignore-scripts`、`npm run build --ignore-scripts`、`npm run gates`、节点定向回归、GUI core `seen_snapshot` 的 6 项测试和 `cargo check -p khor-gui` 通过。额外 `command_tables` 检查在现有 `page_sheet` 命令上失败（主干已有原生 handler，浏览器表未列入；本轮未改该命令或 handler 列表），不得据此声称全套 Rust 检查通过。未进行 iPhone 或跨设备真机操作验收。


2026-10-18 集成验收：`page_sheet` 只协调原生 iOS 网页滚动识别器，HTTP 页面没有对应的独立 WebView。命令表检查应将它与窗口材质等原生专用命令一样，列入带理由的 `ONE_SIDED`，不添加假 HTTP 实现。前一轮该遗漏已红，本轮补记后重跑命令表。

2026-10-18 药丸恢复回归：`npm run content-model` 先红（恢复得到 overview，期望 document），修复后覆盖两种列表不覆盖内容、reload、旧状态迁移、独立会话、列表内 Back、原文件返回路径和已关闭文件回退。旧测试将列表视作药丸恢复目标的断言已纠正。真实 App 浏览器走查与原生验收范围见 30-behavior「药丸恢复内容与标签列表」。

本轮 `npm test --ignore-scripts`、`npm run content-model` 与 `npm run build --ignore-scripts` 通过；未运行原生构建或发布。隔离节点与 Vite 验收进程已关闭，临时复制的 bridge 已清理。

2026-10-18 空浏览标签关闭：修复前在真实 App 复现 × 关闭后侧区消失、Browse 标签仍在；保存红截图。`content-model` 增加显式关闭状态、重载、重新打开、返回不落空白场景，以及有文档时关闭浏览跳过列表的回归；`session-content` 增加实际 App 的 ×／快捷键关闭、最后文档与来源下 chevron 的组合几何检查。原生运行与各引擎实际执行范围以当轮记录为准。

本轮默认前端检查、`content-model`、生产构建、门索引及 `check-session-content.mjs` 的语法检查通过。Chrome 中使用真实 App、独立节点与临时文件在 1200×800／390×800 操作：空浏览关闭、Meta+W、重载后重开、有文件时关闭浏览、最后文件关闭、桌面两来源菜单和窄屏向上菜单。桌面入口量得 52×36，主图标 22、箭头 12、左右各 7，两来源坐标相同。证据在 `/Volumes/disk0/khor-checks/empty-content-ui/`。完整 `session-content` 脚本、WebKit 及原生 app 本轮未运行；未合并或发布。验证节点、私有会话、Vite 和复制的 bridge 已清理。

2026-10-18 session 药丸再次点击收起：旧规则仅恢复外层标签条，侧区留在原位；在独立节点的真实 App 中先复现并保存红截图。修正规则为标签组与侧区一起收起，保留内容及浏览位置。`session-content` 新增空浏览的展开／收起／重开，文件收起时不关闭标签、重开后恢复预览、原句柄和分栏宽度的检查。Chrome 1200×800 实际操作覆盖空浏览、文件预览、鼠标收起、放大后 Enter 收起、Space 重开；恢复的是同一个文档句柄，终端可见、最大化状态复位。证据在 `/Volumes/disk0/khor-checks/session-collapse-ui/`；完整自动浏览器脚本及原生验收本轮未执行。

本轮默认前端检查、导航模型回归、生产构建、脚本语法与 `git diff --check` 通过。私有会话、验证节点与 Vite 已关闭，复制的 bridge 已删除；未合并或发布。

2026-10-18 窗口轮廓修复：原边框引用未定义的 `--hairline`，开启时 computed border 仍是 `none / 0px`；修复为现有 `--border` 后，生产设置组件与 CSS 的隔离页面量得 `solid / 1px`，浅深颜色分别为现有 0.12／0.14 边线。实际操作验证开关不改变 75% 背景不透明度、实色隐藏轮廓与滑条、半透明／毛玻璃显示并保留开启选择。`appearance` 脚本补实际边框与披露检查，避免只看 data 属性误报通过。证据与日志 `/Volumes/disk0/khor-checks/window-outline/`；完整 appearance 浏览器脚本、原生 Khor 窗口及 Windows/Linux 合成器本轮未运行。

本轮默认前端检查、生产构建、门索引、appearance 脚本语法与 `git diff --check` 通过。使用 CUA 操作生产控件，材质选择使用 Chrome 原生菜单；配置来源为独立内存 fixture，没有修改真实 Khor 偏好。临时源码、验证标签页、服务与 Vite 已清理；未合并或发布。

## 弹层边界与手势（2026-10-18）

`npm run dialogs` 使用正式 `NewSessionPage`、`ImportDialog`、`TaskOverlay`、`PathField` 和共享 `useSheetPan`，仅后端数据为一次性夹具。检查 1080×680、900×440、390×760、390×400：管理／目录弹窗与操作不超出视口，长列表末项可达，目录可搜索并返回；手机导入中档打开、不自动聚焦输入框，可展开到大档；菜单触摸不截获、不拖底栏，主内容仍可交接；路径推荐展开后取消一次完成。

`npm run dialogs -- --serve` 只启动隔离验收页，便于 CUA 点同一组控件；触摸序列按钮调用真实生产事件监听器，不能替代 iPhone 的原生惯性与键盘动画验收。新脚本的浏览器自动流程与默认静态检查分开，不因默认检查通过声称浏览器流程也已运行。

真 app 清单：iPhone 打开导入，少量／大量会话、搜索、机器过滤、键盘起落和横竖切换；候选路径／机器列表从中间到两端滑动，外层不动；收起推荐再取消只需一次；主文档拖动与抓手仍正常；Mac／Windows 低窗口与浅深主题操作按钮可达。

### 任务适配抽象（2026-10-18）

`npm run overlay-policy` 不启动浏览器，直接检查生产意图模型：编辑／选择／预览／确认／动作面板的宽窄屏默认值、初始与最大高度独立、关闭策略、键盘与安全区中的停靠点有效且有序。`npm run content-sheet` 回归原有会话容器的宿主边界，两者共用 `overlayHeights`。

`npm run dialogs` 追加任务底栏中档／大档、点抓手切换、主内容上下滑及候选菜单避让的正式监听器探针；输入展开后过滤不跳动，目录从少量匹配恢复长列表。现有 `FACE_ONLY=import npm run face` 同步适配焦点与停靠逻辑。修改共享手势还要走会话文件／网页、旧附栏、键行编辑及窄转宽再转窄；原生 WKWebView 惯性／键盘仍必须真机验收。


2026-10-18 独立内容标签：`content-model` 的新能力检查先红（缺少独立 newTab），随后覆盖连续 ＋ 的持久独立身份、原位 point、丢失 open 回执与 focus 失败的重试、独立 picker/query/address、非当前编辑器迟到更新、Back/reload 和旧导航迁移。`session-content` 适配真实持久空标签和共享 TabStrip，检查原 ID、查询隔离、原位网页、鼠标排序、关闭格中心、置顶、宽窄总览、新建与关闭最后一枚。头像环的折叠裁切探针改读实际 SVG 几何与描边。

### 固定标题材质与触屏间歇滚动（2026-10-19，2026-10-29 更新）

- `npm run scroll-surfaces`：启动隔离 Vite／Chromium，点击同一 `lab/scroll-surfaces.html` 检查按钮，验证共享 band／正式 PaneBar 的三类标题 × 明暗 × 实色／透明 × 0／45／100 共 36 项。标题无分割线／独立调色底且文字满值，正文渐隐起点对齐标题顶端、终点覆盖标题下沿；首行、范围与 180 的阅读位置跨材质保持。Chrome 图案背景只能验证 CSS 合成，不代替原生透明／毛玻璃。原生 Mac、Windows、Linux 多列表滚动另验。
- `npm run sticky-fade`：不启动浏览器，执行正式 scroll-edge owner 的 14 项受控几何／observer 检查，包含局部口不改布局、显式 DOM 正文／原生空端及 overlap 清理、先注册 owner 保持、静止／held、flush 收口、普通兄弟正文、边框／既有内边距／sticky top 及卸载清理。并非真实 CSS／原生叠层验收。
- `npm run glisse-scroll-area`：使用 `LAB_ORIGIN` 指定隔离的完整前端 Lab；在 Chromium／WebKit、390／1280及浅深主题检查 ScrollArea 的真实标题深度、只有一个滚动边缘、没有无 bar 的额外染色带、单份顶部内边距及搜索取消后保留阅读位置。`LAB_REPORT` 保存截图与几何；iPhone 合成和手势仍需实机验收。
- `SCROLL_AREA_EVIDENCE=<私有目录> npm run scroll-area-ui`：快速 Chromium 桌面回归，使用正式 ListPane、SideList、Glisse ScrollArea 和 TanStack。千行虚拟列表从30000px一次平滑回到真实顶部，检查辅助滚动条输入、正文滚动、追加时阅读位置、减少动态效果与键盘焦点。Glisse1.0.2的异步滚动条回写在修复前只移动约8px；共用接入层只允许来自滚动条的输入驱动正文，不增加动画或测量循环。完整历史分页仍由 `history-scroll-ui` 验证。
- `npm run commit-sticky-jump`：不启动浏览器，执行正式 CommitPage 跳文件回调的 4 项检查，覆盖实际 scroll-padding、局部口零偏移、重复跳转和缺失目标。宽窄回切、首行不遮挡及阅读布局由正式 CommitPage Lab 实测。
- 固定标题正式组件隔离页：`lab/sticky-fade.html` 明暗 × 三外观 × 宽窄、动态标题、二级 sticky 和减少透明；`lab/sticky-consumers.html` 宽窄回切／跳文件／静止与小幅滚动；`lab/sticky-machine.html` 既有列轨、页面滚动、排序、窄屏卡片／裁剪。2026-10-29 实测收据在第二轮 G 任务卡；原先 2026-10-19 的 36 项是旧布局历史，不替代新契约验收。
- `npm run scroll-health`：不启动浏览器的生产计时模型与被动事件监听生命周期测试，纳入默认前端检查。增加的是下一次卡顿的限频诊断，不是已确认修复；iPhone 上须复现后读取该设备的诊断记录，不能用 Mac 的 face-notes 代替。

2026-10-19 历史验证：默认入口中的静态／模型检查、TypeScript、生产构建与门索引通过；`select`、`scroll-target` 的自动浏览器流程未执行。CUA 在 Chrome 操作共享标题夹具得到 36/36，三列的滚动范围和 180 的阅读位置跨材质相同。慢滚动测试还覆盖未返回发送、后台取消及卸载清理。原生透明合成与 iPhone 卡顿尚未实机验证；未安装、合并或发布。

### 药丸连续预选（2026-10-19）

`npm run deck-scrub` 验证生产计时模型：直接跟手、按相对偏移调速、完整停靠下限、调速不跳位、回中死区与反向、根层／长按两路径、双向与多圈循环、短快速滑动、单项、只提交最终目标及取消／释放调度。纳入 `npm test`。这组参数是试验值，不声称经过普遍人因验证。

`lab/deck-scrub.html` 复用正式 `DeckBand`、头像与两行内容身份；运行按钮通过正式事件监听链检查预选不打开、调速、长按、回中、一次提交、长按移出仍保持选择、失焦与纵向避让，只替代浏览器指针捕获 API。真实鼠标另用 CUA 操作；原生 iPhone 的触摸取消、软键盘与 WKWebView 叠层另做真机验收。

`face` bar u 保留原直接拖动的边缘进入、40% 反馈、轻扫、取消、重渲染、原生 touch 收尾和点击标题检查；按住与长按新增行为由本节的生产模型与正式组件补充。甲板位置、键行、输入与已有内容页的操作仍沿用原门及验收清单。

2026-10-19 来源选择持久标签回归：`content-model` 先复现快速第二次选择覆盖首个文档、点文件标签仍落 picker、新文档缺少来源 Back 与列表滚动丢失，修复后覆盖首次填充空标签、浏览后新增／复用文档、文件网页混合、页内导航、reload、来源查询／目录／滚动与已有文件标签选择。仅共享 hooks／API 边界验证，不代表原生 iPhone 已验收。

- `npm run file-deck`：预览／原文切换的程序滚动不触发药丸折叠；真实拖动、惯性、滚轮／翻页、轻触与横向操作的区分

- `npm run field-interaction`：候选菜单起始的整段滑动保留输入焦点，不触发页面收键盘；保留正文、横向、多指、终端隔离及监听器清理的原有行为

`npm run content-model` 同时检查仓库历史从详情返回列表、工作区实例隔离与机器／仓库切换清理；历史列表的阅读位置、轻量底栏与安全区在 `lab/history-deck.html` 用正式组件验收。

内容选择补充验收：`lab/content-switch.html` 的「模拟标识交接后滑动」在真实组件上重放异步句柄交接，要求 Markdown 成为唯一前台内容；`npm run content-model` 继续覆盖内容持久化、选择与传输顺序。

2026-10-20 浅 U 探索：`npm run deck-scrub` 增加同侧连续反向、当前位置连续性、反向低速与抖动检查；旧模型在「reverse while the finger remains left of touch-down」断言先红。长按回中停止的断言改为显式 pause，普通横滑的回中死区保留。`lab/deck-scrub.html` 直接使用正式 DeckBand / DeckExplore，响应、几何、手势和探索按钮验证覆盖区域、固定标题排版、反向、淡出期间取消、实际药丸恢复和后台取消。独立启动可用 `vite --config lab/deck-scrub.vite.ts`，避免扫描无关的历史 Lab。

本轮通过：确定时钟手势模型、px／tokens／gates、TypeScript、生产前端构建，以及 CUA 在正式组件页面点击的响应／几何／手势／探索断言。会话和内部文件探索均覆盖标题排版、同侧反向、退出阶段取消和后台中断；390×844 无横向溢出，探索层止于药丸上沿。Chrome 鼠标指针使用桌面字号；触屏字号来自原有 pointer:coarse 规则，未用桌面截图声称完成原生 iPhone 验收。未运行整套默认检查、原生构建、安装或发布；UIKit／WKWebView 触控、原生网页遮挡和系统字号列入真机清单。图谱未覆盖新 worktree 的函数变化，评审另按实际 diff 与新组件源码检查。证据位于 `/Volumes/disk0/khor-pill-arc-explore-proof/production-*`。


### 停留自动与反向纠正（2026-10-20）

`npm run deck-scrub` 直接验证正式 `deck-scrub.ts` 的 200 ms 停靠触发延迟、完整停靠后 1200 ms 自动启动等待、初始触点持续暂停、渐进反向采样与多次纠正、抖动容差、反向慢速、循环、松手锁定与取消。保留旧普通横滑的节奏、调速、短轻扫和生命周期回归。旧实现先在新的停留行为断言失败，普通 40% 松手的候选回跳也已先红。

`lab/deck-scrub-pause-model.ts` 仅给正式模型注入按接触取快照的参数，不再维护第二份行为代码。`node lab/check-deck-pause.mjs` 另覆盖旧 600/120 试验值、自定义时间／灵敏度、接触中改值延后生效、非法值与快慢顺序。只在 Lab 的独立浏览器键保存设置；正式 App 不读取 Lab 设置。页面验收按钮用正式默认值的内存覆盖，结束后恢复用户参数，不改已保存值。

本轮真机清单：iPhone 根会话与文件／网页药丸、起点靠近两侧、不同标题长度与系统字号、键盘起落、连续纠正与回中暂停、单项／多项／循环、减少动态效果、原生网页叠层与系统取消。浏览器合成输入不替代原生触控与触感验收。

本轮通过：`npm test --ignore-scripts`、`npm run build --ignore-scripts`、`npm run gates`、Lab 参数回归与 `git diff --check`。Chrome 独立窗口中，正式组件使用共享生产模型，根会话与文件／网页各完成响应、松手、边界和探索 8 组操作检查；390×844 检查调参任务底栏和完成按钮不越界。模型覆盖正式 200/1200 默认值，浏览器覆盖真实监听链，仍未进行 iPhone 原生验收、安装或发布。证据：`/Volumes/disk0/khor-deck-pause-proof/production-ui-results.json` 与同目录日志。图谱基于 main，不覆盖本 worktree 的新函数内容；代码评审另按实际 diff 和行为回归完成。

### 会话内容位置甲板（2026-10-20）

`npm run content-toolbar` 使用真实 App、独立节点与私有文件验证：单次触摸轻点进入目录／网页编辑、长按走正式浅 U 组件、手指离开药丸仍持续选择、松手不误编辑、目录搜索保持档位、搜索／新建组合玻璃、机器选择、文件编辑器与页面句柄保留、网页历史和关闭、两来源的新标签及桌面右键重新连接。补充 `npm run session-content` 的持久标签、查询、重载、排序、关闭格、置顶与关闭最后一项；`npm run content-ui` 保留附件、遗失出口、IME、候选、草稿跨宽窄屏、安全区、总览与连续选择回归。

本轮验证：真实 Chrome 触屏事件验证轻点、长按、移出后释放及横滑预选／最终提交；桌面使用独立鼠标上下文。`content-toolbar`、`session-content`、`content-ui`、`content-model`、`field-interaction`、`file-deck`、默认前端测试和门索引通过，前端生产构建通过。截图与私有测试数据保存在 `/Volumes/disk0/khor-toolbar-check/`、`/Volumes/disk0/khor-session-toolbar-regression/`、`/Volumes/disk0/khor-content-toolbar-ui/ui/`。测试结束后关闭私有会话、浏览器、桥接与 Vite，并删除测试复制的二进制；不操作真实会话。原生 iOS 键盘激活和 WKWebView 仍待真机核对。


### 新建会话的可选名称与对齐（2026-10-20）

`npm run new-session`：真实 App、私有节点与系统 Chrome；拦截创建请求，验证侧栏表单、创建位于最后一行、名称首尾空白、Shell／对话传参、留空默认、预设名被手动名称覆盖、重试令牌与改名后的新意图、IME 确认不误创建。测窄屏输入不溢出；自动能力读取在此 harness 中隔离，不下载适配器。测试只关闭自己的私有会话与服务，不使用真实 home；原生输入法另列真机验收。产物可用 `CONTENT_CHECK_DIR` 放到外部磁盘，端口用 `CONTENT_VITE_PORT`／`CONTENT_BRIDGE_PORT`。


### 工作区目录树的刷新（2026-10-21）

`npm run tree-freshness`：真实 App、私有节点与系统 Chrome，先读空目录，再从界面外创建文件；验证无法监听的本机目录切回窗口及重新展开后更新、旧请求后到不覆盖新结果、折叠祖先后不轮询隐藏分支、可靠监听下切回与展开仍复用缓存。旧版先红：外部新增 `raw` 后切回窗口仍空，重新展开也不读取新文件。`CONTENT_CHECK_DIR` 可指定外部盘产物目录；测试只关闭自己的私有会话与服务。Mac 原生 App 仍需更新后核对。


### 文件操作

`npm run file-actions`：可见 Chrome 挂载生产 FileTree、FilesPane、Hits、FilePage
和 FileVerbs，仅模拟磁盘／原生边界。覆盖 Mac／Windows／Linux 本机、远端、
网页及手机，系统定位命名与权限、完整／相对路径、预览组合按钮、菜单精简、
默认应用、下载副本、分享及隐藏／卸载后的定位。`FILE_ACTIONS_OUT` 指定证据目录；
`FILE_ACTIONS_HEADED=0` 可显式使用无头浏览器。不替代原生系统 GUI 的真机验收。

### 推荐菜单材质

`npm run menu-material`：可见 Chrome 中挂载正式 OmniMenu，以高反差背景检查
嵌套 backdrop root 与独立窗口的厚底回退；普通浮层保持玻璃。覆盖浅深主题和
窗口不透明度 0/70/100%。`MENU_MATERIAL_WEBKIT=1` 同时运行可见 WebKit；
`KHOR_GATE_TMP` 指定证据目录。此门不代替真 App 原生跨窗口材质验收。


### 统一内容甲板与网页让出显示（2026-10-22）

`npm run content-toolbar` 扩展真实前端／私有节点的会话内容流程，验证 Desktop 新页、目录、文件、网页始终使用双图标玻璃导航与单层位置框，Mobile 继续使用原底栏。旧代码先红：Desktop 没有统一双图标导航（0 !== 2）。

`npm run browser-yield` 挂载正式组件、以 IPC 边界替身检查页面隐藏／恢复、过期 owner、迟到 attach、原生菜单禁用及工具提示；旧代码先红：无候选时编辑地址仍显示网页。另以独立真实 Mac App 检查实际网页、输入与滚动保留。此轮不新建 Lab。

2026-11-08：此门加入 Quality GUI 的实际执行列表，并验证裸回环地址默认 HTTP、显式协议保留及外部地址默认 HTTPS。旧行为实测红于 `127.0.0.1:8924` 被补为 HTTPS；正式 BrowserPane 的原生打开参数必须为 `http://127.0.0.1:8924/`。测试入口只扫描自身 fixture，并以实际 HTTP 响应判定可用，避免依赖有颜色的启动日志。


本轮 Mac 真 App（独立配置、正式 Vite 源码）检查：桌面目录／文件／网页复用甲板，收起会话同时隐藏原生页；编辑网址后取消仍保留网页计数、表单与滚动位置，加载次数不变。窄屏文件返回目录、网页返回最近访问，历史与刷新在药丸中、无「…」。旧无 key 工作区 checkpoint 返回空底栏已由 `content-model` 先红后绿覆盖，迁移目录、查询与滚动，并检查无 owner 时不生成空页。此记录只证明 Mac 原生和响应式布局，不代替 iOS／Windows／Linux 原生验收。


### 浏览器历史能力与内容返回（2026-10-22）

`npm run page-history` 挂载生产历史控件与共享hook，仅替换原生IPC：未知／无历史灰显后退并隐藏前进、事件更新、迟到查询不覆盖事件、切标签重读、可见页站内导航与隐藏页停止查询。旧实现先红：未知历史的后退未灰显（null !== true）。`content-toolbar` 补宽屏返回及文件药丸内刷新／保存，旧实现先红：文档无返回（0 !== 1）。

原生查询 `page_steps` 直接读取平台引擎，不推算 `history.length`。Mac以私有真实App检查首次加载、下一页／上一页、forward恢复、站内导航及切回标签；Windows getter作目标平台metadata编译检查，Linux及iOS的设备结果分别记录，不将Mac运行等同其它平台运行。


### 返回后复用当前标签（2026-10-22）

`content-model` 检查外侧返回将同id实际文档重置为workspace、新内容复用、跨文件／网页、固定与其它标签、同tick快速返回／打开及重载持久化。`content-toolbar` 用私有节点验证手机返回后节点view确为workspace，随后新文件仍使用同id，宽屏返回也不保留旧文档。旧UI先红：返回后节点仍为file（file !== workspace）。原生验收检查标题变为新会话标签页、再开另一个文件／网页没有新增标签。

此次回归同时覆盖旧网页迟到的标题／地址事件不能覆写已返回的工作区；文件菜单「在工作区定位」在菜单退出后再聚焦目录行，避免退出动画夺走焦点。`browser-yield` 增加 StrictMode 冷开并发、相同目标共享在途请求、不同目标串行及普通恢复检查，旧实现先红：同一冷开产生两次原生 open（2 !== 1）。Mac 真 App 再次验证返回后冷开网页正常显示，标签数量不变。


### 工作区明确的 Git 状态（2026-10-22）

`FACE_ONLY=workspace-status npm run face` 聚焦现有 corners d 的正式工作区行，检查宽窄布局、无改动、缺失及不完整读取、有变化计数／操作、普通文件夹无状态与无时长，继续量既有 Git 状态色和选中行的对比度。旧实现先红：clean／unread／partial 的右上角都是空。该过滤入口复用原回归，不新建 Lab。

- `npm run file-handoff`：生产文件页的大文件出口、原文件系统打开、下载进度／取消／重试、离开页面与隐藏标签取消，以及附件一致性；仅替换原生 IPC 与系统面板边界。

- `npm run file-office-ui` 检查文件页和附件直接渲染 Office 文件、移除原来的预览切换，并覆盖本机未发送附件和移动端外部打开。Developer Lab 的 `office-preview` 检查排版、工具栏、搜索、缩略图翻页、Word 批注高亮及同一正文行共用连线、原位修订和时间戳、PPT 与 Excel 批注定位、Excel 工作表箭头切换及首尾状态、讲稿、缩放、系统复制及加密文件解锁。样例密码为 `khor-lab`。

- `npm run file-pdf-ui`：生产文件页与附件的原生 PDF 传输、自动打开、关闭重开及外部打开回退；禁止手机原生 PDF 回到 iframe 或 JS base64 预览副本。系统 PDFKit 的多页、缩放、旋转及页内位置另做 iPhone 验收。


### GUI 会话 AI Elements（2026-10-23）

`npm run ai-elements`：真实 App / ChatView 与可控 ACP 桥接边界；检查流式思考自动展开／结束收起、手动选择优先、键盘操作、工具更新保持展开与 ARIA 关系、无内容不显示折叠按钮、长路径及输出内部滚动、计划更新不覆盖收起状态、权限失败重试／防重复／原始 option ID 与服务端回答优先。覆盖宽窄屏 × 浅深主题及减少动态效果；检查工具单行摘要、统一图标尺寸、上游 CodeBlock 的差异行和已回答权限的紧凑记录。正常对话与长路径压力场景分别截图，结果用 `AI_ELEMENTS_OUT` 放到外置盘。`AI_ELEMENTS_HEADED=1` 可以在可见 Chrome 验收同一正式页面；不替代 iOS / Android / 桌面原生的输入法与滚动验收。


`npm run ai-elements:preview`：启动正式 App / ChatView 的本地可操作验收入口
`http://localhost:23776/?bridge=23776`，只替换开发桥接边界，提供组件、计划确认与
流式示例会话。不会执行命令或读取真实会话，不另建 Lab 页面。
AI Elements 采用 `radix-nova` registry 的 Trace / Message / Bubble / Item /
CodeBlock 等组件；Lucide 只允许集中适配文件导入，应用导航仍用既有字形。
来源、原始校验和及兼容改动见 `apps/gui/third-party/shadcn-ui/`。

`ai-elements` 另在正常动效模式检查思考、工具、计划、已回答确认的展开与收起
不超过 200 ms、实际完成及减少动态效果关闭动画。旧版先红：展开误用提示
保留时长 `--time-yield`，计算到 2000 ms；该 token 继续只用于提示保留。

2026-10-23 阅读与确认补充：同一 `ai-elements` 入口复用正式组件和可控协议边界，
检查展开后工具更新的标题位置、阅读历史时上方计划增高、流式展开后的末尾跟随、
请求正在提交／等待会话确认的区别以及等待期间不可重复发送。
差异模型检查真实行号、插入／删除／新建、EOF、空白／重复行、CRLF 与完整上下文
重建，界面检查相同行不标成新增或删除。原验收入口也提供可展开上下文和延迟确认。

### AI Elements 真实智能体接入（2026-10-23）

- `npm run ai-elements`：共享 ACP 投影、多块结果、显式清空、Claude 编辑产物、Codex patch 行号与原始补丁；宽窄 × 浅深、正常/减少动效、手动展开、历史锚点、审批等待/失败/回答。
- `npm run console`：khor 共用思考/工具/正文，批准拒绝与配置、回到底部按钮可点击、已读快照与历史不误读。
- `npm test --prefix apps/agent`：真实 Pi SDK 本机模型、MCP 与上下文恢复，思考/进度/失败映射。
- `cargo test -p khor-node --lib codexagent::updates::tests` 和 `khor_agent::updates::tests`：协议字段、输出/补丁/计划，持久显示压缩、上限与老记录兼容。
- `cargo test -p khor-cli --test cagent --test codexagent`：真实 ACP stdio 客户端与可控 Claude/Codex 子进程；不连接用户付费模型。
- `cargo test -p khor-gui-core --test khor_agent --test seen_snapshot --test console_receipts`：Rust → Pi → MCP → 持久记录、审批、停止、重启中断与已读边界。
- 本地 `npm run ai-elements:preview` 在同一个正式 App 中提供 Claude、Codex、khor 示例；不单独重写 Lab 组件，不执行系统命令。浏览器验收不能替代各平台原生输入、剪贴板与滚动验收。


### Pi 模型账户（2026-10-23）

`npm run pi-accounts` 挂载正式 KhorAgentSettings / PiAccountDialog，仅替换认证后的节点边界。检查 1280/390 × 浅深主题、提供商和模型搜索、独立账户默认／会话当前模型、回复期间切换、密钥提示、OAuth 设备码和关闭取消；真实 ChoiceField / TaskOverlay 保持有界推荐及可滚动内容。焦点落标题，避免前一层退出时夺走新层焦点。`subscription-import` 显式选择原额度查询模式，并继续覆盖订阅发现／重试／导入和窄屏布局。

原生 `pi_login_keeps_credentials` 验证 Pi 私有持久存储、账户默认迁移、Admin Key 隔离、取消及执行期间配置；`khor_agent_wire` 使用两台临时配对节点检查远程配置与密钥归属。`khor_agent` 集成回归验证当前回复／待批不变，下一轮使用新模型。独立 Bun 包在仓库之外验证 MCP／上下文恢复、OAuth 唤起／取消和免认证本地服务；不使用用户凭据，不调用付费模型。浏览器宽窄验收不代替 iOS / Android 原生登录与键盘验收。


### 手机甲板底距（2026-10-23）

`npm run dock-position` 使用正式 App 和现有隔离验收桥接，检查 iPhone 34 pt 安全区、无指示条、窄横屏、Android 手势／按钮导航、窄桌面窗口；列表留位、水平边距、会话甲板及真实 visualViewport 键盘升降。截图默认放外置盘，可由 `DOCK_SHOTS` 指定。`content-toolbar` 同时验证临时真实节点中的工作区、文件和网页使用同一基线。原生网页仍由现有 `native-deck` 从 DOM 读取位置，不另写 iOS 尺寸。

2026-10-23 药丸切换与会话总览：`content-toolbar` 在独立节点的正式 App 上新增切换到其他／当前会话后不展开内部内容、根药丸选中与长按预选的实际移动中间帧、预选未打开与取消、减少动态效果、嵌套药丸两枚完整宽度的跟手几何。旧版先在会话选择后仍显示内容底栏及选定药丸没有移动两处变红。保留原文件／网页导航、内容句柄和桌面工具条操作回归；原生 iPhone 的连续触控与 WebView 合成仍需真机验收。


### 会话输入与导航（2026-10-25）

- `npm run session-navigation`：直接运行正式会话扇形状态机与几何；首项即时预选、三档容差、循环、回中、取消、过冲刹车、边缘起手、紧凑布局和标题边界。
- `npm run session-navigation-ui`：仅替换数据源的正式 App；GUI 浮动玻璃输入、顶栏标签胶囊与正文端点留白、模型菜单、头像、终端／展开药丸、鼠标／浏览器触摸、取消与回中、草稿隔离、窄宽屏和键盘布局。浏览器模拟不代替 iPhone 握姿与系统键盘验收。


### 代码治理首批回归（2026-10-25）

| 入口 | 验证范围 |
|---|---|
| `npm run save-road` | 生产自动保存模块与真实内容摘要 compare-and-write 语义的隔离 fixture：内容回环、同编辑线排队、不同编辑线冲突、失败重试、丢弃在飞请求与新一代编辑、退出 flush。默认 `npm test` 同时运行；不写用户文件。 |
| `npm run scroll-lifecycle` | 生产 CommitPage、ChatView、MachineChat：菜单鼠标／触摸／键盘选取与 Escape、关闭后的目标和焦点；长会话键盘逐帧开合、输入框增高、新消息、历史阅读位置。默认可见 Chrome，`QUALITY_ENGINES=chrome,webkit` 另验 WebKit；`QUALITY_ONLY` 选择场景，`QUALITY_PORT`／`QUALITY_OUT` 隔离环境与证据。模拟 visualViewport 不等于 iOS App 键盘验收。 |
| `npm run test:interaction` | 顺序运行 `ai-elements` 与 `scroll-lifecycle`，覆盖本轮聊天内容和滚动／焦点交互。与默认模型／类型检查分开，不能用 `npm test` 代称已跑此入口。 |
| `npm run quality:preview` | 本轮隔离 Lab 开发服务；打开 `/lab/quality.html`。正式页面使用虚构会话与提交，手机通过同源 API 访问。它是人工验收入口，不是通过结论。 |

`gates` 仅核对入口与文档登记，不执行以上回归。证据需记录源码版本、浏览器、场景及未覆盖平台。


### 分层运行与持续集成（代码治理 Q-024）

- `npm run test:unit` 运行原默认集合中的快速模块/源码契约检查；`npm run test:types` 检查完整前端类型。`npm test` 仍先生成绑定，然后依次运行两层。
- `npm run mobile:static` 在任意平台检查移动入口、权限文案、主线程命令普查和参数契约，不调用 Rust 工具链。
- `npm run mobile:compile` 只检查 iOS 编译，需要 macOS/Xcode、已安装的 iOS target 和构建好的 dist；缺少条件返回失败。`npm run mobile` 先跑静态检查，失败立即停止，再检查 iOS 编译；两者均不代表真机交互通过。
- `npm run test:interaction` 运行 AI Elements 的桌面/手机两种主题，以及聊天滚动和提交跳转的生产组件回归。CI 使用 `QUALITY_ENGINES=chrome,webkit`；本地默认系统 Chrome，`PLAYWRIGHT_CHROMIUM_CHANNEL=''` 使用锁定 Playwright 版本下载的 Chromium。
- `.github/workflows/quality.yml` 在 PR 与 main 更新时执行 shell 执行器回归、agent 类型/测试、GUI 默认检查、移动静态检查和两浏览器交互检查。日志/截图作为 artifact 保存；release 复用同一工作流并等待检查通过。
- `python3 -m unittest discover -s scripts/tests -p 'test_*.py'` 检查脚本的失败传递和 dry-run 等行为，使用临时目录与替身，不安装、卸载或连接用户机器。

- `npm run lock-state`：真实 React hook 宿主中的锁配置刷新、请求乱序、PIN/系统解锁、跨窗通知与清理回归。只替换transport与时钟，不读真实锁配置；加入 `npm run test:interaction`。

原生 I/O 调度的轻量回归：仓库根运行 `node scripts/check-native-io.mjs`，Quality/scripts 持续执行。直接编译当前 CommandQueue/Connection，并原样提取 term_paste/paste，覆盖保序、关闭/重开隔离、锁等待期间取消与完成通知；依赖 rustc，不启动 Cargo。原生参数/ACL 与真实 GUI core TCP 用例另用 Cargo 执行，轻量脚本不替代它们。


`npm run editor-overwrite`：正式 FilePage/CodeMirror 的内容摘要 CAS 冲突覆盖回归，包含读期间继续输入、取消、丢弃、关闭/重开、切文件、二编辑线、残缺/二进制响应与采用磁盘内容后的再次保存；不写用户磁盘文件。加入 `npm run test:interaction`。默认 Chrome，`EDITOR_OVERWRITE_WEBKIT=1` 同跑 WebKit，`EDITOR_OVERWRITE_CHECK_DIR` 指定证据目录；CI 下载的 Chromium 沿用 `PLAYWRIGHT_CHROMIUM_CHANNEL=''`。


`npm run chat-poll`：真实 ChatView/React 与 api.ts，检查失败退避、结束停止、游标续接、成功/重连复位、隐藏与前台恢复、HTTP节拍、卸载与旧owner迟到结果。加入 `npm run test:interaction`；`CHAT_POLL_WEBKIT=1` 同跑 WebKit，`CHAT_POLL_CHECK_DIR` 指定每次请求时间与断言报告，`CHAT_POLL_SCENARIOS` 可选定场景，非法/空选择失败。传输与时钟为fixture，不能代替真正App/网络运行。


`npm run page-retention`：真实网页资源ledger与per-tab原生操作队列，控制native Promise测试迟到取得、多个集合owner、8活页LRU、StrictMode共享、失败与关闭重开。加入 `npm run test:unit`，`PAGE_RETENTION_CASES`选定自有场景名，空/未知/原型名拒绝。`npm run page-retention-ui`：真实BrowserPane/MachineWeb在React StrictMode和两引擎下检查清理；加入 `npm run test:interaction`，`PAGE_RETENTION_UI_OUT`保留报告/截图。native IPC为fixture，真实WebView/借网句柄数量另做App验收。


`npm run chat-drafts`：取消/失败草稿的tab owner与send token归属，检查关闭/重开、迟到回执、成功释放、同文不同token、多个session与稳定订阅；缩略图URL不转移所有权，大字符串共享。加入 `npm run test:unit`。这是状态模块检查，完整ChatView/附件与网络发送流程另验。


`npm run chat-cancel`：真实 ChatView/App 与 api.ts 的上传取消、HTTP admission/commit 区分、失败或未知回执、草稿和附件恢复、切 tab/关闭重开与过期 retry/cancel 回调归属回归。加入 `npm run test:interaction`；`CHAT_CANCEL_WEBKIT=1` 同跑 WebKit，`CHAT_CANCEL_CHECK_DIR` 保存报告与窄屏截图，`CHAT_CANCEL_SCENARIOS` 可选场景，空/重复/未知选择拒绝。transport、附件内容与 IPC 为隔离 fixture，不能代替原生 App/真实 host 链验收。


质量 CI 的 `windows-agent-process` 在真正 Windows runner 上运行 `cargo run --locked --manifest-path crates/node/tests/windows-process-harness/Cargo.toml`：生产 Job/管道后端的 argv/env/UTF16、创建时纳管、子孙、Drop 即刻终止、阻塞 I/O 独立取消与公共监督器首次 Stop 期限。macOS 的交叉 `cargo check` 只证明编译，不能替代该 job 的执行结果；本地非 Windows 运行 harness 会明确失败。


`npm run native-events`：生产hear与真实锁定Tauri SDK/core/event快照的注册/清理时序，Chrome/WebKit22组覆盖迟到eval、关闭owner、部分拒绝、重复cleanup、同event重装与web noop。加入 `test:interaction`，`NATIVE_EVENTS_CHECK_DIR`保存源指纹/资源计数；CI空 `PLAYWRIGHT_CHROMIUM_CHANNEL` 使用已安装Chromium。IPC时序由fixture控制，真实App的Rust listener与JS callback释放另验；不能由零unhandled推断所有资源释放。依赖更新须复核快照契约。


`npm run scroll-compose`：真实SessionScreen/Composer/useChatScroll与样式，Chrome/WebKit共36组检查稳定/更新消息引用的父重绘、长短草稿、阅读锚点、清空与宽度变化；测量不得缩小消息scroll range，不得遗留inline min-height或ResizeObserver错误。`COMPOSE_OUT`保存逐帧/源指纹（默认独立临时目录）；`COMPOSE_SCENARIOS=parent|transitions|all`选择32/4/36组，`COMPOSE_ENGINES`选引擎，非法选择拒绝。加入test:interaction；浏览器组件不冒充UIKit/Safari真实系统键盘验收。


`npm run native-helpers`：真实锁定SDK Window/Webview/PhysicalPosition/CloseRequestedEvent与owned adapter，双引擎38组检查精确target、页面onReady/过滤、窗口关闭prevent/异步owner退役、fullscreen在途查询、四drag订阅形状/部分失败/回滚、throwing peer。纳入test:interaction；`NATIVE_HELPERS_CHECK_DIR`保存源/资源报告，`NATIVE_HELPERS_SCENARIOS`支持严格选择。terminal-drop原业务门另验共享consumer异常隔离且诊断不包含路径。浏览器native runtime为真实SDK+可控IPC时序，OS窗口/拖放/真实App另验。


`npm run chat-replay`：真实ChatView与api.ts的成功/失败/取消回放提交边界，跨poll错误与结束、断连/重连/owner退役、成功空回放与live/普通control独立。加入test:interaction；`CHAT_REPLAY_WEBKIT=1`覆盖WebKit，`CHAT_REPLAY_CHECK_DIR`保存源指纹与报告（默认OS临时目录），`CHAT_REPLAY_SCENARIOS`严格选择。失败回放保留已知完整past，未完成片段不作历史；页面/console错误均失败。可控Tauri poll fixture不替代真实host/native链验收。
`npm run terminal-link-intent`：运行生产URL／OSC8／路径／触摸回调的意图与失败归属检查，以及tracked鼠标事件harness的点击独占、修饰键分流、拖动交还、取消和释放。已纳入test:unit；`check-terminal-link-gesture.mjs --baseline`使用发布基线规则及尚未接入的手势适配作先红对照。DOM传播／原生鼠标报告仍需真实App验收，不把Node EventTarget harness称为浏览器或PTY证据。

`npm run recovery-relationship`：生产药丸关系投影的健康／工作／结束／未知、持久intent、能力与进入时自动续接边界；已纳入test:unit。`npm run chat-recovery`同时使用真实TabStrip/PillNotice/DetailPane/RecoveryActions/IDB检查当前18组历史与恢复行为：进入即续接、后续退出不自动重开、紧凑行无重复动作、同请求核对、跨页面、目录选择与传输中rebind；固定传输不替代Node执行资格或Mac/iPhone真机。

### Session workspace content (round 3)

`npm run content-model` verifies first-tab initialization, rapid in-tab cross-type navigation, explicit New only, target/tab isolation and commit address/reload behavior. `WORKSPACE_CONTENT_DIR=<evidence> npm run workspace-content-ui` uses the actual WorkspacePane, original session TabStrip/ContentPicker and CommitPage with private in-memory node IO; checks history pagination, session commit/file/browser in-tab navigation, independent drafts after New, standalone preview/double-click keep, collapse and desktop alignment. It does not run a user session or prove native/phone behavior. Add `WORKSPACE_CONTENT_LAB=1` to keep that isolated fixture available locally. `cargo test --lib -p khor-node tabs::tests` covers durable renderer/address storage and existing tab mutation rules.

The same workspace-content UI gate projects native navigation events through the real desktop/mobile session browser: progress must show the issued estimate inside the complete pill and disappear on failure. The complete App Lab suite also runs this gate and tests opening its frontend inside a WebView-like runtime in Chromium and WebKit, requiring zero host IPC calls. These are controlled transport checks, not an assertion that a physical native WebView was exercised.

`TERMINAL_LINK_UI_DIR=<evidence> npm run terminal-links-ui` mounts the real xterm6 renderer with production path/link-intent/gesture providers and browser input. It observes opening intents and actual mouse-report bytes without launching a PTY or an external app. Checks URL/path/OSC8 plain and platform modifier clicks, no dual TUI mouse report, ordinary program input, drag, secondary click and platform forced selection. Native Mac uses Cmd and Option-drag; Ctrl-primary policy on other platforms remains covered by the event harness unless run there. This does not substitute for a real Codex TUI/iPhone acceptance.

## 第四轮补齐的检查入口

以下原有检查现在可通过 npm 名称调用；登记入口不代表已执行或通过。浏览器/原生依赖仍以各检查脚本为准。

- `npm run page-navigation`：`node scripts/check-page-navigation.mjs`。
- `npm run content-link-intent`：`node scripts/check-content-link-intent.mjs`。
- `npm run workspace-tabs`：`node scripts/check-workspace-tabs.mjs`。
- `npm run page-failure`：`node scripts/check-page-failure.mjs`。
- `npm run preview-refresh`：`node scripts/check-preview-refresh.mjs`。
- `npm run directory-watch-consumers`：`node scripts/check-directory-watch-consumers.mjs`。
- `npm run history-search-ui`：`node scripts/check-history-search-ui.mjs`。
- `HISTORY_SCROLL_UI_EVIDENCE=<私有验收目录> npm run history-scroll-ui`：正式 ChatView、分页读取与 TanStack 动态测量；Chromium / WebKit、宽窄屏分别检查分组回答和整条回答跨页，覆盖连续双向分页跨过缓存淘汰、逐帧文字锚点、真正末尾的流式跟随和视口缩高。只模拟有界历史 IO，不宣称替代 iPhone 原生键盘与触摸验收。
- `HISTORY_TOOLS_EVIDENCE=<私有验收目录> npm run history-tools-ui`：正式 ChatView 的历史工具摘要、按需目录与单项详情。Chromium / WebKit、宽窄屏检查局部装入时完整计数、折叠及展开目录不读取正文、详情重试和取消、独立重访缓存、媒体在滚离及前后台切换时连续读取、旧节点回退和 260 项目录分页；执行前后核对源文件指纹。
- `npm run history-reader` 验证分页、缓存、权限变化、滚动锚点、接管失败分类与脱敏、采样器生命周期和匿名统计。安装版流畅度另测。
- `npm run reading-fixtures` 在临时目录验证可写导入、长历史和第三方 ACP 测试数据。
- `npm run reading-report -- <trace.json>` 从匿名采样文件计算帧间隔和耗时。
- `npm run glass-material-ui` 在 Chromium 和 WebKit 对照相同内容更新时的材质重绘，复查缩放、主题、着色和按压。用 `GLASS_MATERIAL_OUT` 指定证据目录。
- `npm run navigation-pending-ui` 在 Chromium 和 WebKit 中验证快速切页、撤销和延迟加载。用 `NAV_PENDING_OUT` 指定证据目录。
- `npm run navigation-webkit-transport` 诊断请求被新导航替换时 WebKit 的行为。用 `KHOR_PROBE_OUT` 指定绝对输出目录。
- `npm run subscription-usage` 需要调试版 bridge。测试隔离配对设备的用量明细、离线缓存和切换设备时的迟到响应。
- `npm run glisse-native-proof` 仅供 Windows 隔离环境用 `KHOR_NATIVE_PROOF_OPTIONS` 和 `KHOR_NATIVE_PROOF_OUT` 核对测试窗口归属。
- `npm run glisse-powershell-input` 仅在 Windows 上比较测试输入的传递方式。用 `KHOR_PROOF_INPUT_OUT` 指定输出位置。
- `npm run page-loading-hook`：`node scripts/check-page-loading-hook.mjs`。
- `npm run attachment-view`：`node scripts/check-attachment-view.mjs`。
- `npm run kept-scroll`：`node scripts/check-kept-scroll.mjs`。
- `npm run file-refresh`：`node scripts/check-file-refresh.mjs`。
- `npm run draft-count`：`node scripts/check-draft-count.mjs`。
- `npm run key-row`：`node scripts/check-key-row.mjs`。
- `npm run journal-capture`：`node scripts/check-journal-capture.mjs`。
- `npm run history-find`：`node scripts/check-history-find.mjs`。
- `npm run file-merge`：`node scripts/check-file-merge.mjs`。
- `npm run page-viewport`：`node scripts/check-page-viewport.mjs`。
- `npm run draft-sync`：`node scripts/check-draft-sync.mjs`。
- `npm run browser-row-actions`：`node scripts/check-browser-row-actions.mjs`。
- `npm run workspace-refresh`：`node scripts/check-workspace-refresh.mjs`。
- `npm run session-link-routing`：`node scripts/check-session-link-routing.mjs`。
- `npm run directory-watch-hook`：`node scripts/check-directory-watch-hook.mjs`。
- `npm run content-workspace-return`：`node scripts/check-content-workspace-return.mjs`。
- `npm run journal-body`：`node scripts/check-journal-body.mjs`。
- `npm run session-follow`：`node scripts/check-session-follow.mjs`。
- `npm run wide-wrap-links`：`node scripts/check-wide-wrap-links.mjs`。
- `npm run workspace-history`：`node scripts/check-workspace-history.mjs`。
- `npm run field-dismiss`：`node scripts/check-field-dismiss.mjs`。
- `npm run key-row-ui`：`node scripts/check-key-row-ui.mjs`。 另验终端按键的有效触摸无兼容 click、取消／去重、扩大命中区和长按释放；真实 WKWebView／UIKit 由原生键盘 gate 验证。
- `npm run session-observation`：`node scripts/check-session-observation.mjs`。
- `npm run directory-watch`：`node scripts/check-directory-watch.mjs`。
- `npm run file-acceptance`：`node scripts/check-file-acceptance.mjs`。
- `npm run workspace-memory`：`node scripts/check-workspace-memory.mjs`。

- `npm run notification-banners`：临时通知的到期、去重、后台消费、静音、显式订阅、准确目标及仅元数据持久化。
- `npm run notification-ui`：真实临时横幅宽窄定位、可见后计时、触摸/悬停暂停、上滑关闭/短拖回弹/取消/不误点、同源合并、突发汇总、最近内容、减少动态效果、静音、准确目标与刷新后不恢复内容；node IO由专用Lab事件替代。

- `npm run khor-conversations-ui`：真实新建页与MachineChat，覆盖空/手工标题、创建丢响应原token重试、多会话历史及Stop归属、智能体自有命令补全/执行经对应Pi，不调用Khor CLI，命令全量替换/清空与输入提示，Chromium与WebKit在CI运行。 第六轮另验两会话分别输入未发送文本，真实 page.reload 后逐一恢复；内存Map旧实现已有效重现为空。

- `npm run list-scroll-ui`：正式 ListPane、SideList、scroll-edge 与下拉刷新。虚拟列表的 Home、End、上下移动同时验证真实焦点和固定标题／底部留白之间的完整可见位置；原有中段刷新、重排和过滤的阅读锚点断言保留。合成触摸验证原生纵向滚动开始后不夺回、反向时滚动层及几何稳定、系统取消不刷新，真实横向置顶/删除入口与下拉释放保留。Chromium/WebKit 边界证据不冒充 iPhone 连续拖动与滚动条实机验收。远端开发设 `KHOR_TEST_CHROME=1` 复用已有 Chrome；标准 CI 仍用锁定 Chromium。

- `npm run new-session-render-ui` 在 Chromium 和 WebKit 检查无关更新时控件保持挂载和测量次数，切换语言、尺寸与回调后交互仍有效。将 `NEW_SESSION_RENDER_OUT` 设为证据目录的绝对路径。
- `npm run new-session-choices` 验证已提交回调和新建偏好的每机器目录与启动方式、重开恢复、GUI/TUI与预设稳定ID、MRU顺序、编辑时不重排、存储失败与坏数据。已纳入 `test:unit`；页面机器切换和显式工作区参数另由真实组件回归覆盖。

- `npm run agent-commands`：ACP命令公告与普通文本隔离、命令全量替换/清空、输入提示保留、`/`与`$`精确调用、正文中光标替换／保留后文、选区与非法数据；另验文件查询的邮件隔离、路径语法、引号与字面值；ChatView与Khor共用解析和菜单，执行各自prompt。已纳入 `test:unit`。

- `CHECK_OUT=<私有证据目录> npm run agent-commands-ui`：现有本地 App Lab 的显式 `data=fixture`，在1200/390/320检查输入 `/`／`$` 后的首批命令公告、前缀过滤、键盘与点击补全、正文光标替换、不变文本的光标恢复、Escape保留草稿／编辑重开、不自动发送、带参数经普通 prompt、列表替换／清空、宽屏切换会话及重连、不同智能体公告隔离、待批时补全不代答问题、候选视口边界；显式`@`文件回退还检查失焦／重开、同父目录只读取一次、光标与引号路径、重复与父子去重、迟到／失败读取、原文与既有附件链路。还将75项候选截为50，在420px短视口检查菜单内部滚动与可见边界；文件项必须单行、文件／目录图标同尺寸、行高跟随tree-row。另验Tab进目录、Shift+Tab上一级、Enter引用、关闭／根目录归还焦点、多层空目录／失败路径／引号光标，以及目录箭头的鼠标／触摸进入和返回。文件系统边界使用隔离元数据，不遍历用户目录。Lab仅发布明确标记为示例的命令，不调用真实智能体或仿造其完整命令集。支持 `ACP_RUNNING_BASE` 指定本地入口；不自起构建，不进入快速迭代的全量测试。

- `COMMAND_COMPLETION_ONLY=1 KHOR_TEST_CHROME=1 npm run khor-conversations-ui`：只运行正式MachineChat的已公告`/`／`$`候选、显式`@`文件回退、正文光标替换、Escape／失焦不改草稿、编辑重开、不自动发送及原文prompt路由。额外检查远端机器身份、切换会话时旧home请求不继续列子目录、带空格文件名、目录替换已选子文件、迟到／失败请求、附件源引用不复制；不运行无关的新建／头像矩阵。

- `CHECK_OUT=<私有证据目录> ACP_LIVE_ADAPTERS=<JSON数组> npm run acp-live`：显式指定已安装的适配器`{label,command,args,expectedVersion,skillPrefix,env?}`，只在新建隔离工作目录和新会话中检查命令公告、临时技能、生产解析／补全及完整配置回执。`skillPrefix`对Codex为`$`、Claude为空串。默认不发prompt；另设`ACP_LIVE_PROMPT=1`才发一次短验证调用，会使用当前已配置的提供方。不会自动下载安装、读取／接管已有会话或加入默认门。私有回执含真实命令元数据，不提交仓库。会话支持close/delete时只清理本次新会话，进程只清理本次启动的组。它不替代运行中变更或原生App验收。

### Desktop update settings (R6)

`npm run updates-ui` renders the actual UpdateSettings component with the native transport boundary. It checks check/download/restart routing, blocked drafts, channel preference preservation, background progress and store/external/development ownership. It also checks visible native/IPC failure details, check/download/install retry ownership, failed companion selection persistence, and recovery after the first status read fails. Quality runs this group explicitly. It does not prove SDK installation or native health rollback. `chat-drafts` additionally checks live restart blockers, checkpoint refusal and unconfirmed sends.

- 移动列表滚动回归补充（2026-11-07）：`sticky-fade` 增加动画中内容更新保持归属；`list-scroll-ui` 保留取消、多指、刷新和横向行操作；Developer Lab 在完整 App 长工作区列表中使用 Chromium 输入管线检查连续反向拖动，在 Chromium／WebKit 的机器、会话、工作区列表中检查下拉期间内容更新不会改变容器高度、内容高度或标题内边距。独立对照探针用相同输入确认普通页面可滚，避免把自动化输入失败算作产品 red。

- 渐变边界回归（2026-11-07）：`sticky-fade` 补充四项视觉表面生命周期／写入检查；Developer Lab 的完整App列表检查增加0/1/3/52px与同指跨零点边界，记录原生mask、视觉mask与连续进度。`scripts/tests/test_lab_effects.py` 检查前端A/B覆盖隔离，HTTP测试验证模式与源版本标识；不会把这些检查称为实机流畅验收。Lab构建可在原生契约签名相同且来源为已通过可信Lab run时复用生成契约，否则正常生成并继续types/build检查。


### 操控点交接（2026-11-08）

`npm run session-navigation` 的 `session-navigation/control-point.mjs` 直接运行底部与GUI生产引擎，覆盖完整回退前禁止恢复、暂停期间无候选累积、保存离开位置、重新建立中立点、途中松手无动作。Developer Lab完整App同步量点/锚点/形变/候选状态并采集回退各阶段，保留两段入口和原5候选位；`deck-scrub`继续运行原横滑、节奏与反向回归。旧回退用例先在42432202501准确红，不通过缩短形变或放宽暂停断言绕过。


### 智能体能力读取与启动来源（2026-11-08）

- `npm run acp-setup`：内置与扩展接入标签、有限启动原因、不回显任意 stderr、未知原因兜底；已加入 `test:unit`。
- 完整 App Lab 的桌面/手机新建页：内置 Codex/Claude 读取成功状态、终端不发 ACP 设置、扩展失败原因和重试、请求沿所选机器；共用实际 NewSessionPage/AcpAgentSetup。fixture 仅模拟数据，不证明原生进程可用。
- 原生 `acp_management::tests` 与 `acp_process::tests` 验证内置路由、真实扩展 stdin/stdout 初始化、执行节点的凭证目录、失败清理和重试。桌面正式包包含独立会话宿主 `khor-server`。macOS 检查宿主在包内及复制至运行目录后的签名。真机验收包括本机和远端的新建、读取及会话持续运行。

### 添加机器的入口与配对方向（2026-11-08 Lab）

Developer Lab 的 `check-app.mjs` 运行 `dev/lab/pairing-checks.mjs`，从真实机器页 ＋ 验证就地 Khor/SSH 候选、两种弹窗入口、邀请与加入互斥内容、复制、失败保留输入、切换复用邀请、待批准与完成，以及浅深主题/桌面/手机/低视口可达性。二维码由正式 `qr::encode` 生成不可用于真实配对的示例凭据；fixture 不连接设备。浏览器检查不代表真机相机、系统授权或真实网络入网验收。

工作区三选一导航在所有视图保留同一宽度；session视图的左右边界分别对齐上方“筛选＋新建”组左边与搜索右边，三个槽位等宽。App Lab workspace检查先注入旧三槽本征宽度复现左侧偏差，撤除后检查两端、等宽和跨视图位置；覆盖宽窄屏与已有WebKit场景。


## Session 与内容同高分栏（2026-11-09）

会话条只列会话；当前会话的内容标签独立占右列的同高页头，不嵌套、不另加一行。普通会话与工作区内会话复用 SessionFrame，保留所有会话标签与同一个内容渲染宿主。导航、新建、关闭和返回只重排窗口内部，不自动改变原生窗口尺寸或位置，取代之前的自动扩窗约定。

`workspace-content-ui` 与完整 App Lab 检查两栏顶边/高度、非嵌套、工具栏可点及视口不变；工作区会话与普通会话都列入批末 Lab 验收。真实窗口外框不变仍需原生验收，浏览器视口与合成 IPC 不能独自证明。

### Main-window settings navigation (2026-11-09)

`npm run settings-navigation` (`node scripts/check-settings-navigation.mjs`) covers last-category restoration, stale or unavailable storage, and parity with native settings categories. Developer Lab `settings-checks.mjs` runs the actual App at desktop and mobile widths: a stable More navigation containing My Khor, grouped settings and utilities, selected accessibility state, leave/reopen/reload restoration, one page, unchanged viewport. The settings group itself keeps exactly the seven native categories. It does not claim to validate macOS native menu delivery or an iPhone keyboard. Native route changes require the native compile gate; manual review uses the same built App bundle.

### Workspace rename and drag movement (2026-11-09)

- `npm run workspace-move` (`node scripts/check-workspace-move.mjs`) checks real target resolution, workspace/machine scope, same-parent/self/descendant refusal, occupied names and root blank targets.
- `npm run workspace-move-lab` (`node scripts/check-workspace-move-lab.mjs`) checks finite Lab transport moves, subtrees, old-path removal, read/write caches and per-machine separation; it does not claim filesystem behavior. Both models run in test:unit.
- `npm run workspace-move-ui` (`node scripts/check-workspace-move-ui.mjs`) mounts production FileTree against a disk transport fixture in Chromium: actual file/directory drag, root blank, subtree expansion, refresh, callbacks, conflicts and server failures. Included in test:interaction and Quality GUI. Native Wry drag gestures still need real-App review.
- `python3 scripts/check-workspace-rename.py` runs verbatim native rename helpers/tests and the production SSH script. Source-only Macs may use only `--shell-only`; Rust runs remotely. The dedicated three-platform validation is recorded in docs/handoff/workspace-file-ops-20261109.md.

### System and custom text sizes (2026-11-10)

`npm run type-size` (`node scripts/check-type-size.mjs`), included in test:unit, checks independent interface/terminal system modes, system accessibility scale, preserved custom terminal points across mode changes, migration of legacy custom values, reload, and foreground/other-window updates to the real renderer callback. Developer Lab checks both sliders hidden in system mode, restoration of custom values, effective xterm font changes, pointer-specific visible knob sizes with independent hit areas, and settings titles matching row text size with bold weight only. Native Dynamic Type and trackpad gestures still need native review.

2026-11-10：`npm run key-row-ui` 同时覆盖共享 Khor 选择菜单（当前项焦点／分组／禁用／输入查找／内部滚动与边界／字体／多选）与智能体必填答案，以及320／390宽按键编辑、可逆主键／修饰键／连续步骤、固定完成栏。完整App Lab验证正式设置入口。

### 任务操作槽位（2026-11-10）

`npm run dialogs` 增加公共 `TaskActions` 的桌面右下／手机顶部布局、长标题不遮挡操作、草稿保留／丢弃、显式取消、不可取消写入、失败保留输入、断点切换 DOM 身份验证。与原有视口、长列表、目录补全与手势检查一起运行；Quality 的 settings 和 all 交互组均包含它。截图由 `gui-interaction-evidence/quality-dialogs` 保留。

## 安装图标与独立调校工具（2026-11-10）

入口 `python3 scripts/app_icon.py check` 检查共享参数与生成 SVG、安装图标的清单/哈希/
尺寸/颜色模式及 iOS/macOS 母图一致性。`npm test --prefix apps/gui/dev/icon-lab`
守外光向对侧透出、内外光独立和旧参数兼容；`python3 -m unittest discover -s scripts/tests
-p 'test_app_icon.py'` 守工具服务的文件边界和输入错误。CI `App icon` 额外编译 macOS
原生 catalog。调校台不属于 App 路由；独立包的 `npm run check --prefix apps/gui/dev/icon-lab` 运行 strict TypeScript 类型门，
`npm test --prefix apps/gui/dev/icon-lab` 运行纯行为测试。二者均由 `App icon` CI 必跑，
不增加产品 npm 脚本。界面从产品 token 获取颜色和字号，
光学图稿中的坐标和光色属于被编辑的素材。手机布局及安装后实际外缘仍需人工验收。

通知的`notification-ui`同时运行`check-native-notification-ui.mjs`，覆盖独立原生网页层重叠时使用可信原生承载、同一正式横幅内容及事件桥；仅替换IPC，不能冒称真实OS合成器已验证。


### 附件中的浏览器本地文件夹（2026-11-12）

`npm run attachments` 验证实际选中File对象的层级、空目录、与node/files.rs一致的排序及不触发暂存/发送；`npm run attachment-ui` 使用正式TermFiles、真实私有节点和字节暂存，覆盖逐层返回、预览原文件字节、临时副本回收、保持文件夹整项选择与移除。完整Quality显式运行模型检查，构建CLI/bridge后将attachment-ui加入实际交互组；它不替代物理手机目录选择器/键盘验收。
### App 安装图标（2026-11-13）

已有 `App icon` workflow 的入口是 `python3 scripts/app_icon.py check`、
`python3 -m unittest discover -s scripts/tests -p 'test_app_icon.py'`。
它验证原 07 参数/SVG、生成清单、尺寸/模式及两端母图字节一致；
macOS job 编译 macOS / iOS catalog、保留资源清单，并导出 Default / Dark 核验均使用深色图稿。
浅色版和按主题更换图稿已由用户取消。只需图标生成工具依赖，不触发完整 App 构建；安装验收另记。
规范唯一入口为 [App 图标规范](../../../apps/gui/src-tauri/icons/src/README.md)。


### 透明窗口中的浅色选中玻璃（2026-11-13）

完整 App Lab 的 `glass-selection-checks.mjs` 随既有 `dev/lab/check-app.mjs` 运行；`LAB_CHECKS=glass-selection` 可单独检查两引擎的导航和标签底色、前景 opacity、明暗背景实际像素响应，以及实色／深色控制组。透明浅深选中态均要求填充 alpha0（含非实色窗口100%），实色为1；明暗背景的实际像素响应超过40级，不能接受80%白色板的微弱响应。默认完整 Quality 同样包含它。需要既有 LAB_BUNDLE/LAB_REPORT，远端流程准备依赖与精确源码构建；不在 source-only 本机编译。SB 初始主题在 App 设置读取之前种入隔离夹具，重载中的浅深切换也纳入控制组。


`npm run ended-terminal`：正式 EndedPane 的真实浏览器验收，覆盖初次读取骨架、读取失败与重试、无保存内容、命令账本、终端快照、启动错误、刷新保留内容和迟到应答隔离。加入 test:interaction。`npm run chat-recovery` 的 `retained-remote-ended-shell` 场景另查远端 shell 从存活变为结束且本机没有结束元数据时仍保留原终端和最终输出，以及冷开的已结束 mux 不会重新附着。传输夹具不代替真实远端节点和原生 App 的运行验证。


### 会话液态玻璃（2026-12-04）

完整 App Lab 的 `LAB_CHECKS=liquid-glass node dev/lab/check-app.mjs` 沿用 `LAB_BUNDLE` 与 `LAB_REPORT`，默认完整检查也运行该组。`dev/lab/glisse-checks.mjs` 检查 Glisse 的实际控件、圆角边缘、草稿增高、材质重拟合时阅读锚点和视口不变、流式输出及降低透明度的聚焦态。窄屏中心像素检查覆盖黑底、白色代码块、密集中文和图片，测量三类前景文字的合成对比度、背景细节抑制与保留的颜色响应。先运行独立背景滤镜对照，不绘制滤镜的无头渲染器明确标记不支持像素验收。原生 iPhone / Android 的触摸、键盘、GPU 帧率和耗电，以及桌面各系统 WebView 的材质合成另行验收。

### Whole-App Glisse migration (2026-12-04)

The existing App Lab runner supports `LAB_CHECKS=settings-menus` for a focused1280/390px settings flow. It verifies actual Glisse Menu entries for plain config choices, notification threshold, terminal history and rich cursor previews, checked current values, current-value cancellation without saving, changed values persisting, Escape/focus and retained labels/descriptions. The f1abe200d baseline fails the native SELECT versus Menu assertion. Native OS pickers and full interaction matrices remain separate.

`node scripts/check-glisse-overlays.mjs --menus` selects the focused native-dialog menu portion: SDK/context-menu switches, rich choices, multi-select, subpages, visible SeatBar entries and destination focus. It leaves the later persistent-deck, general-sheet and full touch matrix for batch acceptance. `--webkit` chooses the available WebKit runner; Chromium automation does not certify native Safari.

`LAB_ORIGIN=http://127.0.0.1:<port> LAB_REPORT=<private-report> npm run menu-placement` checks source-relative menus in the actual frontend App. It refuses non-loopback hosts and verifies the Lab marker. Chromium/WebKit ×390/760/1280 cover SDK branch/permission in-place selection with checked current values, current-value cancellation, reopened selection, resting/content-sized menu widths, visible viewport edges, actual SDK action menus, model/permission/effort navigation, resize following, Escape focus return and retained drafts/transcript scroll. Nested native-dialog menu behavior also runs through `glisse-ui`'s overlay fixture; compact submenus stay on the parent menu's position with a Back action. The former source-coverage assertion is superseded by the2026-12-07 entry-preserving policy.

`npm run glisse-ui` checks actual SDK control and business facades, form/IME/ref/clear semantics, real native overlays and focus/cancel ownership, desktop/touch navigation and true scroll refs. Its Sidebar check verifies persisted resizing, controlled collapse, inert/focus and hidden-rendering gates, retained editors/scroll, unclipped menus and native-window fallback. Tooltip coverage verifies native overlay ownership and dismissal; browser-yield separately checks suppression over a native webpage. `npm run glisse-optics` preserves the historical sparse/resolved WebKit DOM-lens experiment at DPR1/2/3 in isolated in-memory builds, including guarded ESM/CJS patch fixtures. Its Safari regression covers the former opaque-color/hidden-action defects and whole-face versus rim ownership. Neither check requires or modifies a patched installed SDK; installation and Vite use the published package. The opt-in `KHOR_GLISSE_HEADFUL=1` runs the optical probe in a headed browser; no native iPhone acceptance is inferred. Findings and native limits are in `docs/glisse-migration/WEBKIT.md`.

`LAB_ORIGIN=http://127.0.0.1:<port> LAB_REPORT=<private-report> npm run glisse-native` verifies unified C in the actual frontend App: Chromium/WebKit ×390/DPR3 and1280/DPR1 ×light/dark ×conversation/long workspace list. Native blur and the rim remain, no drawing canvases or SVG displacement filters appear, old Lab URL flags cannot re-enable refraction, and scrolling/portaled menus retain the editor and draft. The conversation fixture must contain successfully loaded images. The old default fails this gate before the policy change. Headless checks do not certify native iPhone pixels or gesture performance.

`LAB_ORIGIN=http://127.0.0.1:<port> LAB_REPORT=<private-report> npm run glisse-hierarchy` checks the actual pinned frontend App (or the standard Lab preview on23918 when origin is omitted). It refuses non-loopback hosts and verifies the frontend Lab marker before interacting. Chromium/WebKit ×390/760/980/1280 cover quiet action ownership, one shared group material, icon/control/touch geometry, retained drafts and intermediate-width content-toolbar collision/containment. Workspace coverage also checks the branch's glass, left edge/control scale/Back axis, both rows' outside edges, equal destination seats and consistent glyph scale. Build/serve the isolated frontend Lab using the existing source-only route first; this command never starts a native host or connects to live devices. Baseline928a5d98c fails the quiet-copy assertion in all four widths;008ad21f2 fails the added branch-glass assertion. Corrected-source evidence is recorded in the migration state.


`LAB_ORIGIN=http://127.0.0.1:<port> LAB_REPORT=<private-report> npm run search-layout` checks search in the actual frontend App (loopback and Lab-marker guarded). Chromium/WebKit at390/760/1280 verify title/list geometry, aligned textual Cancel, conditional clear/focus, candidate selection by pointer/keyboard, IME Escape, multiple tokens staying on one row, reachable caret, cancellation focus return and viewport/dock avoidance with internal suggestion scrolling. The8de4db682 baseline fails all3 Chromium widths because the computed suggestion position is relative. `menu-placement` now requires complete source containment on all four edges, with the source boundary taking precedence when it is closer to the viewport than the preferred margin.


`LAB_ORIGIN=http://127.0.0.1:<port> LAB_REPORT=<private-report> npm run menu-expansion` verifies adjacent entry-preserving menus in the actual frontend App (loopback and Lab marker required). Chromium/WebKit at390/760/1280 cover visible controls, repeated-trigger cancellation, outside gestures not activating content, menu switches, menu width caps, stable layout, SDK/clipped-sidebar menus, independent Back/composer and Escape focus return. The31792fc42 baseline fails the390px adjacency assertion before the implementation change. `WIDTHS=390,1280 ENGINE=chromium` selects a focused iteration.

`LAB_ORIGIN=http://127.0.0.1:<port> LAB_REPORT=<private-report> npm run menu-interaction` verifies the shared menu font, pointer/touch row heights and corner scale, frame-by-frame root-menu paint counts during SDK→rich switches, visible entries, dismiss-only outside clicks, one-tap explicit navigation, rapid physical pointer reactivation, renewed focus/Escape and the actual machine/session/quota header menus. The2833c59ea baseline fails font/row/corner checks and paints both the old exiting SDK menu and the new rich menu. Native overlay checks additionally exercise SDK and rich context menus in the owning dialog, SeatBar adjacent entry visibility and destination focus. Existing placement/search/hierarchy checks remain required for these shared components.

The local expansion gate also hit-tests every New row against adjacent header controls; the narrow working baseline fails because a later workspace band covers its second item. Navigation checks open More then activate a peer tab with one physical click, require the menu to close and retain the new tab's focus, and keep the existing Escape-return/native-chrome paths.

`glisse-hierarchy` 的桌面浏览器回归通过 `dev/lab/browser-sidebar-checks.mjs` 操作真实 App：无网页时再次选择浏览器仍保留共享顶栏／空态和恢复入口，打开新页后折叠只影响侧栏，原标签宿主与地址区继续可见。该检查沿用当前命令，不另启一个 gate。

同一检查使用 `dev/lab/navigation-selection-checks.mjs` 验主导航品牌色。桌面在 GUI 页头比较主导航与内容标签的顶边、高度、有效圆角、均衡底色及选中底；手机在工作区列表读取实际可见的底部导航。SDK 的可访问标签在静止选中时有意透明，检查必须读取真正绘制的着色副本，并避开预热用的隐藏副本。

### 图片标注的定向验收（2026-12-06）

`LAB_CHECKS=image-annotation node dev/lab/check-app.mjs`：真实 App 的宽屏预览 Modal／窄屏全屏看图、标题旁／右下角的图标操作、预览保存的原始字节、宽屏编辑 Modal／窄屏不增加弹层的原位编辑、未修改时直接取消、官方26种工具入口、单一取消/完成动作与独立下载、属性提交、撤销/重做、双指缩放、导出、草稿附件重开、原图保持、会话草稿和显式发送，以及工作区到 Khor 会话的交接。它是开发迭代的定向检查，不要求每次运行完整 UI/原生矩阵。

`LAB_CHECKS=annotation-transfer node dev/lab/check-app.mjs` 定向检查加入草稿后的预览关闭、自动回到接收会话、原图的干净入口、独立标注副本和会话文件底栏收起。


`MESSAGE_ATTACHMENTS_EVIDENCE=<私有目录> npm run message-attachments-ui` 使用正式UserChatMessage、AgentTranscript、附件入口和资源查看器，隔离API夹具，在1200／390宽度验证含正文的单个资源和路径点击直接预览、多个及混合附件先展开、无正文的单个附件直接显示内容、目录未列出的已知图片通过文件元数据回退读取、ACP文字与图片共用消息、关闭与页面错误。现有unit中的 `node scripts/check-message-authors.mjs` 同时验证消息ID、完整源记录及不跨消息／缺失片段合并。开发只运行相关检查；不替代原生文件选择器、Safari和完整发布矩阵。


`LAB_CHECKS=settings-layout node dev/lab/check-app.mjs`（沿用 LAB_BUNDLE / LAB_REPORT）定向检查设置宽窄屏、浅深色、原位快捷键子页、保存／舍弃／返回、Toolbar、目录文案及本机存储。`LAB_CHECKS=file-insets node dev/lab/check-app.mjs` 定向检查三种真实 Office 在会话顶部工具栏下共用底边，两者也已纳入完整 App Lab。迭代时可直接调用相应 helper 对实时 Lab 验证，不要求构建或跑完整矩阵。


2026-12-08 最新：既有 `settings-layout` 验证设置复用主侧栏、更多高亮、根页无多余返回、窄屏层级、快捷键保存／舍弃、分类切换确认及搜索 Escape；`destination-segments` helper 同时验证品牌选中墨和 SDK 原有镜片。迭代仍只调用定向 helper，不运行完整矩阵。

## ACP v1 运行中输入（2026-12-08）

`CHECK_OUT=<私有证据目录> ACP_RUNNING_BASE=<本地 App Lab> npm run acp-running` 使用正式 App 和显式 `data=fixture`，检查宽屏及390/320触屏下的运行中配置与完整回执、立即追加、斜杠命令排队、编辑／取消、切换页面保留、正常结束后发送、未知回执不重试、待批输入与旧宿主降级。它不启动真实智能体、不接管会话、不自起构建，也不进入快速迭代的全量测试。

`chat-drafts` 同时验证排队草稿的内容、附件、窗口所有者和回执归属；Rust 的 ACP configuration、GUI runtime-input wire 与 core chat::io_tests 验证真实协议、宿主和传输。原生 native_io 参数同源转发，原生编译／平台矩阵另验。


- `npm run session-import`：会话导入的正式来源模型与传输所有者。验证完整身份、可继续／只读／已导入路由、独立分支、最近时间排序、同名工作区不合并、安装清单的精确 ID、同来源查询合并、跨机器独立请求、错误来源拒绝，以及消息摘要排除思考／工具内容并遵循实际消息边界。
- `npm run session-import-environment` 运行正式 App、Rust bridge 与独立临时用户目录。覆盖空环境、只有历史、CLI 无 npx、ACP 列举与只读能力、手动登记的非内置智能体。检查发现、逐条预览、批量只读导入、重启重读及防止重复导入。只生成模拟历史和命令行程序，禁止拦截接口填充发现结果。依赖当前构建的 dist、debug 下的 khor 和 bridge 及 Playwright Chromium。
- `CHECK_OUT=<私有证据目录> npm run session-import-ui`：正式 App 的侧栏导入，在1200/390/320宽度与深浅主题验证进入不新建任务标签、机器选择、All／当前智能体及菜单底部计数一致、第三行独立刷新、图标分段与搜索、按目录折叠／最近平铺、同名条目、唯一只读预览且无输入区、不导入或接管、窄屏返回保留查询、跨筛选批量选择、导入转换当前预览标签、运行中只读且不隐式分支、失败反馈、离线不展示旧发现、2000条会话虚拟滚动和实际控件的 branch 同款材质。使用现有本地 App Lab 的 `data=fixture`，不读真实账号、不启动智能体、不自起构建。后端对应的 `session_import::tests`、`observation_read::tests`、ACP `session_catalog` 与 shared GUI `command_tables` 由远端 builder 运行。本轮未运行完整发行验证。

- `CHECK_OUT=<私有证据目录> npm run new-session-sidebar`：使用现有本地 App Lab 的隔离夹具，验证侧栏配置不创建空标签、取消保留原标签、标题行图标分段、机器／目录／启动／名称／高级／创建的顺序、名称传参与重试令牌、空名称和预设回退、IME 不误提交、GUI／Terminal 启动方式分组、MCP 校验及仅当前智能体读取能力。验证机器菜单左侧固定勾选栏与右侧元数据、操作组无勾选缩进、GUI 保留明确登记的任意 ACP 项、未安装默认项不冒充可用、且无命令管理、地址栏同高的字段、深浅主题的补全菜单厚磨砂和 portaled 目录选择、成功后才打开正式身份。fixture 只生成内存回执与隔离终端，不执行真实命令；不能替代下个 RC 的真机创建／登录验证。

- `CHECK_OUT=<私有证据目录> npm run machine-add-ui`：实际 App Lab 的1200／390机器添加页面。SSH 主机可见、宽于端口、无横向溢出，数字端口过滤及认证切换后表单保留；本机配对字段只读且只有框内复制、复制后勾选并恢复、加入网络仍可输入。剪贴板为浏览器内测试替身，不覆盖系统剪贴板；不提交 SSH 连接或安装任务。
- `CHECK_OUT=<私有证据目录> npm run subscription-discovery-ui`：现有 App Lab 的1200／390／320宽度下，额度 ＋ 直接显示识别到的订阅；验证默认本机及具体机器筛选、机器＋厂商头像、搜索与手动连接后返回的筛选保持、机器／刷新／搜索／登记同高、独立动作居中、刷新／搜索的实际 SVG 与会话导入逐档等大、搜索展开／聚焦／Escape 清空收起、未登记默认名称及识别／登记共用表单字段、唯一滚动所有者、重新识别、失败不假装零结果、切换机器后的迟到回复隔离、选择及保存前返回零写入、保存失败保留／重试、已添加只读打开和同 ID 重复导入、不新增任务标签／Modal。仅隔离夹具，不读取实际订阅凭据；完整原生验证留到 RC。
- `CHECK_OUT=<私有证据目录> npm run quota-register-ui`：额度 ＋ 在原侧栏显示发现页，经「连接账户」进入统一表单，不再有互斥类型选择，无 Modal 或新增任务标签；1200／390宽度下验证唯一滚动所有者、模型后补查询和查询后补模型保留同一 ID、订阅 mock 的发现／保存前零写入／保存导入／重复导入及额度窗口、模型／查询独立多选、认证菜单不含用途或查询来源、New API 按产品名搜索／地址必填／同密钥复用、OAuth 不作 API Key 复用、独立 admin 查询、第二阶段失败重试不重复账户或认证、已有登录与模型认证保持同 ID、查询空值提示、提交时返回禁用、拒绝后重试与选定远程凭据归属。过滤候选在收起时不闪出其他提供商。所有写入落在隔离内存夹具，不发送真实密钥或创建真实账户。完整原生与真实提供商验证仍留给 RC。

- `CHECK_OUT=<私有证据目录> npm run choice-presentation-ui`：在现有隔离 App Lab 的1200／390宽度验证 Menu 与 Combobox 主字体一致、短菜单无滚动条预留且左右 inset 相等，并按帧检查普通选择／权限菜单的高亮移动、内容宽度、scrollHeight 与阅读位置；不代替真机 GPU／触摸延迟验收。
- `CHECK_OUT=<私有证据目录> npm run content-path-combobox`：以真实 ContentPathField／PathField／Combobox 和目录 IO 夹具验证 portaled 目录、机器候选不触发外部关闭，目录 Enter 与机器切换沿原调用边界，真正点击外部才退出。未使用的懒加载目录选择器在此隔离；其真实浏览由 new-session-sidebar 覆盖。

`new-session-sidebar` 另覆盖 Khor 账户／模型在桌面窄侧栏与触屏的纵向排列；带头像 Combo 的实际垂直中心与统一字段材质继续由 `new-session-sidebar` 覆盖。

- `CHECK_OUT=<私有证据目录> npm run field-glass-ui`：实际 Lab 中390／1200 × 浅深主题的输入框、Combobox、选择器入口、返回及主页玻璃共用底色／SDK finish；模拟不支持透明度媒体特性时仍保持基线；菜单独立模糊、减少透明度停止模糊及高对比描边保留。原否定媒体查询在390深色先红。模拟兼容性，不宣称 WebKit 或真 iPhone 已验收。


- CHECK_OUT=<私有证据目录> npm run account-batch-ui：1200／390／320 实际 Lab 中，内嵌登记不提交、预览不提交、明确导入后才新增账户。
- CHECK_OUT=<私有证据目录> npm run account-batch-flow：同列表混合多选、识别组折叠、失败后保留勾选、模型成功后取消／重试沿用 ID、共享密钥、跨机器筛选和实际保存位置、发现失败、退出丢弃及迟到预览。quota-register-ui／subscription-discovery-ui 共用此新版流程。原生单元及 peer preview 用例为下个 RC 的必验项，浏览器夹具不代替它。


- CHECK_OUT=<私有证据目录> npm run focused-navigation-ui：实际 App 的390／430下，额度折叠／预览返回满宽，额度导入／会话导入／新建的无导航及返回恢复，真实主页搜索字段的焦点与模拟软键盘隐藏／关闭恢复、阅读留白及捏合缩放区分。此门不替代真实 iPhone 键盘、原生 contentOffset 与中文候选验收。

- CHECK_OUT=<私有证据目录> npm run page-address-actions：既有 App Lab 的会话／独立浏览器地址编辑，390／430、Chromium／WebKit检查框内清空与光标、焦点移至清空按钮后的键盘激活、外侧取消及再次编辑的原地址；通过既有 viewport 模拟键盘几何，不代替 iPhone 原生触摸。browser-yield 检查编辑期间原网页隐藏／恢复及原生句柄保留。

- CHECK_OUT=<私有证据目录> npm run embedded-path-ui：实际 App 的390／430／1200、浅深色及 Chromium／WebKit。位置药丸内的路径和机器选择无第二层 SDK Input／Glass，内层无底色／阴影／模糊，输入高度跟随药丸；路径补全保持编辑，门户候选保留菜单材质，独立表单的 PathField 仍有 SDK Input。content-path-combobox 继续检查目录／机器候选不被当作点外部。

  同时检查路径框右侧可编辑空白的实际 input 命中、文字光标及点击聚焦，长文本给下拉按钮留位；无下拉的机器输入也没有无效边距空条。不能用外壳光标样式代替原生输入命中。

- npm run lab-root-paths：有限 Lab 树的本机、Linux、macOS、Windows、iOS、Android 根与祖先；空路径仍为目标 home，未知路径／树外文件和写入不被放行。npm run launch-paths 检查根分隔符语法。embedded-path-ui 同时验证只输入 `/` 后出现根候选并可 Tab 进入。

- CHECK_OUT=<私有证据目录> npm run composer-edge-ui：实际 Lab 的 GUI、待批与 Khor 会话，390／430／1200／1600及 Chromium／WebKit；宽屏输入框与 Sidebar 底边对齐，多行草稿底边保持固定，窄屏保留原留白并覆盖模拟键盘开关，宽屏模拟外部附件占位保留间距。观察通知落定后无 pageerror／ResizeObserver 循环警告。不替代 iPhone 的真实键盘与原生附件验收。

- npm run glisse-inventory：静态 JSX 迁移清单，按组件／来源统计调用点；加 `-- --json` 输出完整位置。它不证明运行时覆盖或交互正确。
- LAB_ORIGIN=<冻结版 Lab> LAB_REPORT=<私有证据目录> npm run legacy-deck-flow：保留迁移早期甲板新建页的历史回归，用对应冻结版本检查嵌套搜索遮挡、IME、字段和甲板几何。现行新建已进入侧栏，此历史检查不作为现行验收；当前交互使用 new-session-sidebar、content-path-combobox 和 glisse-ui 的相应检查。


`npm run mermaid-lifecycle`（`node scripts/check-mermaid-lifecycle.mjs`）用生产 MermaidBlock／串行资源所有者，控制库绘制回执，在两引擎检查并发同源合并、离开后排队取消、64项与8MiB UTF-16 payload缓存驱逐、当前结果复用、主题和SVG清理。加入md；原有check-md继续使用真实Mermaid检查关闭围栏、颜色与内容安全，库替身不代替实际布局性能。MERMAID_LIFECYCLE_OUT保存结果。缓存预算包括主题／源码key与SVG文本，不等于DOM／GPU或进程RSS上限；已经开始的库绘制不强行中断。

`CHECK_OUT=<private-report> npm run windows-browse-ui` checks production FilesPane and PopupButton in Chromium/WebKit at390/1200, light/dark: canonical Windows directory/file navigation, parent paths, and36 long branch choices with no label overflow or overlapping rows. IO is fixture-backed; real Windows list_dir and installer lookup tests run in khor-node.

This check is part of the normal Quality GUI interaction group. The native desktop matrix also runs `agent_fleet::`, `files::tests` and `session_import::stored::`, including isolated desktop-history discovery, preview and read-only admission with no CLI installed and unchanged source bytes.

`REGISTERED_ACP_ONLY=1 QUALITY_ENGINES=chromium,webkit npm run khor-conversations-ui` checks the production NewSessionPage with two explicitly configured ACP routes absent from installer inventory, including colliding display labels, exact initialize/create identities and an unconfigured default excluded. `npm run acp-setup` covers choice/recents identity; `agents::tests::explicit_acp_routes_are_distinct_from_shipped_installation_defaults` checks the authoritative registration fact without starting an agent.

`npm run frontend-async-lifecycle` also runs `check-shell-readings.mjs`, `check-shell-navigation.mjs` and `check-update-preparation-lifecycle.mjs` (Node 22.19+). Production hooks/commands/controllers use controlled transport, scheduling and native reply boundaries: stale read/refresh rejection, latest-focus announcement, bounded timers, whole-command editor admission, delayed navigation ownership, and update nonce isolation. Each script accepts `--legacy` for its fixed RC43 baseline reproduction. These checks do not establish native rendering, GPU performance, installed multiwindow updates or physical iPhone behavior; the executable and manual candidate checklist is in `docs/code-quality/RC43-FRONTEND-ACCEPTANCE.md`.

`check-session-link-routing.mjs` now executes the production SessionLinkScope and composer-handoff events rather than matching the removed App.sessionHome callback. Its nine checks preserve exact file/URL/line and session identity, ShowFile source-machine ownership, independent workspace/retained scopes and current-directory ownership; `--drop-session` is an in-memory negative control that must fail. It also runs under frontend-async-lifecycle. TypeScript is the existing GUI devDependency; native navigation remains separately verified.

`npm run acp-independent -- <private-manifest.json> inspect` 检查隔离智能体的 ACP 握手和会话列表。用 `preview` 验证只读回放。`continue` 仅适用于已获授权且已确认原宿主退出的可丢弃会话，会实际发送请求。此项须单独执行，凭据、历史和结果保存在私有目录。完整步骤见 [ACP 验收说明](../../code-quality/RC43-ACP-ACCEPTANCE.md)。

`npm run acp -- --startup-only` 与完整的 `npm run acp` 在 1482 和 390 像素宽度运行完整应用。空白会话只有认证方式声明时，不显示启动记录、登录失败或原始消息导出。明确认证失败时保留原草稿、显示错误且不发送消息。重试登录成功后清除错误，在同一会话发送一次并核对历史。测试使用模拟传输回执，厂商账号登录单独验收。
