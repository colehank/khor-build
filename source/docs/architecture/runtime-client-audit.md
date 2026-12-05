# 桌面客户端迁移核对

本表是 [运行架构计划](runtime.md) 阶段 3 的执行清单。入口初次核对基于 `b532f043b`，后续导入功能源码更新到 `7ced265f1`，完整组件包已经通过统一 CLI 找到或启动常驻节点。这里继续检查窗口内每次业务操作是否仍构造另一个 `Node`，以及写入、事件和缓存是否由常驻节点统一持有。

## 入口清点与当前状态

`apps/gui/core/src/lib.rs` 的 `open`、`open_async`、`try_open` 直接构造节点。下面列出的是实际调用点，仍须逐项核对节点方法内部是否先转交。单纯看见 `open_async` 不能证明操作在 GUI 内执行。

| 范围 | core 入口 | 当前核对结果与下一步 |
| --- | --- | --- |
| 设备写入 | `pin_device`、`set_watch`、`set_receive_dir`、`forget_device`、`rename_machine`、`set_machine_paused` | `393a141a6` 已把六个普通入口改为异步常驻 IPC，成功写入由节点通知读者；`b905db69b` 给进程内 API 使用已有节点。缺少新能力及过大列表仍保留旧式回退。三项 IPC 与一项进程内 API 回归在官方 macOS `46281701938` 和 Linux 合并候选 `f47141b52` 均通过。GUI/CLI 并发、NFS 发布及真实 App 刷新仍须验收。 |
| 显式同步发起端 | `sync_now` | `2ebd7118a` 把本机转交移到构造 Node 之前，Node 原入口共用该类型化调用；已发送后的错误不进入单次同步回退，缺少常驻时沿用原路径。`bde6cd318` / `058253568` 增加持初始化锁、回包丢失及无常驻回退回归。`37ec67bfe` 拒绝把端点读取 / 解析错误当作无常驻。Linux 合并对照 `/tmp/khor-client-controls-v2.xllaLNRz` 中，正确夹具验证旧树 1 通过 / 4 失败，候选五项全部通过。官方 macOS 复跑已加入同一组用例；真实 App 的同步动作继续验收。 |
| 连接诊断 | `connections` | `a59875f91` 增加三项真实回归，`f6226fafd` 把活连接查询移到 `NodeClient`；无常驻及无应答只读本地中继配置，不初始化身份、信任或文档。设备名称使用现有设备查询，旧版或超大表仍沿用该查询既有回退。Linux 合并对照 `/tmp/khor-client-controls-v2.xllaLNRz` 已验证旧树三项失败、候选三项通过。官方 macOS 复跑加入同组用例；早期缓存与启动 gate 准备失败单独归档。 |
| 工作区与最近访问读取 | `workspaces`、`recents` | `fb28a75bc` 把原有行结构、设备名映射与每机器一次事实读取移到节点；本机 IPC 按查询版本 6 协商，本进程 API 使用已有 Arc<Node>，桌面改为异步入口。坏回复不回退，无常驻 / 旧能力 / 超大表保留原有兼容边界。源码 `31970b15e` 的 Lecun 正确旧树四项失败、一项兼容控制通过；候选五项和七项 IPC 回归全部通过，实际生成的两种列表行字段保持原约定。`full-plan-20261129/places-controls-complete.tar.gz` 已收齐。macOS `46302271363` 已在物理路径与临时目录别名的夹具比较处失败；`38b3bb09b` 修正预期路径并加入下述写入，`46304448284` 的相关十项已通过；该整轮随后在签名 SSH 清理失败，不能称原生整体验收通过。时间戳迁移及 Linux 控制见下行；导入与其他事件入口继续执行。 |
| 工作区与最近访问修改 | `ws_add`、`ws_rm`、`ws_pin`、`recent_visit`、`forget_recent`、`forget_recent_by_device` | `38b3bb09b` 增加独立常驻能力、六种类型化操作、有限工作 / 等待席位、未确认回应及读者唤醒；本进程 API 复用已有节点。Lecun 同一夹具旧树 7 通过 / 3 失败，候选十项全部通过，六项回包丢失及移动源码约定通过。`full-plan-20261129/place-writes-controls-complete.tar.gz` 已收齐。macOS `46304448284` 的十项与六项丢回包已通过，整轮仍因后续 SSH 失败未过；远端目录、实际 App、取消与超大请求的最终归属仍须验收。 |
| 工作区时间戳 | `workspaces::touched` | `15285ad34` / `9f051a471` 将既有请求的常驻转交移到构造 Node 之前，API 复用已有 Arc<Node>，本机读取使用有限阻塞席位。Lecun 正确旧树 11 通过 / 3 失败，当前候选 14 项列表与 7 项回包丢失全部通过，静态移动约定通过；保留路径、毫秒、空值和未知设备规则。失败准备轮和公开导出修正均在 `full-plan-20261129/timestamp-and-portable-controls/`；官方 macOS `46309101879` 已完成成功，实际 places target 14 项与七项丢回包通过，完整原生关闭和 scratch SSH 也通过；冻结来源仍为 9f，当前库存候选 171、真实 App、远端与平台验收继续执行。 |
| ACP 来源导入 | `import::session_import` | `7325beb45` 在构造 Node 前复用原本机消息与来源 / 16 KiB 校验，API 使用已有 Arc<Node>；已投递失败不另开节点，原动作令牌和结果未知规则保持。Lecun `ce540a5be` / `7325beb45` 相同夹具红 1 通过 / 4 失败，绿 5 项全过，8 项回包丢失与移动静态约定通过；既有导入单测 8 项与真实 IPC / QUIC 提供方回归 1 项也已通过，见交接与 `full-plan-20261129/import-owner-*` / `import-wire-*`。旧候选列表和批量导入两个入口语义不同，后继 `2b0d178ca` 用独立能力迁移；正确旧树 `804f64d4a` 3 通过 / 5 失败，候选 `7ced265f1` 八项全部通过，九项丢回包与移动静态约定通过。原 E0507 夹具准备失败保留。真实 App、旧能力 / 大帧兼容和移动接续继续验收。 |
| 账户写入 | `register_account`、`remove_account`、`pin_account`、`rename_account`、`update_account` | core 构造普通或前台节点。继续追到凭据和账户文档的实际写者，保证密钥仍只在本机既有边界内处理。 |
| 网络设置与设备外观 | `set_preferred_relay`、`restyle`、`network_settings`、`set_network_policy`、`relays`、`set_relays` | core 仍打开节点。需要区分仅本机设置和复制文档，核对节点重启、当前网络修订及变更事件。 |
| 配对与信任 | `invite`、`pair`、`waiting`、`approve`、`root_words`、`leave` | core 仍打开节点。`pair`、`sync_now` 的注释和既有实现有常驻转交路径，继续验证是否在构造节点之前即可转交。恢复词按原有显式查看约定处理。 |
| 查询与诊断 | `journal`、`journal_report`、`reach_probe`、`face_choices`、`find`、`quota_board`、`day_strips`、`usage`、`doctor`、`agents`、`machine_log`、`agent_recognition` | 逐项确定由常驻节点回答的数据，保留平台原生对话框等纯客户端操作。`list_sessions` 已有常驻快速路径，需要保留旧版及无节点回退的边界测试。 |
| 任务和会话控制 | `post`、`doctor_fix`、`reset_identity`、`takeover`、`takeover_term`、`khor_agent_in`、`retry_transfer`、`stop_transfer`、`open_term_on` | 继续沿真实调用链核对已经存在的转交，尤其取消、结果未知及创建去重，避免超时后重复执行。 |

