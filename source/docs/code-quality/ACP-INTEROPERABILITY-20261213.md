# Khor 怎样接入未内置的 ACP 智能体，并接续已有会话

2026-12-13 · 第三轮调研 · 源码基线 [Khor 7277017a4](https://github.com/colehank/khor/commit/7277017a498ce8256ad34a2ff1fa2592e8ded6e4)（PR #49 所在提交）。补充[客户端与历史导入](ACP-CLIENTS-RESEARCH-20261212.md)和[基础交互审查](ACP-USABILITY-RESEARCH-20261213.md)。本文覆盖名称相近的 DeepSeek Harness 插件 **dsh-orac** 和桌面应用 **Orca**。结论来自协议、固定版本源码和公开探测数据，未用用户账号或安装版运行智能体。

## 先定一条可验收的产品承诺

用户拿到一个未收录的 ACP v1 stdio 启动命令，就能在目标机器上添加、验证、登录、新建、发消息、审批、停止。只要能恢复同一个会话，Khor 就应提供入口，即使它不支持枚举历史。Khor 已托管的活任务能跨设备重连。外部宿主仍在执行时，默认只读，只有宿主明确支持交接并确认写入权转移后，才切换控制。

这要求 Khor 分别回答四个问题。**在哪里运行？如何启动？原会话是什么？现在由谁控制？** 同一个名字、头像、目录、进程号或最近活动时间，都不足以单独回答这些问题。

**“任意”应由行为验证。** 去掉品牌图标、内置名称和 Registry 条目，在另一台机器以绝对路径登记一个此前没见过的程序。只要它按协商版本实现标准接口，核心流程就应可用。未知的是名字，不应因此禁用协议能力。只有桌面图标、没有可验证入口的应用，不能承诺自动识别其内部智能体。自动发现可以不断扩充，手动配置必须始终可达。

## 1. 真实的兼容性分布

核对官方 Registry [2026-12-11 矩阵](https://github.com/agentclientprotocol/registry/blob/0dad816f1f586477d4b9b2734147416138af1f0a/.protocol-matrix/latest.md#L1-L69)和[逐项 JSON](https://github.com/agentclientprotocol/registry/blob/0dad816f1f586477d4b9b2734147416138af1f0a/.protocol-matrix/latest.json)，按成功握手的条目交叉计数。43 个条目包含同产品的不同入口，42 个握手成功。样本来自[有准入条件的 Registry](https://github.com/agentclientprotocol/registry/blob/0dad816f1f586477d4b9b2734147416138af1f0a/README.md#L5-L22)，不代表所有 ACP 实现。此处版本与 [Khor 锁定的 Claude 0.115.0 和 Codex 2.13.0](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/sync/src/agents/registry.rs#L61-L83)有差异。

| 这次握手声明的能力组合 | 条目数 | 接入后应能做什么 |
| --- | ---: | --- |
| list、load、resume | 26 | 从目录选会话，首次回放，已有完整记录时可跳过回放 |
| list、load，无 resume | 10 | 从目录选会话并回放，重开也走 load |
| load，无 list、resume | 4 | 通过已有绑定或原始 ID 和绝对工作目录继续。样本为 Cline、CodeBuddy、Gemini、Stakpak |
| 三者都无 | 2 | Corust、Kiro 仍应能走登录和新建，在原连接存活时重连 Khor Host |

- **40 项有 load，36 项有 list，26 项有 resume。** 20 项另声明 fork。只支持恢复已知 ID 的智能体很现实。样本没出现的合法组合也需要覆盖，如仅 resume、仅 list。[v1 能力协商](https://agentclientprotocol.com/protocol/v1/initialization)
- **登录是首要兼容问题。** 42 项都列出了认证入口，22 项包含 terminal，17 项只列 terminal。探测中 10 项新建成功，27 项返回需要认证，余下 5 项为其他错误或无响应。10 项成功者也全部带有认证入口。新建成功还不能证明首条 prompt 一定成功。[原始记录](https://github.com/agentclientprotocol/registry/blob/0dad816f1f586477d4b9b2734147416138af1f0a/.protocol-matrix/latest.json)
- 36 项声明 list 的条目中，30 项列表调用成功、6 项要求认证。官方方法汇总中 7 项要求认证还包括一项没声明 list 的探测。Khor 必须遵守协商，未声明就不发该方法。[列表规则](https://agentclientprotocol.com/protocol/v1/session-list)
- 这些数据反映上游探测使用的客户端能力、版本与环境。不能用它来推算 Khor 的真实成功率，尤其不能推断这 17 项在未声明 terminal 的客户端上一定无法使用。

<details>
<summary>复核计数的方法</summary>

下载上面的固定版本 JSON 后，用 Python 对该文件计数即可。没有启动智能体。

```python
import json, sys
from collections import Counter

rows = json.load(open(sys.argv[1], encoding="utf-8"))["agents"]
ok = [r for r in rows if r["initialize"]["status"] == "success"]
keys = ("sessionList", "loadSession", "sessionResume", "sessionFork")
print(len(rows), len(ok))
print(Counter(tuple(k for k in keys if r["capabilities"].get(k)) for r in ok))
print(Counter(tuple(r["authMethods"]) for r in ok))
print(Counter((bool(r["authMethods"]), r["sessionNew"]["status"]) for r in ok))
print(Counter(r["methodProbes"]["session/list"]["status"] for r in ok
              if r["capabilities"]["sessionList"]))
```

</details>

## 2. 对照多智能体客户端

### dsh-orac 有两套恢复逻辑

- **通用入口。** [配置解析](https://github.com/weichuangxin420/dsh-orac/blob/548eef996d1245091bc769f4de3b70613c4afd07/host/custom-acp.js#L62-L76)和[注册](https://github.com/weichuangxin420/dsh-orac/blob/548eef996d1245091bc769f4de3b70613c4afd07/host/custom-acp.js#L602-L626)接纳用户声明的程序、参数、环境和独立 ID。它会规范化 ID，并默认补 `acp` 参数。Khor 应保留用户传入的原始参数数组，空数组也有效。不同智能体可能需要 `acp`、`--acp`、`--profile acp` 或完全不需要参数。[Khor 启动定义](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/agent_fleet.rs#L132-L179)
- **已有自管记录。** 它先校验工作区和绑定，只有尚无原 ID 才 new。已有 ID 优先 resume，特定失败再 load，传入空的回放处理器。返回另一 ID 时中止。这种策略依赖自己已有的对话记录。[绑定、恢复与 ID 检查](https://github.com/weichuangxin420/dsh-orac/blob/548eef996d1245091bc769f4de3b70613c4afd07/host/custom-acp.js#L325-L404)
- **首次引入外部会话。** 所查的 Antigravity 专用入口先按目录 list，再 load，把回放解析为消息，向 DSH 写入最近 400 轮并绑定原 ID。这条链路不能外推到所有自定义 ACP 智能体。[查询和回放](https://github.com/weichuangxin420/dsh-orac/blob/548eef996d1245091bc769f4de3b70613c4afd07/host/antigravity.js#L658-L711) · [导入](https://github.com/weichuangxin420/dsh-orac/blob/548eef996d1245091bc769f4de3b70613c4afd07/host/index.js#L748-L811)
- **专用能力。** 插件文档说明 Claude 使用 stream-json、Codex 使用 app-server，MiniMax 的特定历史通过专用文件读取器补齐。插件还会为探测模型新建会话。Khor 可以借鉴独立绑定，避免让浏览列表产生新会话。[插件说明](https://github.com/weichuangxin420/dsh-orac/blob/548eef996d1245091bc769f4de3b70613c4afd07/README.md#L7-L12) · [历史来源](https://github.com/weichuangxin420/dsh-orac/blob/548eef996d1245091bc769f4de3b70613c4afd07/README.md#L103-L112) · [模型探测](https://github.com/weichuangxin420/dsh-orac/blob/548eef996d1245091bc769f4de3b70613c4afd07/host/custom-acp.js#L179-L204)

### Zed、JetBrains 与 acpx 各解决一个不同问题

| 参照 | 可复用的做法 | 适用边界 |
| --- | --- | --- |
| [Zed](https://zed.dev/docs/ai/external-agents) | [导入先保存元数据](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/thread_import.rs#L352-L387)，[已有会话优先 load](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view.rs#L1442-L1468) | [该版去重集合](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/thread_import.rs#L855-L887)只看 session ID，Khor 跨机器、跨来源时要更严格 |
| [JetBrains AI Assistant](https://www.jetbrains.com/help/ai-assistant/acp.html) | Registry 和自定义 command、args、env 并存 | 公开配置文档能证明接入入口，无法据此断言外部活进程能转交 |
| [acpx](https://github.com/openclaw/acpx/blob/433adb8ae534bd8aab6b16f9ac38e01c4884520b/docs/session-control.md#L169-L179) | 静态检查程序与依赖，明确保留无法预判的入口。[队列所有者](https://github.com/openclaw/acpx/blob/433adb8ae534bd8aab6b16f9ac38e01c4884520b/docs/sessions.md#L1-L14)保有连接 | [崩溃后重连](https://github.com/openclaw/acpx/blob/433adb8ae534bd8aab6b16f9ac38e01c4884520b/docs/sessions.md#L242-L250)不把 PID 消失当成原会话消失。[显式恢复及导入记录](https://github.com/openclaw/acpx/blob/433adb8ae534bd8aab6b16f9ac38e01c4884520b/docs/session-control.md#L60-L66)要求保持原会话 |

### Orca 桌面端怎样重连正在执行的会话

**能启动某个 CLI、能与它进行结构化对话、能重连它正在执行的任务，是三种不同的能力。** Orca 把“任意 CLI”限定在终端启动，结构化聊天另有适配清单。[支持范围](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/docs/site/content/docs/agents/supported.mdx#L8) · [运行时注册](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/src/main/runtime/agent-session/installation/structured-agent-runtime-registrations.ts#L275-L301)

- **检测已安装的命令。** Orca 从内置命令表筛除禁用项，在运行工作区的主机上检查默认命令、用户覆盖路径及依赖，再合并托管安装结果。这个步骤返回智能体标识，尚未与进程握手。[筛选](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/src/main/preflight/installed-agent-detection.ts#L33-L45) · [主机探测](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/src/main/preflight/installed-agent-detection.ts#L103-L145)
- **判断能否开结构化聊天。** 这条路径按智能体名查内置 `ACP_LAUNCH_SPECS`，找不到就返回空。Registry 新增一个可下载条目，并不会自动给它增加 Orca 启动配置。[启动配置查询](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/src/main/acp/launch/acp-launch-registry.ts#L195-L222)
- **建立通信。** 通用 ACP 连接使用新启动的受管子进程，或守护进程提供的中继，读写子进程的标准输出和标准输入。[连接实现](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/src/main/acp/process/acp-agent-connection.ts#L116-L141)
- **按握手结果开会话。** 没有会话 ID 就发 `session/new`。已有 ID 时，依据智能体声明的能力和恢复偏好选 `session/load` 或 `session/resume`。两项都不可用时，这条恢复路径报错。需要认证时可先认证或认证后重试。[会话建立与认证](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/src/main/acp/protocol/acp-session-setup.ts#L149-L229)
- **校验事件和权限请求。** Orca 解析 `session/update`，收到 `session/request_permission` 时先核对当前会话 ID。ID 不符就答复取消。[请求与通知](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/src/main/acp/protocol/acp-session-call.ts#L74-L122)

| 用户要做的事 | 发生了什么 | 能否接着原进程运行 |
| --- | --- | --- |
| 继续一段磁盘上的历史对话 | 扫描受支持 CLI 保存的记录，在原目录新开终端，调用相应的恢复命令。有些智能体还要求原会话文件存在。[历史扫描](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/docs/site/content/docs/agents/session-history.mdx#L8) · [恢复条件](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/docs/site/content/docs/agents/session-history.mdx#L40-L50) | 新开进程。即使沿用会话 ID，也只证明对话可续。 |
| 从终端转到结构化聊天，或反向转换 | 对符合条件的记录，新开标签并复制对话，保留原记录。若终端仍持有写入权，Orca 要求先退出或停止原智能体，不会强停抢占。[转换与占用](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/docs/site/content/docs/agents/native-chat.mdx#L62-L79) · [阻止双写](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/docs/site/content/docs/agents/native-chat.mdx#L126) | 新实例。与切换同一终端的显示方式不同。 |
| 换另一个智能体接着做 | 交接逻辑从对话和工具记录中提取上下文，有长度预算，必要时标明省略内容。[交接入口](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/docs/site/content/docs/agents/native-chat.mdx#L81) · [上下文构造](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/src/shared/native-chat/transcript/agent-session-handoff-context.ts#L17-L69) | 传递上下文，不能据此承诺迁移进程内状态。 |
| Orca 重启后回到仍在运行的 ACP 任务 | 守护进程事先保活，按 Orca 的聊天标识找回中继，并验证保留的初始化结果、会话启动结果和目标会话 ID。成功时沿用活会话，避免再次加载历史。[保活](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/src/main/acp/process/acp-kept-session.ts#L33-L61) · [查找与失败处理](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/src/main/acp/process/acp-kept-agent.ts#L121-L159) · [会话匹配](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/src/main/acp/protocol/acp-session-setup.ts#L231-L257) | 条件满足时可以。 |

在上述 Orca 实现中，未发现仅凭进程号、可执行文件路径或历史记录就能接管任意外部 ACP 进程的依据。[标准流连接](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/src/main/acp/process/acp-agent-connection.ts#L116-L141) · [保活状态校验](https://github.com/stablyai/orca/blob/65cc3b5da21a58ffc23b62ce7d5c816497201fea/src/main/acp/process/acp-kept-agent-state.ts#L286-L304)

## 3. Khor 的断点与修正顺序

以下是对所查提交的静态判断。表中“可能”表示已找到触发条件，未在安装版复现。

### 先修跨流程的不一致

| 现有证据 | 对用户的影响 | 建议 |
| --- | --- | --- |
| [新建页纳入已登记的智能体](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/lib/acp-session.ts#L30-L40)。[导入](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/lib/session-import.ts#L32-L45)另算 installed，[首次刷新只查其中一部分](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/views/SessionImportSidebar.tsx#L90-L110)，[菜单统计](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/views/SessionImportSidebar.tsx#L76-L87)又包含未查项 | 同一个自定义智能体可能能新建、出现在计数里，仍没有被查历史。与已知 ID 同名的自定义来源还可能被过滤 | 一份来源清单分别标记已配置、在本机找到、握手成功、待登录、能列历史。选择某来源时按需查询，未查询有明确动作 |
| [初始化](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/acp/src/lib.rs#L1255-L1276)把认证入口数转成 needs_login，[Host 转发](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/gui_host.rs#L1541-L1555)，[ChatView 禁发](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/views/ChatView.tsx#L1668-L1673)。[Codex 2.13.0](https://github.com/agentclientprotocol/codex-acp/blob/71ac83e8f1cef0ebf2d9d4187c534c8005ac2dd2/src/CodexAuthMethod.ts#L72-L88)通常就有入口且[支持 status](https://github.com/agentclientprotocol/codex-acp/blob/71ac83e8f1cef0ebf2d9d4187c534c8005ac2dd2/src/CodexAcpServer.ts#L954-L985) | 握手和会话创建成功后仍可能无法发送 | 按实际认证状态和错误判断。开放且没有明确登录阻断的会话可以发第一条消息 |
| [Khor 协商能力](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/acp/src/lib.rs#L1184-L1186)未声明 auth.terminal，[管理连接](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/acp/src/management.rs#L38-L49)仅接受 agent 方式。[Claude 0.115.0](https://github.com/agentclientprotocol/claude-agent-acp/blob/2c2c6008bfbb2f510e3d5fafb7b1ef0ca94ce243/src/v1/acp-agent.ts#L1970-L1977)在未协商时[不返回终端入口](https://github.com/agentclientprotocol/claude-agent-acp/blob/2c2c6008bfbb2f510e3d5fafb7b1ef0ca94ce243/src/auth-methods.ts#L22-L30) | 有些智能体可能根本不显示可用登录按钮。在另一个短连接登录，也不保证会话连接复用凭据 | 实现目标机器交互式登录后才声明。协议内登录尽量在同一连接完成，必须重连时重新核实 |
| [新建选路](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/lib.rs#L5288-L5310)可把 Claude、Codex 指向用户覆盖或上游适配器。[实际启动](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/lib.rs#L6795-L6819)走 [agent_launch](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/lib.rs#L2678-L2732)。[恢复](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_recovery.rs#L398-L441)对这两个短名选择内置 shim，其余也直接走 launch_on | 某些身份下，重启可能换实现或找不到原先识别的命令。Windows 本地安装路径和受管适配器的环境尤其需要回归 | 首次成功时固定来源、配置版本与命令来源。探测、认证、开会话、恢复共用执行机器的解析逻辑。配置变更要显式重绑 |
| [运行中集合只存 vendor_session_id](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/live.rs#L1112-L1121)，[导入先查该集合](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_import.rs#L194-L207)。[新建行地址](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/adaptor/mod.rs#L296-L302)还会[过滤、转小写并截到 24 字符](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/live.rs#L361-L377) | 不同来源的同一 ID 可被误标运行中。不同长 ID 也可能争同一行。现有[完整身份检查](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/live.rs#L4395-L4406)会拒绝冲突，并未证明历史已被覆盖 | 用完整来源组合键判断运行状态、分配新行。保留旧地址可读，冲突时分配新地址，不削弱检查 |
| [上下文路径只对原 ID 求哈希](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/gui_host.rs#L2611-L2629)。[目录条目](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/acp/src/session_catalog.rs#L36-L46)没有 additionalDirectories，[恢复](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/acp/src/lib.rs#L1316-L1351)读取显式环境 | 同机多来源的上下文键不够精确。外部多根目录首次接续也可能少目录 | 按来源隔离上下文。按[工作区规则](https://agentclientprotocol.com/protocol/v1/session-setup)展示来源报告的根，用户确认允许的范围后再发送，未确认时不扩大授权 |
| [创建请求表](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/acp_management.rs#L107-L142)持全局互斥锁跨越 [Host 创建](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/gui_host.rs#L559-L577)，启动路径可[等待就绪](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/gui_host.rs#L950-L1011) | 单个慢程序可能让同一进程中互不相关的创建请求一起等待 | 锁内只登记 token、确定执行者和发布结果。同一请求等待同一结果，不同来源允许有界并发 |
| [刷新先抢文件锁](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_import.rs#L333-L351)，外层把[所有错误写为失败](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_import.rs#L307-L331)。[目录标为 failed](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_import.rs#L223-L252)后[界面只展示 sessions](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/views/SessionImportSidebar.tsx#L76-L83) | 两个进程同时刷新同一来源时，后来的请求可能让列表暂时消失，用户误以为没有历史 | “正在刷新”合并等待，不写失败。只有对应版本的成功或失败才可发布。空目录、未查询、不支持、登录过期、离线分别展示 |

### 导入链路需要一起改

1. [索引决策](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_import.rs#L87-L111)要求明确未归档，再按 Ended 等条件决定是否可导入。普通 v1 列表不保证这些字段。[恢复元数据](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_import.rs#L569-L626)、[恢复动作](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_recovery.rs#L617-L660)、[执行时复核](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_recovery.rs#L803-L826)又各自检查。只改列表按钮仍然走不通。应该单独支持保存来源索引，把原有排他检查保留到执行阶段。
2. [列表点击](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/views/SessionImportSidebar.tsx#L186-L200)统一请求预览，[预览资格](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_import.rs#L114-L133)要求只读扩展或受支持的本地历史。仅有 list + load 的合法来源可能既点不开，又选不了。点击要按能力选择正文、元数据或显式继续。标题缺失时用目录及短 ID 标识，时间写“最后活动”，不能冒充状态持续时间。[列表规范](https://agentclientprotocol.com/protocol/v1/session-list)
3. [后端已有 fork](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_import.rs#L528-L554)，[侧栏动作](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/lib/session-import.ts#L7-L14)仅区分 open、import、observe、unavailable。分支可成为独立动作，创建后明确显示新 ID 和来源。批量导入不应隐式开分支。另给已加入的只读行提供“继续原会话”的重新检查入口，不由 existing_id 永久决定动作。
4. [CLI 续接入口](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/lib.rs#L3485-L3514)依赖之前记录的会话地址，而[恢复模块](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_recovery.rs#L527-L555)已有不依赖 list 的本地 Journal 分支。保留该分支，补全“按原始 ID 和原目录继续”，绝不猜工作目录。用户输入 ID 只提供地址，仍需执行权判断。
5. CLI [list](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/acp/src/lib.rs#L817-L860)和 GUI [catalog](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/acp/src/session_catalog.rs#L87-L176)是两套分页逻辑，后者有 64 页、4096 条、3 MiB 等上限。[来源总超时](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_import.rs#L362-L369)为 28 秒。共享能力判断和分页器，保留资源上限，超限时显示已获取范围和缩小目录的操作。部分结果不可覆盖完整快照或构成“原会话已消失”的依据。

## 4. 接管的边界

[ACP v1 stdio](https://agentclientprotocol.com/protocol/v1/transports)由客户端启动并持有子进程。列出历史只提供地址。[load 与 resume](https://agentclientprotocol.com/protocol/v1/session-setup)都会打开可继续的会话，不能当成无副作用的预览。close 会取消该连接上相应会话的工作，不能拿来试探占用。

尤其容易误解的是 `session/status`。在所查的 [Claude 适配器](https://github.com/agentclientprotocol/claude-agent-acp/blob/2c2c6008bfbb2f510e3d5fafb7b1ef0ca94ce243/src/v1/acp-agent.ts#L8403-L8415)里，open 指**当前连接持有**，连已结束的查询也可能仍为 open。[saved 依据磁盘记录](https://github.com/agentclientprotocol/claude-agent-acp/blob/2c2c6008bfbb2f510e3d5fafb7b1ef0ca94ce243/src/session-status.ts#L1-L28)，不能证明另一客户端已经退出。[Codex 2.13.0](https://github.com/agentclientprotocol/codex-acp/blob/71ac83e8f1cef0ebf2d9d4187c534c8005ac2dd2/src/CodexAcpServer.ts#L940-L952)的普通会话能力也没有这一项。即便 [v2 Preview](https://agentclientprotocol.com/protocol/v2/session-setup)也把多连接共存与拒绝、替换旧连接的策略交给智能体。

| 来源状态 | 用户看到的主要动作 | Khor 的处理 |
| --- | --- | --- |
| Khor 仍持有活连接 | 回到会话 | 连接原 Host，补齐事件、待批项、队列和配置。不重复 new、load 或 resume |
| 外部宿主明确运行中 | 只读查看，或等待交接 | 有可信只读接口才读正文。无接口时显示目录、来源及限制。不能向旧会话发消息、停止任务或代批 |
| 已知外部控制端失联，占用未知 | 加入列表，检查能否继续 | 元数据可保存。受支持的宿主确认释放、可信的独占协议接收或有明确排他证据后，再启用接续。没有交接证据时保留未知，允许用户选择受支持的独立分支或新建 |
| 首次发现普通历史，来源没有占用字段 | 加入列表，显式继续 | 不把字段缺失推断成已结束。展示目标机器、来源和目录，要求用户先退出原端。经确认后重新检查已知冲突，按来源提供的安全机制尝试原 ID 恢复。此操作不承诺跨应用独占。若已知有执行者未释放，仍保持只读 |
| 原执行已结束，缺少完整历史 | 继续原会话 | 身份、工作目录和控制许可核对后，优先 load，等待最终成功再提交新历史。若只支持 resume，明确说明先前消息在此不可见 |
| 原执行已结束，有连续且完整的本地记录 | 继续原会话 | 支持 resume 时可用，不能证明历史连续时重新 load。仅有时间戳或消息数不算证据 |
| 无 list，有原始 ID 和工作目录 | 按 ID 继续 | 复用同一套权限与恢复检查。无需伪造一次 list 成功。恢复不支持或 ID 失效时保留记录，显式提供新建 |
| 会话可列，无法恢复 | 加入列表或查看可用记录 | 不显示虚假的输入框。新建和复制上下文都要明确获得新会话身份 |

**如何让第三方客户端也能交接。** Khor 可在目标机提供一个可选 ACP 启动代理。其他支持自定义命令的客户端把它配置为启动入口，底层智能体由 Khor Host 持有。这样无需逐家改写智能体，也能让用户从电脑转到手机控制同一个活任务。已有 Khor [分离进程和连接入口](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/gui_host.rs#L1-L21) · [连接代码](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/gui_host.rs#L221-L243)可复用。代理是建议中的新入口，未预先经过它的第三方进程不会因此自动可接管。

建议交接流程是原控制端确认让出，Host 停止接收旧端新输入，记录最后事件和未决请求，原子更新控制代次，新端同步完成后才可写。旧代次迟到的审批或发送作废。尚在使用旧客户端提供的文件系统、终端或 MCP 服务时，保留原连接或等待安全边界，不能把能力悄悄切换到手机。迁移失败不强停原任务、不把未确认输入自动重发。对于不合作的外部宿主，用户确认“我已关闭原窗口”也只能表达意图，不能展示为已经验证的独占。

## 5. 最小可用设计

### 一个入口，一份机器清单

- **会话 → ＋** 保留“新建会话”和“导入会话”。两个页面的智能体菜单都能进入“添加智能体”。先选机器，再查看“本机已发现”“已配置”“从 ACP Registry 添加”“自定义命令”。已配置不能因静态探测没认出名字而被隐藏。
- **添加自定义智能体**仅需显示名、程序和按项保存的参数。高级项允许目标机环境变量引用和独立配置档案。提供“测试连接”，展示实际程序、协议版本、已知登录状态和可用动作。只握手，不开空会话，不发 prompt。没有列表能力时保留“新建”和“按 ID 继续”。
- **导入会话**保留目录和最近两视图。机器离线时禁用会改变执行状态的动作。刷新失败时给出具体原因并允许重试。此前未登记的过期搜索结果不当作实时数据。已登记会话可展示本地内容及更新时间。多选只保存索引，打开某一行才决定预览、继续、分支或连接原 Host。
- **Windows 安装场景**分别显示“发现桌面应用”“找到本机记录”“可启动 ACP”“需登录”。发现 Codex 或 DeepSeek 桌面应用后，如果没有兼容的启动入口，保留能验证的只读历史和配置引导。不能把桌面快捷方式当作 CLI，也不能用桌面产品同名来推断账号和会话互通。[Khor 受限的本地读取器](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_import.rs#L14-L28) · [当前查询分支](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_import.rs#L349-L369)

### 执行机器决定如何连接

1. **发现。** 保留静态安装检测，增加可刷新的[官方 Registry](https://github.com/agentclientprotocol/registry/blob/0dad816f1f586477d4b9b2734147416138af1f0a/README.md#L11-L33)和自定义配置。按目标机选择 [binary、npx 或 uvx](https://github.com/agentclientprotocol/registry/blob/0dad816f1f586477d4b9b2734147416138af1f0a/FORMAT.md#L120-L155)，显示安装来源、版本和依赖。保留已验证版本，用户明确选择后才安装、升级或运行未信任命令。SSH 与多机由目标机 Host 运行 stdio，Khor 客户端连接 Host。[ACP v1 传输](https://agentclientprotocol.com/protocol/v1/transports)
2. **身份。** 会话主键使用机器、稳定的来源配置 ID、原始完整 session ID。启动方案版本、授权档案、目录和适配器版本用于校验，不因程序升级就复制所有历史。目录和展示名可变。配置迁移要能解释同一来源，无法证实时保留旧记录并请求重绑。不要把密钥写入会同步的 [AgentSpec](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/sync/src/agents.rs#L25-L43)、参数或诊断日志。
3. **握手。** 统一创建、目录、预览和恢复的能力解析，各连接只声明自己能正确处理的请求。缓存按来源、启动版本和客户端能力隔离。版本不兼容单独提示，不能降为“未安装”。先交付 v1 stdio。其他传输必须有明确可用的端点及对应连接实现，不能扫描进程就推断协议。v2 独立协商，回放走 [resume 加 replayFrom](https://agentclientprotocol.com/protocol/v2/session-setup)，不把 v1 选择逻辑按方法名照搬。
4. **认证。** 仅在声明后请求 auth/status，接收状态更新。无此能力或暂时未知时，允许尝试用户请求的操作。明确未登录或收到 -32000 时引导登录并保存草稿。agent 方式使用 authenticate。terminal 方式在目标机用相同基础启动配置加登录参数和环境，退出成功后重新握手。terminal 登录不发送 authenticate。在 Windows 批处理或远端 shell 会再次解析参数的情形，不直接开放自动终端登录。优先解析可直接调用的程序，把参数逐项传递，向用户展示变更并确认敏感环境覆盖。无法安全复现时提供目标机登录指引。凭据保留在目标机器，状态按当前连接核对。[认证规范](https://agentclientprotocol.com/protocol/v1/authentication)
5. **可见历史。** 正文来源按已验证的本地记录、显式只读扩展、可信原生读取器及用户授权后的主动回放来区分。支持只读的 [Codex](https://github.com/agentclientprotocol/codex-acp/blob/71ac83e8f1cef0ebf2d9d4187c534c8005ac2dd2/docs/session-read.md#L1-L26) 和 [Claude](https://github.com/agentclientprotocol/claude-agent-acp/blob/2c2c6008bfbb2f510e3d5fafb7b1ef0ca94ce243/docs/session-read.md#L1-L21) 可预览。仅有 load 时，列表点击展示元数据及“继续并加载历史”。回放期间保留旧记录，失败时不发布半份历史。不用旧消息拼接新 prompt 伪装成原线程。
6. **接管。** 用户选“继续”后优先复用原托管连接。已结束的历史按回放需求恢复。遇到其他宿主仍在运行、交接被拒、接收状态未知，就单独展示原因。只有明确同意时才创建副本。高级的状态、权限和终端接管能力只在经过验证的来源上显示。

### 优先级与验收

| 顺序 | 首先跑通的场景 | 必须看到的结果 |
| --- | --- | --- |
| P0 | 无品牌、无 Registry、命令不在 PATH 的自定义 v1 程序，绝对路径含空格及中文。在 Windows、macOS、远端 Linux 分别新建 | 配置后同一来源在设置、新建、导入中可见。握手无副作用。实际第一条消息可发送、接收、审批和取消 |
| P0 | 有认证入口但已登录、没有入口但返回 -32000、仅 terminal、Windows 批处理包装器、登录取消、账号变更 | 成功会话不被禁发。登录在正确机器执行。不自动重发原输入。不把其他账号的缓存当作当前账号 |
| P0 | 两个智能体同一原 ID、两个只在第 25 位不同的 ID、同一实现两个配置、两台机器同名、自定义覆盖默认项 | 状态、日志、目录、权限、附加根、MCP 和恢复都互相隔离。升级前旧记录仍可打开 |
| P0 | list + load 无归档及占用字段，另测有 ID 无 list，仅 resume，仅 list，以及全部可选能力缺失 | 分别得到用户明确继续后的回放、按 ID 接续、缺少旧消息提示、只加入索引或仅新建。首次回放无重复，恢复失败绝不暗中 new |
| P0 | Khor Host 有正在运行的任务和待批项，手机重连，两个客户端同时要求控制，旧端迟到答复 | 复用同一 Host 和原 ID，只有合法控制端可提交，同一审批只处理一次。外部忙碌或未知都不自动占用 |
| P1 | 同时刷新、单个程序冷启动超时、中途断网、分页超限、暂停后恢复、登录后重新查询 | 其他来源仍可用。过期应答不能覆盖新结果。已保存历史与输入保留，未知投递不自动重试 |
| P1 | 可选的第三方 ACP 启动代理，另测仅有桌面应用、无协作宿主 | 前者验证真实让出、重连、撤销和原连接中断。后者只展示事实，给出明确的下一步 |

验证要分层。用协议模拟器覆盖每种组合，通过 Node、Host、真实 ChatView 和导入侧栏检查用户所见，再用固定版本的 Claude、Codex、DSH、一个纯原生 ACP 和一个未内置程序做安装版验收。上游 [ACP TCK](https://github.com/agentclientprotocol/acp-tck)可以检查智能体端，不能替代 Khor 的端到端测试。现有 [acp-running](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/scripts/check-acp-running.mjs#L14-L64)应纳入常规交互检查，另加首次外部导入与多端交接用例。

**本轮边界**　只完成源码审查和公开数据复算。上表是建议的通过条件。尚无新产品实现、真实登录、安装版接管或跨端性能实测结果。
