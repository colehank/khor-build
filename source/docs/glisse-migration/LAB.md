# Lab 验收路线

当前实时入口为本地 `http://127.0.0.1:25000/?scene=codex`。负责人2026-12-06再次明确授权 Aliyun 转发后，同一实时 Lab 已经由 `101.200.80.77` 的鉴权入口开放；完整访问链接只保存在私有 `aliyun-forward/live-receipt.json`，不写入仓库。固定验收 `http://127.0.0.1:24998/app/?scene=codex&sample=previous` 与只读快照服务独立保留。本次仅恢复这一个实时入口，旧转发和 Turing 不重启。

## 开发与验收分开（2026-12-05）

- **实时开发**：`http://127.0.0.1:25000/?scene=workspaces`，`scene=codex` 查看对话。直接运行 `feat/glisse-app` 工作副本的 Vite／React Fast Refresh；保存界面或样式即可看到更新，不以构建、提交或完整测试为前置条件。保留浏览器标签页以持续反馈；更改模块边界或状态结构时允许刷新，不能承诺所有修改都保留组件状态。
- **固定验收**：`http://127.0.0.1:24998/app/?scene=workspaces`。由指定的干净提交构建；`/lab/runtime` 核对版本，不随实时开发自动漂移。一个交互方案稳定后运行针对性检查，再更新此入口，避免把每次微调都变成验收发布。
- **迭代检查预算（负责人再次确认，2026-12-05）**：未确认的功能／样式先即时呈现在实时 Lab；每次只做类型检查和本次改动的一处针对性冒烟。不在每轮微调运行全套层级、跨浏览器／多尺寸矩阵或 palette 等综合门，不把它们作为反馈前置。用户确认一批方案后再统一做完整验证；发现的问题记为下一轮工作，不用反复全量测试替代用户验收。
- **合并与发布**：小步提交到功能分支。用户确认一批交互后，整理提交、检查相对 main 的完整改动并执行所需集成／Quality 检查；按已确认范围合并与发布。开发预览、提交和产品发布是独立步骤。

本机开发服务的可重启入口为 `/Volumes/disk0/Khor/caches/tmp/selected-session-lab.nZtO1K/glisse-app-assessment/live-lab.mjs`，PID／源码路径记在同目录 `live-serving.json`；Vite 本身仅监听 loopback，沿用隔离夹具与只读历史快照。Aliyun 的独立鉴权代理通过 SSH loopback 转发到该服务，支持同一来源的 HMR WebSocket；普通 HTTP 预览沿用旧入口的 Web Crypto UUID 兼容补丁。固定验收服务及快照工作进程继续独立运行。

## 建议顺序

1. **机器与工作区**：切换导航、重复点击收合列表，拖动桌面侧栏宽度，滚动长列表，再打开「更多」和添加菜单。确认菜单不被侧栏裁切、列表位置保留。
2. **设置**：操作开关、数字步进、滑块、分段选择和普通下拉；再试带预览的光标、字体等选项。检查浅深主题、键盘方向键、Esc 和焦点回程。
3. **GUI 会话**：编辑长草稿，打开权限与模型／推理选择，展开两个附件、移除与重试。展开附件和打开菜单时，草稿、输入框位置与阅读位置应保持。
4. **流式响应与长历史**：观察中间回答、工具预览和停止按钮；停止后保留待发送草稿。离开最新位置、加载历史，再回到最新，检查消息连续性。
5. **任务弹层与持久面板**：打开表单、修改后取消、保留／放弃，再打开会话的文件与网页。检查底部手势、关闭、中文输入，以及返回时的编辑和滚动状态。
6. **窄屏**：检查导航、输入框和菜单是否越界；试头像长按候选、新建和全部会话。减少动态效果后，操作和状态仍应清楚。

主场景可通过 `scene=devices|workspaces|gui|stream|plan|terminal|quota|browser` 切换。`machines=60` 提供较长列表。真实历史快照保持只读，普通交互使用隔离夹具，不连接真实模型或执行命令。

## 本次重点：栏与连续操作

2026-12-07：会话内工作区的 branch 行左右边界应与上方位置工具栏一致，第一行目录紧接其下；切换文件／历史并缩短窗口后不得重新出现工具栏高度的空隙。工作区主页的标题和树应是连续的一块侧栏材质。`LAB_CHECKS=workspace-chrome` 验证这几处几何与滚动归属。桌面草稿附件查看器现在顶部显示返回、文件名和操作，不再有底部文件甲板；窄屏仍保留甲板。单图外框按图片尺寸收紧，标注继续在原窗口切换。

