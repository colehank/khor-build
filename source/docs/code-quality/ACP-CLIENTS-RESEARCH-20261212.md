# ACP 客户端对照研究（2026-12-12 源码快照）

整理完成：2026-12-13（Asia/Singapore）。

## 结论先行

Khor 的反复问题不能统称为「ACP 不支持」。源码对照确认了三类我们自己的缺口：**检测事实被当成功能准入、导入索引与执行接管混用、恢复上下文与恢复可见历史混用**。其中，首次打开外部会话时优先无重放 resume，以及普通会话列表缺少可选归档信息时禁止接管，都是可直接定位的客户端策略。

成熟客户端也没有凭 ACP 自动获得所有桌面应用历史。Zed 通过已配置的 adapter 列出外部会话，再以完整 replay 打开；Toad 主要恢复自己登记过的会话；Happy、Aion 把自己的消息数据库作为展示历史的依据。**应借鉴它们的职责划分，不能把各自有条件成立的恢复方案拼成“任意 ACP 都能导入任意历史”的承诺。**

本轮只进行源码与规范研究，没有修改产品行为，没有安装/启动 agent、读取真实用户会话、合并或发布。以下是源代码事实；尚未以真实 Windows 安装版、鉴权、外部 writer 竞争验证运行结果。

## 研究对象与版本

| 对象 | 固定基线 | 本轮实际核查范围 |
| --- | --- | --- |
| Khor | `7277017a498ce8256ad34a2ff1fa2592e8ded6e4`，PR #49 研究基线，包含前序修复 | AgentFleet、注册配置、GUI 导入筛选、catalog、只读 read、执行准入、session open、Journal |
| Zed | 稳定版 v1.32.0，`53049128656d3c46bf910399794d78b2ae83c10e`；另校对 Dec12 main | 外部 agent 配置、Import Threads、load/resume、错误展示、自有 DB；详见附录 |
| Toad | `batrachianai/toad@dd4f90e8b3700c3de80ad4b0eaa488ad0105e2c1` | 自有会话索引、启动命令、ACP load/replay |
| AionUi / AionCore | 前端 `e108b6b56b1a6eb99a00904878d0582f657b2908`；其固定 Core v0.2.2 `47e66d0d151123e973b3fd1e77afcb5671b3f8c5` | 实际后端 factory、ACP 恢复、消息 DB；没有沿用旧 TS 后端的过期结论 |
| Happy 原 CLI | `slopus/happy@4e82f4f37c8e5649a19076f800af6a101988cec1` | Claude SDK / Codex app-server、Happy 消息存储及历史补齐 |
| Happy 新 ACP runtime | 独立仓库 `slopus/happy-agent@6269f791ecba826295b28be5a0438ef37b474ea1` | ACP connector、持久会话映射、历史指纹和恢复策略；未核验 desktop 产品全部导入界面 |
| Khor 当前 Claude / Codex adapter | Claude **0.115.0** `2c2c6008bfbb2f510e3d5fafb7b1ef0ca94ce243`；Codex **2.13.0** `71ac83e8f1cef0ebf2d9d4187c534c8005ac2dd2` | initialize、普通 list、只读扩展、AIR 扩展边界 |

