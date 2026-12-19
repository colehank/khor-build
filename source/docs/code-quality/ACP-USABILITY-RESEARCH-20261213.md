# ACP 实际可用性对照研究（2026-12-13）

## 结论与证据等级

本轮沿「发现/配置 → 新建/导入 → 阅读 → 发送 → 运行中操作 → 等待确认 → 取消/断线/重启」继续审查。重点是实际使用能否闭环，不是列更多 ACP 功能。Khor 产品基线仍为 **`7277017a498ce8256ad34a2ff1fa2592e8ded6e4`**（PR #49，含前序修复）；本轮只保存研究，不修改产品，不启动真实 agent、不登录、不发送、不接管会话，不进行本机编译或安装版替换。

证据分三级：**源码确认**表示能定位条件和调用链；**已有测试**表示相关测试源码存在，不代表本轮已运行；**真实验收待补**表示必须用实际 adapter/安装版验证，不能由静态代码或 fixture 代替。下文给出静态重现条件，不把它们写成已经跑过的红绿测试。

关键结论：已有运行中设置、输入回执、队列和草稿恢复机制值得保留；目前仍存在一个会直接禁用正常发送的认证判断，以及回执超时收敛、关键测试接线等缺口。**仅把恢复顺序改为 load-first，还不足以保证整个应用好用。** 上轮的[索引登记、只读与运行控制分离研究](ACP-CLIENTS-RESEARCH-20261212.md)继续有效。

### A. 新确认的阻断项：提供登录方式不等于尚未登录（P0）

实际链路：