在工作区切到会话页，打开搜索，点击候选并清除，再打开分支菜单与新建会话。
检查候选上缘完整可点、同级浮层互斥、列表位置与输入光标稳定。以390和430
窄屏检查目标机器／目录／名称与启动方式外框等宽、取消与创建等高。
对比GUI会话头、Term／新标签页、内容及历史栏的返回、胶囊高度和间距；
调整窗口高度后不应出现座位独立伸缩或胶囊塌陷。

## 本次重点：Safari 滚动材质

当前 d2635d6d8 将中心交回原生背景模糊，画布只保留折射边缘。用连续缓慢滚动、快速反向滚动和拖动滚动条，检查正文经过标题／输入框时有无整块滞后或果冻感；再停在密集文字和图片上检查小矩形底、像素格与异常串色。macOS 静态检查已做，iOS27 和连续手势感受仍须实机复验，不能用静态截图代替。

## 已知平台边界

605bd603b 修正的颜色分类与隐藏内容裁切保留；当前版本已撤去整面画布合成，恢复原生实时中心。macOS26.6 Safari26.6 已检查浅深列表、菜单和真实对话，复现位置的标题小矩形底与导航异常泛红已消失。保留均衡玻璃、折射和原有边缘。iOS27 的旧版截图问题需要用此新版复验；桌面 DPR1 与自动化 DPR2/3 不能替代手机实机。`refraction=off` 仅作 Lab 显式对照。

自动化 Chromium／WebKit 验证交互、状态与 DOM 生命周期。当前自动化 WebKit 不绘制原生 CSS 背景模糊，截图不能替代 iPhone Safari、原生窗口与软键盘的视觉验收。组件接入覆盖和原生折射验收分别记录在 COVERAGE.md、STATE.md 与 WEBKIT.md。

## 当前菜单批次（2026-12-06）

实时入口 `http://127.0.0.1:25000/?scene=gui`：先试权限、模型与推理子页、Esc 与草稿，再到 `scene=workspaces` 试筛选、多选、更多、分支和新建。文件操作、Office、来源机器、字体及终端动作使用同一 Glisse 菜单实现。行右键仍保留确认与异步失败信息。只做了类型与局部桌面冒烟，等本批交互确认后再运行完整矩阵与集成检查。

## Aliyun 实时验收恢复（2026-12-06）

产品提交 `d417698fa`。私有入口目录 `/Volumes/disk0/Khor/caches/tmp/selected-session-lab.nZtO1K/aliyun-forward` 保存 `live-gateway.mjs`、`live-relay.py`、`live-receipt.json` 和 `live-public-evidence.json`。本地鉴权代理仅监听25004，SSH control 为 `/Volumes/disk0/Khor/caches/tmp/glisse-live.sock`，远端 relay 为 `/root/khor-glisse-live/relay.py`；PID 与实际源版本以私有 receipt 为准。关闭时只停止这三个 owner，不影响25000、24998和只读快照服务。

公网检查确认无凭据返回401，完整入口可加载真实会话快照和新附件代码；GUI 的 HMR 实际收到更新，已输入草稿保持，浏览器无异常。此入口随功能分支开发实时变化，尚未合并 main。完整跨引擎矩阵和原生手机视觉验收不以这次网络冒烟代替。

## 本机真实机器与额度（2026-12-06）

实时入口已按负责人要求启用本机真实只读数据：`?scene=devices` 查看机器及指标，`?scene=quota` 查看账号额度和用量。机器身份、头像、连接与读数由正式 Khor 的现有读取 API 提供；账号密钥和原生网页凭据只留在本机代理。Aliyun 完整鉴权链接仍以私有 receipt 为准，刷新原链接即可导航查看。

真实数据预览拒绝机器／账号修改，读取失败显示真实不可用状态；不以夹具数值补足。需要继续试完整编辑／发送交互时，在 URL 增加 `data=fixture` 回到原有隔离夹具。常规固定验收未开启 `realData`，数据行为不变。

实时 launcher 从私有 `aliyun-forward/local-data-source.json` 读取现有本机 Khor 网页凭据，通过版本化 `dev/lab/local-read-source.mjs` 的固定读取白名单提供 `/__real_data/*`；该文件不向浏览器暴露。缓存只保留64个短期读取，机器/指标2秒、额度/身份5秒、用量30秒；并发请求共用进行中的读取，额度/用量自身的官方缓存继续有效。Khor 网页端口或凭据变化时更新私有来源并重启实时 launcher，不修改正式 Khor 或旧快照服务。

## Image annotation review (2026-12-06)

会话文件阅读跟进（2026-12-07）：草稿展开列表末尾的「继续添加」应进入输入框 ＋ 的同一面板，原有文件、文字与发送位置保留。打开四行文本，停留并缩小窗口，右侧滚动条不得持续变短；关闭再打开仍稳定。上传或从文件页打开 docx／pptx／xlsx，应实际绘制页面。实时开发服务已补齐共享 Office 依赖的 worker 资源访问。`LAB_CHECKS=session-file-preview` 是这组问题的针对性检查，不替代本批最终的完整验证。