## 其他模块的直接构造点

补充核对始于 `058253568`，当前入口状态随各批更新。先查图中的构造函数调用关系，再用 Rust 源码的限定调用确认；图中同名 `open` 的部分边会关联到 TypeScript 的窗口打开函数，这些边不能当作 Node 构造证据。原始命中清单为证据目录 `full-plan-20261129/desktop-node-construction-census.txt`，其中包含早期已迁移入口、测试、注释和兼容分支，不能直接把行数当作待迁移数量。

| 范围 | 实际模块与入口 | 后续核对 |
| --- | --- | --- |
| 复制元数据 | `workspaces.rs` 的 touched；`import.rs` 的导入设置与任务 | 列表与六类修改的已验证入口见上表；时间戳已完成本轮 Linux 归属控制；ACP 来源与旧候选列表 / 批量导入已通过本轮 Linux 控制；其余事件继续收口，保留排序、去重、目录校验及旧版互通。 |
| 终端及历史 | `term.rs` 的 ended、history、prompt、scroll、pane_history；`history_export.rs` | 已迁移的附件和接续之外仍有直接构造。核对现有内容协议可复用的请求，保留历史游标、权限和导出文件归属。 |
| 文件与开发工具 | `files.rs` 的拉取、临时拉取、打开和搜索；`file_handoff.rs`；`git.rs`；`code.rs`；`web.rs` 的借网 | 远端数据与管道由节点提供，客户端的原生文件管理器、应用打开及交付仍按原有平台边界执行。实际安装版文件打开 Busy 留在原计划验收阶段。 |
| 智能体与订阅 | `agents.rs`、`subscriptions.rs`、`add.rs` 的发现及注册；`console_complete.rs` | 区分本机提供方发现、凭据交互和节点查询，避免将桌面原生授权提示转到无界面的进程后丢失。 |
| 命令台 | `console.rs::run_in`、`publish` | 当前执行和每次发布公有回执都会构造 Node。迁移时保留命令令牌、持久检查点、凭据只在本机以及复制回执脱敏，不能用超时后重放替代现有语义。 |
| 启动与条件回退 | Tauri 启动分支、开发 bridge、`tabs.rs`、`chat.rs`、`resource_preview.rs` 及部分文件交付分支 | 逐项区分完整桌面包、移动前台节点、开发夹具和旧版/超大回复回退。已有常驻路径不能因发现源码命中而改成另一套选路。 |

## 现有路径与验收约定

- `face_edits::session` 已给会话置顶、标题和已读操作提供常驻入口，原有兼容回退和结果未确认语义继续保留。它可作为设备写入迁移的参照，新增消息必须有相应能力协商，不能向只支持会话修改的旧端点盲发。
- 完整桌面包通过 `desktop_start::connect_or_launch` 启动或连接外部节点。源码开发版和移动端仍有各自进程内节点入口，不能据此宣称正式桌面包仍持有业务节点，也不能用开发版代替安装包验收。
- 先补同一节点实际写入与事件回归，再用 macOS 和 Windows 安装包完成 App、CLI、用户服务并发、关窗、Quit、重开和错配回退。实际安装版文件打开 Busy 按 `runtime.md` 原阶段执行。
- 长期资源测量使用最终候选。旧版基线、Linux 桥接测试和官方 runner 的契约测试各自保存，不能替代真实 App 生命周期与移动真机接续。