1. Khor `open_one` 从 initialize 的方法列表计算 `needs_login = !hello.auth_methods.is_empty()`，创建/加载会话成功后仍返回该值。[lib.rs](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/acp/src/lib.rs#L1261-L1277)。
2. Host 把该值作为 agent facts 发给界面。[gui_host.rs](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/gui_host.rs#L1541-L1553)。
3. ChatView 的 `canSend` 要求 `!facts.needsLogin`，空会话还显示需要登录。[发送条件](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/views/ChatView.tsx#L1668-L1675)、[空态提示](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/views/ChatView.tsx#L2219-L2227)。
4. 当前 shipping Codex adapter **2.13.0** 的 `getCodexAuthMethods` 无条件至少提供 API-key 登录方式，并不查询当前是否已登录；initialize 总会使用它。[方法列表](https://github.com/agentclientprotocol/codex-acp/blob/71ac83e8f1cef0ebf2d9d4187c534c8005ac2dd2/src/CodexAuthMethod.ts#L72-L87)、[initialize](https://github.com/agentclientprotocol/codex-acp/blob/71ac83e8f1cef0ebf2d9d4187c534c8005ac2dd2/src/CodexAcpServer.ts#L954-L985)。

因此，经这条 ACP adapter 路径，即使用户已认证、session/new 成功，也会被错误标成 needsLogin 并禁用发送。这是客户端判断错误，不是“Codex 不支持 ACP”；不能扩大成所有走原生 shim 的 Codex 会话都有相同结果，也尚未做真实安装版复现。

规范把登录方法、当前认证状态和实际 `auth_required` 错误分开。无状态能力时可以尝试 session 操作并处理真实认证错误；未知状态不应凭方法数量判未登录。[官方认证规范](https://agentclientprotocol.com/protocol/v1/authentication)。Zed 的状态预检只在明确 Unauthenticated 时转登录，成功打开后进入 AuthState::Ok；具体源码见后文第 7 节。

修复合同：方法列表只决定能提供哪些登录入口；已成功打开的会话可以发送。认证状态可由协商后的 auth/status / status update 提供，真实 AuthRequired 则进入需要登录状态；未知状态单独保留。登录/凭证刷新不自动重发之前结果不明的 prompt。**最低回归必须经过 Khor Host facts 和真实 ChatView，不能只证明 adapter 的 session/new 成功。**

### B. 运行中交互测试已有，但未接常规 Quality（P1）

仓库有 `acp-running` 脚本，真实 App Lab 覆盖 running config、clamping receipt、steering、slash queue、编辑/取消、切页保留、unknown delivery 不重发、待批期间独立输入，以及 1200/390/320px 几何。[脚本](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/scripts/check-acp-running.mjs#L14-L64)、[npm 入口](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/package.json#L39)。

本轮搜索 `.github/workflows`、`scripts` 与 package scripts 后，仅找到 npm 定义，未找到常规调用接线；Quality 的 interaction gates 也没有这一项，`test:interaction` / `test:unit` 没有间接包含它。[常规 gates 与 scope 分流](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/.github/workflows/quality.yml#L656-L675)、[npm 套件](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/package.json#L122-L124)。这不否定此前单次手工/focused 证据，而是指出后续提交可漏跑该合同。

`acp-live` 脚本使用显式二进制，检查真实 initialize/new/commands/配置回执，并可选发隔离验证 prompt；它不走 Khor Host+ChatView，不能发现 A 的 facts→禁用发送错误。脚本也不等于无模型查询：只有未设 `ACP_LIVE_PROMPT=1` 时不发模型 prompt。[真实协议检查](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/scripts/check-acp-live.mjs#L64-L105)。

修复合同：把稳定、隔离的 App Lab 运行中交互检查接入相关改动必跑的 Quality，并保留失败证据；真实版本冒烟另外验证当前 registry pin。修改政策时同步改“首次恢复优先 resume”的旧测试，不能为保持绿色继续固化错误默认值。[旧测试](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/acp/tests/conversation.rs#L16-L29)。

### C. 设置超时后的晚确认无法自然收敛（P1）

`useConfirmedSetting` 在 20 秒后清 pending、保留 retry 并显示错误；相关回执只接受当前 pending token，值同步分支又只处理 non-correlated 请求。Host 的 control 上限为 120 秒。于是一个 correlated 设置在 21–120 秒间成功时，设置列表可以已经更新，晚回执却被忽略，失败 banner 仍存在。[前端 hook](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/hooks/use-confirmed-setting.ts#L6-L30)、[Host 超时](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/gui_host.rs#L1075-L1090)、[设置确认与 canonical state](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/gui_host.rs#L1915-L1935)。

修复合同：分别记录等待、结果未确认、明确拒绝和最终确认。超时不写成已生效，也不把已经晚到确认的值永远画成失败；旧 token 只可结算自己的请求，不能结束更新的请求。若 provider 正常归一化目标值，仍以返回的完整 settings 为准。需要覆盖 20 秒前、20 秒后、120 秒后、用户期间再次设置和切会话这五类时序。

### D. 编辑已有命令时，补全被整段文本的空格关闭（P2）

`commandWord` 验证 `/` 命令时检查整段 text 是否含空白，而不仅是光标所在命令词。对 `/co 后续任务`，把光标移回 `/co` 后，仍因后面的空格返回 null。既有首词编辑不能正常获得候选。[实现](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/lib/agent-commands.ts#L23-L43)。

修复合同：按当前选择区间识别第一词，完成时保留后面的参数和光标；不自行解析或吞掉 opaque agent 命令。官方 slash 合同是广告候选后把命令作为 prompt 内容发送，候选可动态更新。[规范](https://agentclientprotocol.com/protocol/v1/slash-commands)。对 Zed 已知 built-in 的拆分行为只能在有对应合同的命令上借鉴，不应通用拆分所有 provider 命令。

### E. 补问表单存在 schema 与显示细节偏差（P2）

前端把 required 数组一律要求至少选一项；后端正确区分属性是否存在与 minItems，所以 `required: ["choices"]`、`minItems: 0`、`choices: []` 是后端可接受、前端不能提交的组合。URL 模式只显示 host，没有提供完整目标 URL 供用户核对。[前端](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/components/AgentInteraction.tsx#L13-L32)、[后端校验](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/acp/src/interaction.rs#L33-L55)。

修复合同：校验遵从 requestedSchema，required 不擅自等同非空，minItems/maxItems 等约束给出字段级提示；不合法输入保持同一个问题可修正。URL 模式先显示完整地址与突出域名，用户明确打开；accept 表示同意交互，不代表外部授权已经完成。[官方 elicitation 合同](https://agentclientprotocol.com/protocol/v1/elicitation)。该 URL 是 agent 提供的交互地址，不作为日志收集内容。

### F. 后台活动与持久化范围需要诚实表达

**子智能体：** 当前官方 v1 已有可选 subagents 合同，要求客户端宣告并处理 child session 身份、消息、权限和状态；不是简单数工具条目。Khor 当前 client capabilities 仅宣告 session 的 config boolean/compaction/notices 与 elicitation，未宣告 subagents，已核对的前端也没有对应 child 路由。不能把未知画成「0 个运行中」，更不能仅打开 capability 位而不实现隔离。[规范](https://agentclientprotocol.com/protocol/v1/subagents)、[Khor 握手](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/acp/src/lib.rs#L1184-L1186)。后台 terminal 数量也需要 provider 的明确报告，普通 execute tool 不等于仍在后台运行的进程。

**保存范围：** Khor 文本草稿有 localStorage 与复制存储，重启后 submissions 变成 unconfirmed，不是完全没有持久化。[恢复](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/lib/replicated-drafts.ts#L45-L61)、[存储接线](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/hooks/use-session-draft.ts#L5-L18)。但 runtime queue 在 Host 的 VecDeque，附件 ComposerFiles、尚未确认的完整 ChatDraft payload 在前端 Map。这些路径证明切页面可保留，不证明应用崩溃后附件/队列全部恢复。[Host queue](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/gui_input.rs#L36-L58)、[完整提交草稿](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/lib/chat-drafts.ts#L21-L28)、[附件状态](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/lib/composer-files.ts#L1-L15)。应分别验收切页、webview reload、Host 退出、App 完整退出、异常终止；复用现有持久存储及提交身份，不另建平行数据系统，也不为了恢复而自动重发不确定工作。

## 已有正确机制，应保留并完善

- 配置选项不被 inTurn 一概禁用，前端保留 agent 确认值；Host 在独立 setting gate 中处理并回传完整设置。标准配置本来就允许 idle / generating 期间设置；当前轮还是后续轮生效依具体 provider 合同。[规范](https://agentclientprotocol.com/protocol/v1/session-config-options)、[UI](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/views/ChatView.tsx#L1580-L1634)。
- 即时追加只有明确 injected 才消耗输入；恰好无运行轮时按 promptRequired 回到 Host 正常队列；未知回执不自动重试。[协议桥](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/acp/src/lib.rs#L525-L561)、[Host 接收](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/gui_host.rs#L1720-L1737)。这是经确认的私有 steering 合同，当前只允许已知兼容 adapter；未知 agent 可以显式排队，不能把它冒充为标准 ACP 的通用即时投递。
- 队列有 token、条目和字节预算，编辑/取消有明确操作；排队未显示成已发送消息。斜杠命令及待批时降为本轮结束后发送，而不是假称工具调用结束即能插入。[Host 输入](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/gui_host.rs#L1987-L2006)、[UI](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/views/ChatView.tsx#L2329-L2336)。
- 权限请求与结构化 elicitation 已分开；回答校验后才移除请求，错误答案不消耗待答问题。Stop 会取消待定 elicitation。[回答](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/gui_host.rs#L1885-L1897)、[取消](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/gui_host.rs#L2054-L2073)。不能为了支持自由输入，把一条普通聊天消息当作工具授权响应。
- 草稿完成以带 token 的回执为准，未知结果保留恢复入口，不将 HTTP admission 当模型已接收。[草稿结算](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/lib/chat-drafts.ts#L99-L149)。

## 下一轮实施与验收顺序

先修 A 的认证阻断和上轮首次恢复策略，再接 B 的常规测试。随后修 C 的晚确认收敛及 D/E 的编辑交互，最后补可明确承诺的持久化、子智能体与后台状态。每一项做可复现失败 → 最小修复 → 集成验证，不以扩大产品白名单代替通用能力建模。

| 用户路径 | 放行条件 / 必须保留的行为 | 证据要求 |
| --- | --- | --- |
| 已登录但仍提供登录方式 | new/load 成功后可输入并发送，状态未知不误拦 | 真正 Host facts → ChatView 流程；至少一个未知自定义 ACP ID |
| 需要登录 / 登录失效 | 明确真实 AuthRequired，原输入保留；登录成功可继续 | 鉴权状态、方法清单、操作错误分别覆盖；不自动重发旧工作 |
| 首次导入后打开 | 真实旧 user/assistant/tool 历史可见，来源身份一致 | 完整 replay / 私有 read 与 Journal 集成，不能只检查列表有条目 |
| 运行中输入 | 队列、即时投递、停止后发送各自有语义；恰好 turn 结束时仍只发一次 | scripted subprocess + App UI；注入/noRunningTurn/unconfirmed 三种回执 |
| 运行中切模型/权限 | 可提交；显示已确认值与等待状态，归一化/拒绝/迟到可收敛 | 20s 与 120s 两侧边界；后发请求与旧回执隔离 |
| 待批与结构化问题 | 权限选择和单选/多选/自由字段独立；坏答案可改；Stop 后旧卡失效 | 表单 schema 边界、URL 明确同意、导航重连与代次隔离 |
| 断线 / 取消失败 / Host 崩溃 | 本地等待有终点，远端不确定仍明确；不重复执行、不清最后完整历史 | 正在写出/已接收未确认/正在产出/刚完成四种中断点 |
| 草稿/排队/附件 | 明确保存范围；失败保留可恢复内容，完成附件路径属于执行机器 | 切页、reload、正常退出、异常终止分别验证；不据内存保留宣称跨重启 |
| `/`、`$`、`@` | 广告命令动态更新；首词回改保留尾文；@ fallback 不冒充 provider 原生工具引用 | 光标/IME/键盘/触屏及预览返回；不吞参数和文件身份 |
| Mobile / Windows / macOS | 输入键盘不挤导航、菜单操作不穿透、滚动不中断编辑；列表/设置/会话连续切换仍可操作 | 实际安装版与目标系统，不只 headless fixture；保留录屏/性能轨迹与失败日志 |

现有 Quality 的 PR #49 产品基线 run **48992537051** 在本轮只读查询时仍为 in_progress，因此不把它计为通过。[运行记录](https://github.com/colehank/khor/actions/runs/48992537051)。本轮没有重跑产品测试，也没有获得实际 Windows / iOS / macOS 的新验收结果；报告完成不等于“已经确保所有环境好用”。

---

## 外部客户端源码证据

本节只核对固定 SHA 的实际实现，不依据 README 的功能宣传作结论，也不重复上一轮外部会话索引与导入研究。没有构建、启动 agent、鉴权、打开真实会话或修改产品。以下“支持”表示对应源码路径存在；不表示本轮已完成真实 CLI、网络或安装版运行验证。

固定基线：Zed 稳定 v1.32.0 `53049128656d3c46bf910399794d78b2ae83c10e`；AionUi `e108b6b56b1a6eb99a00904878d0582f657b2908` 与其固定 AionCore v0.2.2 `47e66d0d151123e973b3fd1e77afcb5671b3f8c5`；Happy-agent `6269f791ecba826295b28be5a0438ef37b474ea1`。本轮下载的额外文件仅为这些 SHA 的源码，缓存位于 `/Users/zgh/Library/Caches/khor-code-quality/recovery/acp-clients-20261212/`。

### 1. 运行中继续输入：排队、停止后发送、当前轮 steering 是不同操作

| 客户端 | 已证实的实际路径 | 不能扩大解释的边界 |
| --- | --- | --- |
| Zed | Generating 时普通 Send 把解析后的内容放进队列并清空编辑框；队列默认 `steer: false`。自动发送要求前台活动已确认 Idle 且内容未在加载。Send Now 先等待 cancel 完成，cancel 失败恢复队列项。 | Steer 在此 UI 只对 native thread 呈现，通过 native `set_end_turn_at_next_boundary` 实现；不能算成所有外部 ACP agent 的 midturn 接口。 |
| AionUi | 根据 `supports_midturn_delivery` 决定 Busy 中能否直接发；不支持时普通发送提示仍在工作，用户可明确 Add to queue。支持者 Send now 先出队再发送，失败恢复到队首；不支持者先 stop 再 promote，等 runtime gate 允许后 drain。 | AionCore 的通用 ACP backend 明确 `supports_midturn_delivery: false`；Claude/Codex 原生后端的即时输入能力不能归给通用 ACP。 |
| Happy-agent | `AcpSession` 可选 `steer` 分支让原 prompt 继续被读取，下一次 run 将新输入交给当前轮；未接收的新输入 defer 到 prompt 结束。没有 steer 时停止当前轮，再在后续 run 恢复。 | `steer` 是可选连接接口；默认 `acpConnectionSpawn` 返回原 SDK `ClientSideConnection`，未装额外 steer 实现。本轮没有证明任意标准 ACP agent 能走实时 steering，也未核对 Happy desktop 完整发送 UI。 |

Zed 证据：[普通发送与排队](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view/thread_view.rs#L2222-L2260)、[队列默认值](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view/thread_view.rs#L2960-L3004)、[native boundary 与确认 Idle](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view/thread_view.rs#L3097-L3152)、[cancel 后发送、失败恢复](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view/thread_view.rs#L3171-L3224)、[native-only Steer UI](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view/thread_view.rs#L5978-L5988)。

Aion 证据：[能力分流、显式排队](https://github.com/iOfficeAI/AionUi/blob/e108b6b56b1a6eb99a00904878d0582f657b2908/packages/desktop/src/renderer/pages/conversation/platforms/acp/AcpSendBox.tsx#L421-L502)、[Send now 与失败恢复](https://github.com/iOfficeAI/AionUi/blob/e108b6b56b1a6eb99a00904878d0582f657b2908/packages/desktop/src/renderer/pages/conversation/platforms/acp/AcpSendBox.tsx#L743-L777)、[通用 ACP backend 明确无 midturn](https://github.com/iOfficeAI/AionCore/blob/47e66d0d151123e973b3fd1e77afcb5671b3f8c5/crates/aionui-session/src/backend/acp_conn.rs#L279-L296)。

Happy 证据：[可选连接接口](https://github.com/slopus/happy-agent/blob/6269f791ecba826295b28be5a0438ef37b474ea1/packages/happy-providers/sources/protocol/acp/AcpConnection.ts#L15-L25)、[运行中 steering 分流](https://github.com/slopus/happy-agent/blob/6269f791ecba826295b28be5a0438ef37b474ea1/packages/happy-providers/sources/protocol/acp/AcpSession.ts#L213-L280)、[接收或 defer](https://github.com/slopus/happy-agent/blob/6269f791ecba826295b28be5a0438ef37b474ea1/packages/happy-providers/sources/protocol/acp/AcpSession.ts#L389-L428)、[默认 transport](https://github.com/slopus/happy-agent/blob/6269f791ecba826295b28be5a0438ef37b474ea1/packages/happy-providers/sources/protocol/acp/impl/acpConnectionSpawn.ts#L58-L92)。

**可借鉴行为：** 界面明确区分“等下一轮”“停止后立即发送”“当前轮接收”；能力未知时不能只因输入框可编辑就点亮 steering。停止请求已发不等于可以立刻发下一条；需等待后端确认。已出队但未成功提交的内容要恢复，并保留文件和会话引用。

### 2. 运行中 model / mode / config：请求成功不等于已经生效

**Zed。** 通用配置控件调用 `set_config_option`，read-only 时禁止变更。收到错误向用户展示；保存为以后默认值的，是 agent 返回的 config options 中实际值，避免把被拒绝或归一化的请求存成默认值。ACP v1 实现发送 `session/set_config_option` 后，用 response 的选项替换缓存并通知 UI。这条路径没有以 Generating 全局禁用配置；但源码不能证明所有 agent 都接受中途切换，也未在此路径建立 Aion 式“下一轮才生效”的显示合同。[配置提交与默认值](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/config_options.rs#L1204-L1244)、[v1 response 更新](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_servers/src/acp/v1.rs#L229-L251)。

**Aion。** 前端 `setConfigOption` 防并发写、重启中禁写；`pending_next_turn` 表示请求已接收但尚未支配当前轮，保留旧 observed snapshot，同时记录 pending target；只有 observed value 匹配才当作已经生效，单纯 `command_ack` 不算成功。pending 会在之后 agent snapshot 报告目标值时消除。这个区分有后端语义：其 `mode_switch_effect` 说明 native Claude 中途模式切换会排到下一 prompt，native Codex 设定影响后续 turns。此行为依赖后端，不能对普通 ACP 硬编码同一答案。[前端 pending/observed](https://github.com/iOfficeAI/AionUi/blob/e108b6b56b1a6eb99a00904878d0582f657b2908/packages/desktop/src/renderer/hooks/agent/useAcpConfigOptions.ts#L359-L418)、[后端模式生效合同](https://github.com/iOfficeAI/AionCore/blob/47e66d0d151123e973b3fd1e77afcb5671b3f8c5/crates/aionui-session/src/capability.rs#L103-L115)。

AionCore 还有一个有价值的实现细节：短 config RPC 使用有界超时，但超时时保留底层 SDK request 的存活，避免 drop request 导致整个 ACP 连接被拆掉、连带正在执行的 prompt 被取消。这是隔离配置失败与对话执行失败的具体参考；不是声称 Khor 也存在同一 SDK 行为。[超时隔离](https://github.com/iOfficeAI/AionCore/blob/47e66d0d151123e973b3fd1e77afcb5671b3f8c5/crates/aionui-ai-agent/src/protocol/acp.rs#L441-L505)。

**Happy-agent。** 在新 prompt 前按 profile 把 model/effort/permission 选择映射到 agent 广告的 config ID；不存在的选项、未提供的值跳过，已应用值不重复写，response 后再缓存。继续存活 turn 的分支跳过 `applyOptions`，所以该文件不能证明 model/config 能对当前轮立即生效；也不能据此证明完整 UI 是否承诺了即时切换。[配置映射与值校验](https://github.com/slopus/happy-agent/blob/6269f791ecba826295b28be5a0438ef37b474ea1/packages/happy-providers/sources/protocol/acp/AcpSession.ts#L587-L615)、[新 prompt 与继续 turn 的分流](https://github.com/slopus/happy-agent/blob/6269f791ecba826295b28be5a0438ef37b474ea1/packages/happy-providers/sources/protocol/acp/AcpSession.ts#L213-L229)。

**可借鉴行为：** 每个选择至少表达 observed/current、requested/pending、失败原因；只有 agent 证实后的值可持久成当前值。失败不应把 selector 乐观停留在目标值，也不应连带销毁健康的生成连接。何时生效要来自后端合同，不能凭 model/mode 控件位置推断。

### 3. 权限等待与结构化选择：不是同一种请求

**Zed。** 会话事件把 ToolAuthorizationRequested 与 ElicitationRequested 分别通知为“等待工具确认”和“等待输入”；两者都有独立完成事件。v1 transport 实际声明 elicitation form 与 URL 能力，不是仅有 v2 占位。表单实现分别处理 string、number、integer、boolean、单选与多选，提交前校验 required、值域及多选数量等。不能只渲染 schema JSON 后声称支持结构化提问。[等待状态事件](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view.rs#L2176-L2192)、[v1 elicitation 能力](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_servers/src/acp/v1.rs#L532-L549)、[表单类型](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view/elicitation.rs#L52-L145)、[提交验证](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view/elicitation.rs#L258-L385)。

**AionCore。** 通用 ACP 权限由 PermissionRouter 保存 responder 与可恢复 Confirmation，发给 UI，再按 tool call ID 回答；stop/kill 排空待定请求并返回 Cancelled，channel 关闭也取消请求。结构化 `answer_ask` 却明确只有 direct-CLI Session 路径具备（Claude AskUserQuestion）；对 ACP/aionrs 返回 unsupported。因此 Aion 的原生 Claude 选择卡不能当成通用 ACP elicitation 的实现证据。[权限路由、恢复与关闭](https://github.com/iOfficeAI/AionCore/blob/47e66d0d151123e973b3fd1e77afcb5671b3f8c5/crates/aionui-ai-agent/src/manager/acp/permission_router.rs#L44-L151)、[channel 关闭取消](https://github.com/iOfficeAI/AionCore/blob/47e66d0d151123e973b3fd1e77afcb5671b3f8c5/crates/aionui-ai-agent/src/protocol/acp.rs#L833-L860)、[Ask 通道边界](https://github.com/iOfficeAI/AionCore/blob/47e66d0d151123e973b3fd1e77afcb5671b3f8c5/crates/aionui-ai-agent/src/agent_task.rs#L368-L382)。

**Happy-agent。** `requestPermission` 根据自己的 permission mode 路由；用户 ask 带 AbortSignal，turn 已停止则取消，没有 ask 通道则拒绝。放弃 turn 时撤销所有 ask，并给未完成桥接调用返回取消错误。本轮核对的 ACP client 对象仅实现 permission 与 sessionUpdate，没有找到可据以声称支持通用 elicitation form/url 的路径。[权限回答](https://github.com/slopus/happy-agent/blob/6269f791ecba826295b28be5a0438ef37b474ea1/packages/happy-providers/sources/protocol/acp/AcpSession.ts#L805-L847)、[撤销等待](https://github.com/slopus/happy-agent/blob/6269f791ecba826295b28be5a0438ef37b474ea1/packages/happy-providers/sources/protocol/acp/AcpSession.ts#L765-L785)、[实际 ACP client](https://github.com/slopus/happy-agent/blob/6269f791ecba826295b28be5a0438ef37b474ea1/packages/happy-providers/sources/protocol/acp/AcpSession.ts#L464-L478)。

**可借鉴行为：** waiting permission / waiting user input / actively generating 要可区分；导航或重新连接应能恢复仍有效的问题。取消、重启、连接丢失后，旧卡不能继续回答给新 turn。权限卡和问答卡需要独立响应合同与生命周期。

### 4. 断线、取消、重启：收敛 Busy 与保证输入不重复执行同等重要

**Zed 保留不确定性。** `handle_connection_lost` 关闭活动 observation、invalidate live state，把 submission 标记 disconnected；注释明确不能因此宣布远端执行已经停止。界面提供 Copy Saved Input（原内容及 receipt evidence JSON），并在缺确认时提示 agent 可能已执行、Zed 没有重发。Discard Saved Submissions 只删除本地副本，不声称取消远端工作。重连需要完整 replay 才能恢复 retained input；不支持 replay 时不丢掉该输入。[断线状态](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/acp_thread/src/acp_thread.rs#L4757-L4774)、[复制证据](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view.rs#L3393-L3419)、[结果未知提示与本地 discard](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view.rs#L4147-L4180)、[完整 replay 前提](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view.rs#L1435-L1468)。

Zed 对 receipt/reported-activity 会话取消时等待 agent 报告 Idle，连接先丢失会以明确错误结束等待。旧 v1 分支没有同样 receipt 合同，发送 cancel 后收束本地 turn，再等 send task 完成。不能把所有协议路径写成一个“cancel ACK = 已停止”。[取消分支](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/acp_thread/src/acp_thread.rs#L7968-L8055)。

**Aion 收束 loading 并恢复排队。** error/disconnected 事件清掉 running 与 aiProcessing，结束 turn；停止请求成功写回 runtime ACK，失败重置本地 gate，finally 清本地执行态。队列项目先出队，执行失败再恢复；Busy conflict 保持等待，普通失败暂停并提示用户编辑/重排/移除。queue 保存于 `window.sessionStorage`，编辑框 draft 主要保存在内存 Map，不能据此承诺完整退出应用后仍恢复全部草稿。普通直接发送路径在执行前清理文件，因此本轮也不能把队列失败恢复泛化为“所有直接发送失败都保留附件”。[断线/loading 清理](https://github.com/iOfficeAI/AionUi/blob/e108b6b56b1a6eb99a00904878d0582f657b2908/packages/desktop/src/renderer/pages/conversation/platforms/acp/useAcpMessage.ts#L412-L430)、[stop 收束](https://github.com/iOfficeAI/AionUi/blob/e108b6b56b1a6eb99a00904878d0582f657b2908/packages/desktop/src/renderer/pages/conversation/platforms/acp/AcpSendBox.tsx#L725-L741)、[队列失败恢复](https://github.com/iOfficeAI/AionUi/blob/e108b6b56b1a6eb99a00904878d0582f657b2908/packages/desktop/src/renderer/pages/conversation/platforms/useConversationCommandQueue.ts#L514-L555)、[sessionStorage](https://github.com/iOfficeAI/AionUi/blob/e108b6b56b1a6eb99a00904878d0582f657b2908/packages/desktop/src/renderer/pages/conversation/platforms/useConversationCommandQueue.ts#L263-L319)、[内存 draft](https://github.com/iOfficeAI/AionUi/blob/e108b6b56b1a6eb99a00904878d0582f657b2908/packages/desktop/src/renderer/hooks/chat/useSendBoxDraft.ts#L25-L38)、[直接发送清附件](https://github.com/iOfficeAI/AionUi/blob/e108b6b56b1a6eb99a00904878d0582f657b2908/packages/desktop/src/renderer/pages/conversation/platforms/acp/AcpSendBox.tsx#L445-L464)。

**Happy-agent 明确停止 owned process。** 取消时先 commit 已见输入，防止下一 run 重复发送用户已经停止的工作；stop 发送 cancel，留保存宽限，然后终止 agent 及其进程树，下一 run 再恢复。process exit 转成当前 turn 的 prompt_error，并清掉连接/session ID/config cache。自动限流重试只发生在 agent 尚未报告文本、推理或工具活动、没有待定桥接调用的情况下；已有活动就不透明重试同一 prompt。这里可借鉴的是防重复和生命周期，不能把终止进程树照搬为远端或共享 agent 的策略。[取消 commit](https://github.com/slopus/happy-agent/blob/6269f791ecba826295b28be5a0438ef37b474ea1/packages/happy-providers/sources/protocol/acp/AcpSession.ts#L269-L280)、[停止与进程生命周期](https://github.com/slopus/happy-agent/blob/6269f791ecba826295b28be5a0438ef37b474ea1/packages/happy-providers/sources/protocol/acp/AcpSession.ts#L727-L763)、[退出处理](https://github.com/slopus/happy-agent/blob/6269f791ecba826295b28be5a0438ef37b474ea1/packages/happy-providers/sources/protocol/acp/AcpSession.ts#L445-L459)、[防重复重试](https://github.com/slopus/happy-agent/blob/6269f791ecba826295b28be5a0438ef37b474ea1/packages/happy-providers/sources/protocol/acp/AcpSession.ts#L284-L335)。

**可借鉴行为：** 本地 loading 结束、远端是否仍运行、输入是否被接收分别记账。取消失败不能永久 Busy，也不能假称远端停止。断线后保留编辑草稿、排队内容、提交内容及 receipt；结果未知的已提交消息不自动重发。旧异步结果必须按 session/turn/连接代次拒收。

### 5. Slash commands 与附件：既要能发现，也要诚实降级

**Zed。** session 的 available commands 与 prompt capabilities 驱动 editor；发送前验证 content。对已知 built-in command，拆分 bare `/command` 与后续文本，后续文本入队，避免 `/compact do X` 静默吞掉 `do X`。排队消息也沿用命令识别。图片与 embedded context UI 读取协商能力。这不是“任意输入 /word 都有专用按钮”的证据，也不说明所有 agent 支持同样附件类型。[命令拆分与保留尾文](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view/thread_view.rs#L2301-L2374)、[排队命令识别](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view/thread_view.rs#L3190-L3205)、[附件 UI 能力](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view/thread_view.rs#L6976-L6982)、[提交内容校验](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/acp_thread/src/acp_thread.rs#L7641-L7657)。

**Aion。** 发送框把 slashCommands 交给共同 SendBox；后台 slash 集合来自 backend capability 的开放集合（Claude initialize commands，ACP available_commands_update），不是一份前端固定命令白名单。附件以结构化 ChatFileRef 转交后端，在发送边界解析；不支持 native image/audio 时，UI 明确提示将作为文件路径发送，SVG 固定走路径。这只证明交付路径，不证明 agent 一定有读该路径的能力，尤其远端路径需要另验。[slash 来源](https://github.com/iOfficeAI/AionCore/blob/47e66d0d151123e973b3fd1e77afcb5671b3f8c5/crates/aionui-session/src/capability.rs#L116-L120)、[slash UI](https://github.com/iOfficeAI/AionUi/blob/e108b6b56b1a6eb99a00904878d0582f657b2908/packages/desktop/src/renderer/pages/conversation/platforms/acp/AcpSendBox.tsx#L906-L914)、[结构化文件发送](https://github.com/iOfficeAI/AionUi/blob/e108b6b56b1a6eb99a00904878d0582f657b2908/packages/desktop/src/renderer/pages/conversation/platforms/acp/AcpSendBox.tsx#L283-L314)、[媒体路径降级提示](https://github.com/iOfficeAI/AionUi/blob/e108b6b56b1a6eb99a00904878d0582f657b2908/packages/desktop/src/renderer/pages/conversation/platforms/acp/AcpSendBox.tsx#L146-L163)。

**Happy-agent。** 已核对的 ACP prompt 映射支持用户 text 与 image；支持图片时生成 native image block，不支持时发送明确的文本说明。该文件没有通用 audio/resource 附件映射，且本轮未证实 slash discovery/selection 的完整产品 UI；不应把普通 slash 文本透传称作完整 slash command 体验。[prompt 内容映射](https://github.com/slopus/happy-agent/blob/6269f791ecba826295b28be5a0438ef37b474ea1/packages/happy-providers/sources/protocol/acp/impl/acpPromptFromMessages.ts#L12-L47)、[图片降级](https://github.com/slopus/happy-agent/blob/6269f791ecba826295b28be5a0438ef37b474ea1/packages/happy-providers/sources/protocol/acp/impl/acpPromptFromMessages.ts#L138-L152)。

**可借鉴行为：** 命令来自 agent 广告，能力变化后刷新；命令参数与尾文不能丢。图片、音频、resource、路径引用分别协商，不能把“能选文件”当“模型能看到”。排队、编辑、重连和失败恢复都要保留附件身份，降级为路径时用户可见，并在目标机器核验路径可读。

### 6. 建议转成 Khor 的具体验收场景

以下是由外部源码行为得出的验收建议，尚不是 Khor 当前缺陷判定：

1. Generating 中连续两次输入：分别验证排队、用户主动停止后发送、provider 支持时即时输入；确认顺序、不会重复、不会丢附件；普通 ACP 不出现无效 steering 控件。
2. Busy 中切 model/mode/config：区分实际当前值与 pending target；provider 拒绝、归一化、下一轮生效、短 RPC 超时都不伪装成功，也不误杀健康 prompt。
3. 等权限/结构化单选多选时切页面、断线、取消、重启：待定卡正确恢复或失效，不能把旧回答送给新 turn；required 与选择数量在发送前验证。
4. 提交刚被写出、尚未确认时断线：不无限 Busy、不自动重复执行；输入与证据可找回，提示结果未知。只在有确定未接收证据时重试。
5. Stop 未成功、provider 不响应、进程退出、导航换会话、旧连接晚回包：本地状态有终点，远端未知仍明确表达，旧代次不能改当前会话。
6. `/compact` 加后续任务、运行中排队 slash、图片/音频不支持、远端路径不可读：不吞尾文、不悄悄丢附件，降级和失败可见。
7. 编辑草稿、队列、已提交但未确认输入分别验证页面切换、窗口 reload、应用完整退出后的保存范围；不能用一次内存恢复冒充持久化。

源码对照不能替代上述场景的安装版验收，也不能证明导航帧耗时、渲染流畅度或实际网络恢复时延。

### 7. 补充：Zed 不把 auth methods 列表当作未登录事实

这一补充仅记录外部对照，Khor 与 shipping adapter 的对应缺陷由主研究核查。

- Zed 将 `auth_methods()` 与 `auth_status()` 分别暴露；后者受 agent 的 `auth.status` capability 控制，可不存在。刷新状态单独发送 `AuthStatusRequest`。方法列表是可采用的登录路径，未被当作当前登录状态。[v1 能力 gate](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_servers/src/acp/v1.rs#L748-L760)、[独立读取与刷新](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_servers/src/acp/v1.rs#L1670-L1696)。
- 创建会话的 preflight 只有在状态通道存在、有支持的 auth method、且状态明确是 `Unauthenticated` 时才转到登录。若查询尚无结果，最多等 200ms；未知或太慢时继续 `session/new`。这使“支持登录”与“必须登录”分离。[preflight 实现](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view.rs#L1599-L1638)。
- new/load/resume 的实际请求若返回 `AuthRequired`，才进入 `handle_auth_required`；成功打开线程则直接设置 `auth_state: AuthState::Ok`，并不因为连接仍广告 auth methods 继续锁住聊天。[实际错误触发登录](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view.rs#L1485-L1502)、[成功打开进入可用状态](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view.rs#L1558-L1571)。
- 用户显式 `/login` 是另一条入口。发送框查看是否有可支持的方法以决定能否打开登录流程；这是用户发起的命令处理，不是根据 methods 非空自动认定会话未认证。[显式命令路径](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view/thread_view.rs#L2263-L2298)。
- 登录完成会刷新 auth status；已有 reported-activity 会话仅恢复 `AuthState::Ok`、清错，避免重建 view 丢失 receipt/未发送输入，也避免把刷新凭证当作重试原工作。[登录后恢复](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view.rs#L2646-L2677)。

可直接采用的验收：agent 在已登录状态下仍广告一种或多种登录方法，`session/new` 成功后输入与发送必须可用；无 auth/status 能力时，不凭方法列表推断未登录；显式 Unauthenticated 或实际 AuthRequired 才呈现登录阻断，并保留输入。