版本以 Khor 的[实际 launch registry](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/sync/src/agents/registry.rs#L64-L85)为准。Lab 中旧版本字符串不是发行版启动依据；本轮早期查到的 Codex 2.2.2 / Claude 0.94.0 缺 read 结论**不适用于当前版本**，已排除。客户端版本、协议版本、SDK 版本、adapter 版本是四个独立变量。

## 1. 其他应用真正做了什么

| 客户端 | 发现 / 登记 | 历史显示与继续运行 | 可以借鉴；不能推定 |
| --- | --- | --- | --- |
| Zed | registry 或任意自定义 command；`session/list` 分页获取外部索引 | 首选带完整 replay 的 load；仅 resume 时明确提示旧消息不可见 | 索引导入与打开分离；不是所有外部历史的无侵入只读读取方案 |
| Toad | 配置好的 provider；SQLite 保存自己创建且能 load 的会话索引 | 以记录的 agent command 重启并 `session/load` | 简洁、能力驱动；不是任意外部桌面历史扫描器 |
| Happy 新 runtime | 可插拔 ACP harness；记录自己的 foreign session 映射 | 自己的消息是完整记录，验证 cwd、已消费消息数和前缀指纹后 resume；不匹配会新建并把文本历史放入 prompt | 有依据地选择 resume；新建并注入文本不等于导入原生会话 |
| AionCore | 多种后端，Claude/Codex 直接原生 CLI，其余可经 ACP | 自有 SQLite 展示历史，ACP anchor 用于恢复；load 重放避免重复广播 | UI 历史与运行连接分离；其 Claude/Codex 体验不能直接归功于 ACP |

**Toad。** DB 只有会话索引，没有持久消息表；`session/new` 后只有支持 loadSession 才登记。恢复选择器读自己的 DB，再运行记录的 agent command 和 `session/load`。这比 Khor 的外部发现、只读预览、跨机器观察范围小。[DB schema](https://github.com/batrachianai/toad/blob/dd4f90e8b3700c3de80ad4b0eaa488ad0105e2c1/src/toad/db.py#L34-L65)、[登记条件](https://github.com/batrachianai/toad/blob/dd4f90e8b3700c3de80ad4b0eaa488ad0105e2c1/src/toad/acp/agent.py#L745-L769)、[恢复](https://github.com/batrachianai/toad/blob/dd4f90e8b3700c3de80ad4b0eaa488ad0105e2c1/src/toad/acp/agent.py#L782-L808)。

**Happy 原 CLI。** Claude 走 SDK resume，Codex 走 `codex app-server`；UI 消息存入 Happy 的加密消息系统。它还显式从 Claude JSONL、Codex `readThread(includeTurns:true)`补齐显示历史。这里的历史补齐是额外实现，不是 resume 自带 replay。[Claude 补齐](https://github.com/slopus/happy/blob/4e82f4f37c8e5649a19076f800af6a101988cec1/packages/happy-cli/src/claude/runClaude.ts#L308-L345)、[Codex 补齐](https://github.com/slopus/happy/blob/4e82f4f37c8e5649a19076f800af6a101988cec1/packages/happy-cli/src/codex/runCodex.ts#L846-L869)、[消息存储](https://github.com/slopus/happy/blob/4e82f4f37c8e5649a19076f800af6a101988cec1/packages/happy-cli/src/api/apiSession.ts#L668-L707)。

**Happy 新 ACP runtime。** 新仓库确实有通用 ACP，不能再笼统说 Happy 不用 ACP。其恢复前先校验本地 transcript 与 foreign session 的映射，匹配才优先 resume；load fallback 的 replay 不再广播，因为 Happy 已有完整显示历史。不匹配则创建新 session 并用 `<conversation-so-far>` 文本重建上下文；这是另建会话，不能在 Khor 中悄悄伪装为成功恢复同一个原生 session。[恢复决策](https://github.com/slopus/happy-agent/blob/6269f791ecba826295b28be5a0438ef37b474ea1/packages/happy-providers/sources/protocol/acp/AcpSession.ts#L486-L585)、[持久映射与原子保存](https://github.com/slopus/happy-agent/blob/6269f791ecba826295b28be5a0438ef37b474ea1/packages/happy-providers/sources/protocol/acp/impl/acpSessionStore.ts#L9-L60)、[文本重建](https://github.com/slopus/happy-agent/blob/6269f791ecba826295b28be5a0438ef37b474ea1/packages/happy-providers/sources/protocol/acp/impl/acpPromptFromMessages.ts#L52-L74)。

**Aion。** 当前前端已把后端迁至 AionCore；前端固定 Core v0.2.2。该版本 factory 对 Claude/Codex 选择原生 SessionAgentTask，其它 provider 才走 ACP。它有自有 conversations/messages DB，恢复依据是自己的 conversation 和 acp_session anchor；不能用它的多 agent UI 推断任意外部 ACP 历史可安全接管。[前端版本固定](https://github.com/iOfficeAI/AionUi/blob/e108b6b56b1a6eb99a00904878d0582f657b2908/package.json#L264)、[实际 factory](https://github.com/iOfficeAI/AionCore/blob/47e66d0d151123e973b3fd1e77afcb5671b3f8c5/crates/aionui-ai-agent/src/factory/acp.rs#L33-L45)、[消息 DB](https://github.com/iOfficeAI/AionCore/blob/47e66d0d151123e973b3fd1e77afcb5671b3f8c5/crates/aionui-db/migrations/001_initial_schema.sql#L65-L108)、[replay 与展示分流](https://github.com/iOfficeAI/AionCore/blob/47e66d0d151123e973b3fd1e77afcb5671b3f8c5/crates/aionui-ai-agent/src/protocol/acp.rs#L677-L693)。

它还有两点值得保留在实现验收中：持久化的是 agent 已确认的 model/mode/config，用户尚未成功的选择只作为待协调意图；断连/错误结束 loading，并分类报告故障与可操作的恢复方式。[已观察状态持久化](https://github.com/iOfficeAI/AionCore/blob/47e66d0d151123e973b3fd1e77afcb5671b3f8c5/crates/aionui-ai-agent/src/persistence/acp_session_sync.rs#L1-L12)、[前端 pending/observed 区分](https://github.com/iOfficeAI/AionUi/blob/e108b6b56b1a6eb99a00904878d0582f657b2908/packages/desktop/src/renderer/hooks/agent/useAcpConfigOptions.ts#L359-L396)、[失败分类](https://github.com/iOfficeAI/AionUi/blob/e108b6b56b1a6eb99a00904878d0582f657b2908/packages/desktop/src/renderer/pages/conversation/platforms/acp/buildSendFailureError.ts#L72-L105)。这是对照建议，本轮没有证明 Khor 的每个对应分支都缺少这些机制。

JetBrains 的公开文档也采用 registry + 手工 `acp.json` command/args/env 的入口；自动检测用于帮助添加配置，不应成为自定义 ACP 运行的封闭白名单。本轮只核查其文档，没有把闭源恢复逻辑写成源码事实。[官方配置文档](https://www.jetbrains.com/help/ai-assistant/acp.html)。

## 2. ACP 约束：支持对话与支持历史是不同能力

- v1 `session/list` 是可选的元数据查询，不恢复会话，不证明 writer 已结束。[规范](https://agentclientprotocol.com/protocol/v1/session-list)。
- v1 `session/load` 在 advertise loadSession 后可用，要求重放完整历史；`session/resume` 恢复会话上下文但不重放历史。因而「模型有上下文，人没看到旧消息」在 resume-only provider 上可能是能力差异；**有 load 却无条件先 resume，则是客户端选择问题。**[规范](https://agentclientprotocol.com/protocol/v1/session-setup)。
- 只关闭输入框不等于不干扰外部 writer。对正在其它宿主运行的 session，非侵入预览需要明确的只读接口或合格的磁盘读取路径，不能把 `load` 充作只读。
- 任意 ACP agent 都应有自定义接入路径；是否能列旧会话、只读预览、恢复、fork、显示状态，按协商能力分别呈现。未知字段不是终止状态证明，也不是历史不存在。
- v2 当前仍是 Preview。其 resume 可带 replayFrom；对比实现应比较「是否重放、重放起点、是否取得运行控制」，不能只比较 RPC 名。不能用迁移 v2 来绕过本轮发现的 v1 策略错误。[官方迁移说明](https://agentclientprotocol.com/protocol/v2/migration)。

## 3. Khor 已确认的缺口

### 3.1 旧检测工具有效，但它不能代表执行协议或历史能力

Khor 确实用了 **franken-agent-detection 0.4.1**。`extend_detected` 给已知 agent 补配置目录；额外 agent 还需要已知启动映射和可执行文件解析才能形成 launch。对已经匹配的行，库的 detected 结果只补 config，不把 program、ACP 握手或历史能力变成肯定事实。[实现](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/agent_fleet.rs#L391-L466)。

因此「找到桌面应用 / 配置痕迹」「找到可执行 CLI」「配置了可启动的 ACP adapter」「adapter 握手成功」「能读取某类历史」必须分开。官方 Codex/DeepSeek 桌面图标存在，不能由此推出同机 PATH 有 CLI 或桌面存储向 adapter 开放；反过来，用户明确配置的任意 ACP command 也不应因未被产品检测器命中而消失。

PR #49 已修新建页的一处 registered 自定义 ACP 入口，但导入页和后台发现仍分别依赖 `discoveredImportAgents`：首次自动刷新通常只查被安装检测命中的来源；显式自定义来源可能需要 force 才查询。配置入口与检测入口仍没有统一事实来源。[导入筛选](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/lib/session-import.ts#L30-L45)、[首次刷新](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/views/SessionImportSidebar.tsx#L90-L108)、[后台发现](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/hooks/use-agent-discovery.ts#L15-L42)。这不意味着应无差别在后台启动所有配置；前台用户操作与后台扫描预算需要不同调度。

### 3.2 给“导入”加了普通来源无法回答的前置条件

当前 `intent` 先要求 `archived == Some(false)`，才考虑明确 Ended + load/resume；`import_execution` 以本机已知运行 ID 或 Khor 自己的已结束记录判断，否则 Unknown。GUI 将该 intent 直接用于 import/observe/unavailable，缺少单独的“把索引加入列表”动作。[准入](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_import.rs#L86-L110)、[状态来源](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_import.rs#L194-L209)、[GUI 动作](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/apps/gui/src/lib/session-import.ts#L7-L14)。

**已按实际版本核对：Codex 2.13.0 / Claude 0.115.0 的普通 v1 list 行均没有 archived/state，普通 sessionCapabilities 也不含 archive。** 它们的 AIR sessionArchive 是另一份命名空间与协商合同，不会自动触发 Khor 对 `sessionCapabilities.archive` 的判定。因此，直接经普通 catalog 得到的这些行不能满足 Khor 此处的 writable import 门；这不代表它们完全不能加入 Khor——现有 read 分支仍可登记为只读观察，也不代表所有“空列表”都由此产生。[Codex caps](https://github.com/agentclientprotocol/codex-acp/blob/71ac83e8f1cef0ebf2d9d4187c534c8005ac2dd2/src/CodexAcpServer.ts#L940-L952)、[Claude caps](https://github.com/agentclientprotocol/claude-agent-acp/blob/2c2c6008bfbb2f510e3d5fafb7b1ef0ca94ce243/src/v1/acp-agent.ts#L1978-L1992)、[Codex list](https://github.com/agentclientprotocol/codex-acp/blob/71ac83e8f1cef0ebf2d9d4187c534c8005ac2dd2/src/CodexAcpClient.ts#L1715-L1766)、[Claude list](https://github.com/agentclientprotocol/claude-agent-acp/blob/2c2c6008bfbb2f510e3d5fafb7b1ef0ca94ce243/src/v1/acp-agent.ts#L2398-L2430)。

Khor 的 catalog 会在明确支持 archive filter 时合成 false，以上结论已考虑这个分支；不能只看 list 缺字段就下结论。[catalog 实现](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/acp/src/session_catalog.rs#L115-L145)。Zed 的索引导入不要求 external archived=false / Ended；其保存的 archived=true 是自己的侧栏状态，与外部 writer 是否结束无关。

修复方向不是把 Unknown 改成 Ended，也不是删除真实运行互斥。应把**登记索引、观察历史、申请继续运行**分开。保存索引不取得执行控制；继续运行时使用可验证的本地租约/已知冲突及 provider 返回结果，并明确失败。若保留“外部所有宿主均确认结束才允许接管”的更强产品政策，就需要专门的身份/协调协议，不能期待普通 ACP SessionInfo 提供证明。

### 3.3 首次恢复可能选了无历史重放的路径

`crates/acp/src/lib.rs` 在有外部 session ID 时，只要 resume 存在就立即 `session/resume`；只有没有 resume 才尝试 load。调用未提供“本地显示历史完整性”的选择依据。这与 Zed 已发布版本的 replay-first 顺序相反。[Khor open](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/acp/src/lib.rs#L1316-L1351)、[Zed open](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view.rs#L1435-L1468)。

Khor Journal 已有正确基础：load 新建完整 replay generation，resume 在既有记录后追加；没有旧 manifest 时会创建空记录。这些基础没有在协议选择处连接起来。因此缺少完整本地历史的首次外部恢复可出现“上下文恢复了，旧消息没有显示”；这是一条可达路径风险，不等于每个当前导入都能绕过上一节准入而触发。[Journal](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_content/journal.rs#L342-L420)。

应根据打开目的、已持久历史、协商能力决定 replay；不要简单把所有温重连也改成强制 load。没有 replay 的 provider 应明确告知只恢复上下文；不能自动把旧消息缺失画成空白成功。

### 3.4 只读扩展有依据，但不能强加给所有 ACP agent

当前内置两个 adapter **真的支持** `_meta.sessionRead.supported` 与 `_session/read`，无需冒充 AIR。Codex 通过只读 App Server API 读历史；Claude 读 transcript，不 resume writer。这个能力可以继续用于用户要求的外部运行中预览。[Codex 合同](https://github.com/agentclientprotocol/codex-acp/blob/71ac83e8f1cef0ebf2d9d4187c534c8005ac2dd2/docs/session-read.md#L1-L26)、[Claude 合同](https://github.com/agentclientprotocol/claude-agent-acp/blob/2c2c6008bfbb2f510e3d5fafb7b1ef0ca94ce243/docs/session-read.md#L1-L21)。只读不代表零成本；Codex reader 仍会启动其 App Server 并检查认证。[实现](https://github.com/agentclientprotocol/codex-acp/blob/71ac83e8f1cef0ebf2d9d4187c534c8005ac2dd2/src/CodexAcpServer.ts#L2080-L2114)。

Khor 只读资格检查要求该扩展或三类已适配 native reader；这是额外功能合同，不是普通 ACP v1 的最低准入。[只读资格](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_import.rs#L114-L132)、[实际 read 请求](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/acp/src/session_read.rs#L265-L285)。只有 load 的未知 agent 仍应能接入和在用户明确打开后继续；对外部只读预览明确显示不支持，不能把 agent 整体隐藏，也不能偷偷 load。

### 3.5 验收证明了部分实现，却未约束完整互操作结果

现有 fixture 默认提供 archive/read 等字段，而且单元测试显式断言“缺 archived 就 archive_unknown”。这能证明代码遵守当前政策，不能证明这个政策兼容普通上游 session/list。已有取消、游标、预算和持久化测试仍然有价值；缺的是实际 launch pin 下从发现、登记、首次打开到旧消息可见的产品合同。[fixture](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/acp/src/bin/acp-import-fixture.rs#L18-L49)、[政策测试](https://github.com/colehank/khor/blob/7277017a498ce8256ad34a2ff1fa2592e8ded6e4/crates/node/src/session_import.rs#L899-L918)。

## 4. 建议按现有架构收敛，避免再补一层

保留既有 `AgentSpec`、catalog、Observation、Journal/message_store 和执行租约。统一它们的事实与操作边界，不新增一套平行会话存储。

1. **统一 agent 目录事实。** 一处合并显式配置、安装探测、registry 预设；分别记录 program/config 来源、可执行启动路线、握手版本与能力、最近错误。创建、导入、设置读取同一份；产品名和头像只用于显示。显式配置可前台查询，后台探测仍有限流和冷却。
2. **索引登记独立。** 机器 + agent 配置身份 + 原生 session ID 是来源键。勾选导入只保存该来源索引；不创建执行实例，不用 Ended 或非标准归档字段阻挡登记。新建、外部观察、接管、fork 保留独立意图与结果。
3. **明确打开策略。** 只读优先已保存视图、协商 read 扩展或合格 native reader；缺能力显示原因。首次明确继续且无完整本地视图，选择完整 replay 的 load；已有匹配的完整记录才允许无 replay resume。失败保留旧视图，不假成功、不静默新建，不把 Busy 当成历史内容。
4. **消息与运行连接分离。** 沿用 Journal 的完整 replay 原子替换和 resume 追加，记录历史是否完整及来源代次；加载/取消途中不覆盖最后完整版本。provider ID、展示历史、运行状态、读取状态各有字段；只读读盘不是 agent 正在执行。
5. **错误可定位。** 区分未发现可执行文件、未配置启动、未登录、不支持 list、不支持只读、不支持 replay、目录失效、源会话消失、writer 冲突、网络断开。记录阶段、机器、配置身份、adapter/protocol 版本及脱敏错误码；不能都表现成空列表或持续 Busy。

执行顺序：**先修索引/恢复策略及合同测试，再统一检测事实，最后做能力 UI 与后台成本调优。** 不以引入 v2、扩大产品白名单或再加一份原生历史 parser 替代这些修复。已有外部观察的非侵入要求继续保留。

## 5. 下一轮可验收的清单

| 场景 | 必须验证的结果 |
| --- | --- |
| 未知名字但明确配置的 ACP agent | 不依赖产品白名单出现；按握手分别开放 new/list/load/read；前台查询不被安装检测挡住 |
| 只有官方桌面应用，没有 CLI | 展示探测事实；不能声称 CLI 可运行；有合格 reader/adapter 才显示相应历史 |
| 普通 v1 list，无 archive/read 私有字段 | 条目可以登记；不会因缺非标准元数据而消失；只读能力不足明确提示 |
| 首次外部继续，同时支持 load 和 resume | 请求完整 replay；已有 user/assistant/tool 历史可见，和模型延续的来源身份相同 |
| 只有 resume | 若无本地完整记录，明确旧历史不可显示；不能暗示已完整导入 |
| 已有完整、匹配的本地历史 | 重连不重复拼接旧消息；允许有依据的 resume |
| 其它宿主仍在运行 | list/登记/只读不偷偷调用 load/resume；继续时冲突保留只读视图、显示具体原因；Unknown 不冒充 Ended |
| 读写取消、目录变更、reader 或连接失效 | 保留最后完整消息及游标；过期异步结果不改当前会话；不残留 Busy |
| 当前两个 launch pin 的真实协议冒烟 | 记录实际 initialize/list/read 能力与字段，不使用 Lab 旧版本标签；在受控构建环境验证，不能拿 mock 结果替代 |
| 安装版跨平台验收 | 用 Windows 原生环境与实际安装来源验证检测/启动/导入，逐项区分 CLI 与桌面应用；包含首次打开历史与故障恢复 |

本轮没有对真实安装版持续 Busy、导航帧耗时或更新窗口阻碍完成复验，外部客户端源码不能证明这些问题已经修好。与它们有关的结论应由阶段日志、性能轨迹和安装版验收补足；不能把本报告的架构对照当作运行性能验收。

---

# 附录 A：Zed 已发布版本的逐路径证据

This section is source research, not a live interoperability test. No agent was installed, built, launched, authenticated, or asked to load a real session.

## Source baseline and version limits

- The latest published Zed release observed was **v1.32.0**, published **2026-12-09 16:06:59 UTC**. Its tag resolves to **`53049128656d3c46bf910399794d78b2ae83c10e`**, committed **2026-12-09 15:03:53 UTC**. Unless stated otherwise, source links below use this released commit. [Release](https://github.com/zed-industries/zed/releases/tag/v1.32.0), [commit](https://github.com/zed-industries/zed/commit/53049128656d3c46bf910399794d78b2ae83c10e).
- Current `main` was independently pinned to **`7d0c075aec33f8adcf0dd800eaf02e3ab7d1a586`**, committed **2026-12-12 07:53:15 UTC**. Its relevant history import and load-first behavior agrees with the release. The dependency is already different: release pins ACP Rust SDK **5.5.1**, while this `main` pins **5.8.0**. Treat SDK/protocol and agent-adapter versions separately. [Main commit](https://github.com/zed-industries/zed/commit/7d0c075aec33f8adcf0dd800eaf02e3ab7d1a586), [release dependency](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/Cargo.toml#L543), [main dependency](https://github.com/zed-industries/zed/blob/7d0c075aec33f8adcf0dd800eaf02e3ab7d1a586/Cargo.toml#L518).
- Zed's registry source is a **dynamic latest registry endpoint**, with a one-hour refresh throttle; installed external-agent versions therefore are not one universal adapter version bundled into the Zed tag. Registry metadata supplies versions and distributions; custom commands can run another version entirely. This research does **not** infer today's Claude/Codex capabilities from an old Zed release, an old adapter, or an issue report. [Registry source](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/project/src/agent_registry_store.rs#L20-L52), [custom/registry dispatch](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/project/src/agent_server_store.rs#L414-L495).

## 1. Agent registration and launching are extensible

Zed supports arbitrary configured ACP programs through `agent_servers.<name>` with a custom `command`, `args`, and `env`. The released implementation builds a `LocalCustomAgent` directly from each custom settings entry; the program need not match a fixed product detector. Registry entries are a separate installation path, including platform compatibility checks. This is positive evidence of a generic client extension point, not proof that Zed never performs product-specific checks elsewhere. [First-party custom-agent instructions](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/docs/src/ai/external-agents.md#L161-L180), [settings registration](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/project/src/agent_server_store.rs#L414-L448).

The custom command merges the project environment, configured environment, and extra arguments. Connection resolves the registered command and starts ACP over standard input/output. For a remote project, transport creates a remote command through Zed's remote client; for a local project it spawns locally. Thus configuring and launching an ACP server is distinct from detecting an already installed native CLI or desktop app. [Custom command resolution](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/project/src/agent_server_store.rs#L1816-L1845), [connect](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_servers/src/custom.rs#L260-L284), [local/remote stdio launch](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_servers/src/acp/transport.rs#L52-L105).

## 2. External history import first imports metadata, not transcripts

The released **Import Threads** modal obtains entries from configured external agents and requests an ACP connection. It asks the connection for its session-list interface, then paginates `session/list`. On import it saves local `ThreadMetadata`: agent/session IDs, title, timestamps, work directories, remote connection, and `archived: true`. Existing session IDs and entries without work directories are skipped. **This is an index operation; the import handler does not load every transcript.** [Configured agents](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/thread_import.rs#L154-L201), [connect/list](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/thread_import.rs#L689-L744), [pagination](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/thread_import.rs#L794-L819), [import/save](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/thread_import.rs#L352-L387), [metadata construction](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/thread_import.rs#L855-L888).

Zed therefore delegates discovery and native-history compatibility to the selected agent/adapter. This path does not parse arbitrary CLI JSONL files or desktop app databases itself; it only receives what that agent exposes through ACP. The first-party documentation describes the same flow: imported rows are archived, and opening one restores it for continuation. It cannot establish that every normal agent can list every native CLI/desktop transcript. [Documented import contract](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/docs/src/ai/external-agents.md#L188-L196), [v1 response mapping](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_servers/src/acp/v1.rs#L295-L334).

The import loop does **not** require external `archived == false` or positive `Ended` lifecycle evidence. `archived: true` is newly assigned Zed sidebar state, not external ownership or termination evidence. This is a bounded finding about the traced import/open paths; it is not a claim that arbitrary concurrent external continuation is conflict-free. [Import predicate and assignment](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/thread_import.rs#L855-L888).

## 3. Opening a session prefers history replay

The decisive released-client order for an existing external session is:

1. If `supports_load_session()`, call **`load_session`**.
2. Otherwise, reconnecting retained input is rejected because it requires full replay.
3. Otherwise, if `supports_resume_session()`, call **`resume_session`** and set `resumed_without_history = true`.
4. Otherwise, show an unsupported loading/resuming error.

This order is **load before resume even when both are advertised**. It applies to the common existing-session open path, rather than automatically treating every resumed ID as already having a complete local transcript. [Released open decision](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view.rs#L1435-L1468), [same current-main decision](https://github.com/zed-industries/zed/blob/7d0c075aec33f8adcf0dd800eaf02e3ab7d1a586/crates/agent_ui/src/conversation_view.rs#L1447-L1480).

For ACP v1, support comes from the negotiated `load_session` flag and optional session resume capability. Load sends `session/load` with session ID, working directories, and project MCP servers, and marks the open as replaying history. Resume uses its separate request and marks it as not replaying. Zed does not require Khor's private **`_session/read`** extension in this path. **The load operation is an active agent session open, not a guaranteed read-only preview.** [Capability checks and v1 RPCs](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_servers/src/acp/v1.rs#L1565-L1667).

The resume-only fallback is visible to users: `ThreadView` shows an informational **Resumed Session** callout explaining that previous messages cannot be viewed even though the agent continues its context. This distinguishes agent-context restoration from transcript restoration. [Notice implementation](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view/thread_view.rs#L13464-L13473), [render condition](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view/thread_view.rs#L14190-L14196).

## 4. Native persisted transcripts and external ACP replay are different paths

The local sidebar `ThreadMetadata` is explicitly lightweight routing metadata, without message contents. `AgentPanel` passes its persistent `ThreadStore` only when the server downcasts to **`NativeAgentServer`**. The observed external open path obtains a connection and requests load/replay; it does not hydrate a saved external transcript before choosing resume. This is evidence about that implementation path, not an exhaustive claim that no external data is ever cached or logged. [Metadata structure](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/thread_metadata_store.rs#L347-L367), [native-only ThreadStore](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/agent_panel.rs#L4738-L4744), [external open](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view.rs#L1390-L1479).

Zed's **native** agent owns its database representation: it loads `DbThread` from `ThreadsDatabase`, reconstructs `Thread::from_db`, and has a worker that saves thread payloads. Its `NativeAgentConnection::load_session` opens that native thread. This supports reopening Zed-owned history without asking an external CLI process for replay; it does not implement universal ingestion of another product's history. [Native DB load](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent/src/agent.rs#L1781-L1818), [native persistence](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent/src/agent.rs#L2009-L2035), [native session load](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent/src/agent.rs#L3317-L3342).

## 5. Negotiated features, versions, and unsupported/error UX

In the normal v1 transport, Zed initializes with protocol v1, declares its own client capabilities, and checks the returned version against its minimum. It creates the session-list interface only when the agent advertises the optional list capability. Generic registration does not imply list, load, resume, auth, or full transcript support. [v1 initialization/version check](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_servers/src/acp/v1.rs#L667-L684), [list capability gate](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_servers/src/acp/v1.rs#L714-L729).

The release also contains a **feature-flagged ACP v2** route. With the ACP beta flag, it tries v2 first; lower/invalid negotiation outcomes trigger a fresh v1 attempt, while other failures propagate. Its abstract `load_session` uses v2 `session/resume` **with replay from Start**, while abstract resume omits replay. Consequently, method names alone are insufficient across protocol versions: the replay request is what matters. [Protocol selection/fallback](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_servers/src/acp.rs#L137-L180), [v2 negotiation](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_servers/src/acp/v2.rs#L425-L444), [v2 replay request](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_servers/src/acp/v2.rs#L1090-L1095), [v2 abstract load/resume mapping](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_servers/src/acp/v2.rs#L1526-L1554).

The import modal distinguishes fetching, ready/count, unsupported list capability, and connection/list errors. Only a ready agent with a positive importable count is selectable. Later opening can still fail: import availability is not proof of load support. Load errors distinguish installation failure, process exit with stderr, and other failures; users get **Retry** and copy-error controls. Retry restarts the cached connection. [Import statuses](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/thread_import.rs#L107-L125), [error callout and retry](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view.rs#L3422-L3466), [restart implementation](https://github.com/zed-industries/zed/blob/53049128656d3c46bf910399794d78b2ae83c10e/crates/agent_ui/src/conversation_view.rs#L1267-L1274).

## 6. Implications and limits for Khor

| Comparison | Evidence-based implication |
| --- | --- |
| Generic agent support | A registry plus arbitrary command registration gives a broader connection surface than a product installation allowlist. Session capabilities still require runtime negotiation. |
| External history import | Model the import index separately from transcript retrieval and writable continuation. A metadata row can exist before a transcript is loaded. |
| Visible old messages | For an explicit open-and-continue operation with no proven complete local transcript, Zed's load-first policy is a concrete reference. Resume-first can restore context while leaving old messages absent. |
| Read-only preview | Zed's external open is **not evidence** that standard load is safe for Khor's noninvasive preview requirement. It launches/connects an agent, provides work directories/MCP configuration, and opens a usable session. |
| Ownership/lifecycle | Zed's traced import/open does not impose Khor's positive-ended/archived-false policy. That demonstrates a client policy difference, not a protocol guarantee against concurrent external writers. |
| Client-owned transcript | Khor can display its own persisted transcript without attaching; that does not establish a generic way to read any external product's native archive. Zed's native database and external replay distinction is instructive. |

The useful lesson is to keep **register/connect**, **list/import metadata**, **read or replay transcript**, and **continue the session** as explicit capabilities and operations. Zed makes external continuation accessible with negotiated load/resume and honest fallback UX; it does not solve the additional requirement of previewing arbitrary remote sessions without starting or attaching an agent. The latter still needs a separately justified read-only extension or a qualified native-history reader. Khor's `_session/read` extension must be labeled as an extension, not as mandatory standard ACP support.

Research limitations: source and published documentation were inspected; no runtime ownership collision, agent auth, remote process launch, real transcript replay completeness, or adapter-version matrix was exercised. A list response is only as complete as the selected agent/adapter, credentials, configuration directories, and environment permit. Protocol support is not proof that a particular desktop history store is accessible.