Use `http://127.0.0.1:25000/?scene=gui&data=fixture` for the inline image and a writable isolated composer. Open the image, choose 标注, use the upstream tool palette, then choose 加入草稿 or the upstream export tool. Message text belongs in the conversation composer. `scene=workspaces&data=fixture` exercises the shared file renderer; image annotations there choose a conversation before staging. The public authorized entry accepts the same scene/data parameters. Fixture mode is for the writable demonstration; the normal profile continues to use real machine/quota reads and read-only snapshots.

宽窄屏均在当前查看器／文件页内切换编辑，不再叠加编辑弹窗或在背后留下可见原图。先缩放／平移再标注，取消后应回到同一预览位置；真正有修改才确认放弃。宽屏的原预览 Modal 会为工具栏调整高度，全页文件编辑仍在自己的内容区；加入草稿继续关闭源预览并交接会话。

窄屏标注原位使用浮动操作：左上取消，顶部中间缩放，右上撤销／重做／保存；底部一行放左侧选择／删除及常用工具、更多和右侧加入草稿。「更多」保留完整26种标记，属性面板仍由原编辑器提供。空间不足时常用组内部横滚，顶部缩放可移到顶部第二行；宽屏仍使用原版工具栏。

看图／标注浮动控件现在明确恢复全局均衡玻璃，透明全屏任务不再触发面板内控件的减淡／无模糊样式。标注画布延伸到工具栏背后；放大图片可检查底部是否连续。Notes 入口已移除，说明写入图内文字或会话正文。

按负责人当前临时决定，窄屏编辑的原 marker.js 图标／官网链接收进「更多」菜单末尾，显示原图标和 marker.js 文字，底栏外不再显示。负责人之后向作者确认署名方式；这不表示已取得署名安排的许可确认。底部工具继续保持一行。

宽屏编辑保留图标形式，放在原工具栏的撤销／重做按钮右侧。

`LAB_CHECKS=image-annotation node dev/lab/check-app.mjs` runs the targeted full-tool/document/draft flow. During rapid iteration do not run the broad UI/native matrices unless the owner requests batch acceptance. Annotation documents are local IndexedDB data; attachment drafts keep their existing in-memory lifecycle. A browser refresh can reopen the saved editable image annotation, but does not restore unsent file objects.

标注交接跟进：点击「加入草稿」现在直接关闭原图预览并回到接收会话；原图的入口恢复「标注」，已编辑版本从草稿附件继续打开。同一原图可以生成互不覆盖的标注副本。`LAB_CHECKS=annotation-transfer` 检查这条交接行为。

标注面板已移除整块额外底部控件。原图始终是新的标注起点；加入草稿时自动保存可编辑状态，从附件继续编辑。原版下载工具仅导出图片，不修改已有草稿或聊天文字。

## Confirmed attachment transfers (2026-12-08)

Use `http://127.0.0.1:25000/?scene=claude&data=fixture` for the writable flow. @ browses only the execution machine; preview/return keeps the same query, Tab enters, Shift+Tab returns, Enter selects. + opens a separate selection task: choose local files/folders or another device, then Cancel or Confirm. Selection alone moves no bytes. The current path pill sits above the tree on wide screens and below it on narrow screens. Confirm starts the selected per-file jobs and returns to the composer. Expand the attachment pile to compare each progress/cancel action with its inline link; sending stays disabled until all receipts arrive. A first boundary delete highlights a link, the next removes/cancels it. Completed files show their actual execution path; local references and completed files do not show a transfer-destination footer. The Lab transport is explicitly synthetic; the production shared transport is checked separately on the builder. The existing Aliyun entry forwards this same HMR source without restarting services.


## Agent session import page (2026-12-08)

Use `http://127.0.0.1:25000/?scene=list&data=fixture`, open the session list's ＋ → 导入. This opens a dedicated import tab (a full page on narrow screens), not an overlay. Choose one machine, optionally filter an agent, then use recent histories or exact workspace groups. Each history has a read-only preview button. Preview leaves the source list untouched and does not add a Khor session; Back restores the query. The primary Import action opens the actual admitted history in the same tab. Running external sessions import read-only; creating a branch is an independent explicit action. Already imported histories remain visible and reopen without another admission.

The isolated catalog includes Claude, Codex, a custom agent and an unsupported source to review loading/error and ownership distinctions. The installed production paths prefer an advertised ACP read interface; exact shipped Claude/Codex launches can reuse the existing native transcript reader when that interface is absent. Neither listing nor preview loads/resumes a provider session. Unknown lifecycle stays unknown; this Lab does not prove a real-account takeover or a native release build.
