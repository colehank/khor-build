# Khor 运行架构迁移交接

状态核对于 **2026-11-30 09:41 SGT**。运行架构迁移仍在验收，当前优先收尾 Linux 节点的同步稳定性，再推进正式安装包与跨平台验收。[运行架构与迁移规划](runtime.md)

## 接续入口

- 工作树为 `/Volumes/disk0/Khor/worktrees/current/khor-runtime-architecture`，分支为 `feat/runtime-architecture`。本轮从干净的 `bbc4580af` 接续。显式同步实现为 `47aaeddd4`，快照诊断为 `0a7a5d28b`，恢复路由快照复用为 `de040a002`，回归测试为 `a9877bc6e`。发行基线为 `main@31f35c3c4`。
- 原始证据和隔离测试脚本存于 `/Volumes/disk0/Khor/evidence/runtime-architecture/20261129-node-server`，下文简称证据目录。`lecun-runtime-soak-run.md` 记录更早的试验与远端路径。仓库内的 `runtime.md` 是阶段顺序、性能预算和完成判据的权威文档。
- 持续遵守当前分支的测试范围。Mac 本机只做源码操作，本轮开始时数据盘可用 119 GiB。构建在 Lecun 上以单个 Cargo job 运行，Turing 只做低优先级的隔离复测。Turing `/tmp` 在系统盘，本轮收尾采样余量约 51 GiB，测试 NFSv4 位于 `/nfs/t1`，余量约 47 TiB。新的试验使用各自的临时 HOME、运行目录、进程与网络命名空间。发布、合并与生产实例变更另需授权。

```sh
cd /Volumes/disk0/Khor/worktrees/current/khor-runtime-architecture
git status --short --branch
git log -10 --oneline
```

## 完整计划执行状态

完整目标继续覆盖 `runtime.md` 第 1–6 节。以下按第 5 节阶段与第 6 节矩阵定位当前欠项，最终候选需要对应平台、构建身份和真实入口的证据。

| 范围 | 已有依据 | 当前仍须完成 |
| --- | --- | --- |
| 阶段 0，资源基线与现场内存 | Linux 空闲、详情、密集进程表、LAN、宿主容量与 macOS 安装版采样均已归档 | 现场 GiB 增长的根因及修复后同负载曲线，最终候选的完整性能窗口 |
| 阶段 1，宿主改名与混合版本 | Linux 真实旧版 PTY/ACP 往返，macOS 开发产物双形态，租约与旧目录保留 | 最终签名安装事务，Windows 原生宿主及旧版往返 |
| 阶段 2，节点与监督 | 独立及内嵌节点、轻量 keeper、就绪、重启、失败回退、NFS 归属和显式同步栈路径 | NFS 标题延迟、列表 Busy、在线同步积压清空，最终候选各平台原生安装验证 |
| 阶段 3，桌面作为客户端 | 完整组件包的统一 CLI 启动入口，查询、会话操作、终端及重连的节点入口与 Linux 桥接回归 | 对剩余桌面修改和事件入口完成逐项清点，真实 App 与 CLI、用户服务并发，关窗、Quit、重开、错配及回退 |
| 阶段 4，资源 | 旧版与开发候选的空闲、三轮容量、真实 LAN 以及泄漏/故障夹具 | 最终构建的三轮空闲和容量、LAN 争用、72 小时负载、100 小时空库与现场四天负载 |
| 阶段 4，平台与包 | Linux 正式旧包首装、签名升级回退和候选测试信任根切换，移动端静态依赖检查 | 最终候选 Linux/macOS/Windows 安装包与活会话升级回退，iOS 和 Android 包内组件及真机锁屏切网接续 |
| 第 6 节故障矩阵 | Linux 已有输入断点、ENOSPC、宿主崩溃、端口/钥匙、普通停服与完整退出等记录 | 将最终构建逐项映射到矩阵，补齐原生并发、真实整机重启和平台特有生命周期缺口 |

### 最新接续状态（2026-11-30，严格库存快照与真实内存门）

源码与测试 HEAD 为 `b79d58e5863688f23c85a1b0af80670ec4f5363b`，本地 `feat/runtime-architecture` 已接入严格设备快照的库存读取。完整改造尚未完成。`96dcce854` 的 Web 分车道候选已跑到真实内存断言，但仍未满足原 32 MiB；不能把下降幅度或既有 macOS 49 的通过记录当成当前组合候选验收。

| 本轮范围 | 实际结果 | 来源与原始证据（相对 `full-plan-20261129/`） |
| --- | --- | --- |
| 171 优化节点与物理短测 | 同一优化控制器六项实际 flow 全过后完成 Node 构建并封存，节点 SHA-256 `8801a9fc6f42caca77351ab0a26d12571d89b7f722d3a5f9c3111a8677a30a2d`。默认栈、65 s 冷等待、无 open_shell 的同步返回 0 / 65473.76 ms，PID 150 / startTicks 348563622 保持，三台对端随后 77.83 / 82.14 / 135.84 ms 可查询。两台报告已移动字节，第三台 devices / receipts 仍待处理，五个离线超时 | 构建 `/tmp/khor-inventory-optimized-qualified.TvdWFW2C`；`inventory-optimized-qualified-terminal.tar.gz` 25 文件，SHA `c29756b4d24671a2cb2fb03b624b53d939c793e91849601e138827d87248a69e`。现场 `/tmp/khor-inventory-optimized-production-verify.LfjOcxWz`；97 文件 `inventory-optimized-production-field-terminal.tar.gz` SHA `a0fc97b6367f989c0ccc3a461998e617cc4bf8a7892a9e468941163049648df4`，摘要同名前缀 `-summary.json`。优化 ELF 已剥符号，原冷函数探针明确 unavailable / false；不能冒称该轮实际命中函数。非优化 171 的最终 GDB 命中证据仍单列保留 |
| NFSv4 / ext4 标题 | 同批优化 171 的标题传播分别 79603.34 / 13313.45 ms；open_shell 首次成功分别 12874.72 / 1337.41 ms；本轮两侧列表未采到 Busy。NFS 仍有 RPC 文件等待，ext4 未采到；一次短测不关闭旧列表 Busy、NFS 延迟或在线积压 | 上述现场归档、`preflight.log`、逐线程 `storage-waits.jsonl`、实际两端 strace。保留原默认构建 171 的 99869.04 / 21054.60 ms 与两次 5 s 列表超时。只有 syscall 编号的周期采样不能定位到具体文件 |
| 严格设备快照库存读取 | 真实持写笔对照旧树 opening / answer 均额外开笔 1→2，刷新和坏块恢复正控制通过：父结果 2 通过 / 2 失败。候选四项全过且笔数保持 1→1；外部真实发布会刷新，坏不可变块保持原 mutable 恢复且不改坏块。七项既有存储父控制、doc-state 28 / 3 ignored、trust 20 均过 | 独立红 `d2061fde252547cbe208bbd8fbc7e717847b0465` / 绿 `f8fe0e128d740afc33ca07fa1d74cc766d18c8b5`。实际 `/tmp/khor-inventory-snapshot-controls.UG8ENreL`；39 文件 `inventory-snapshot-controls-terminal.tar.gz` SHA `6ca9a1ea86c1a13df5fa1f0411a9cf6fbf8d21e38a1c81bed076a7060f1cf8ef`，`inventory-snapshot-controls-summary.json`。接入本分支的测试 `c61eccbc1`、实现 `8b15da97a`，尚无组合候选整体验收 |
| 内存夹具准备错误 | 原 TQS 控制在 sysfs 检查处失败，尚无 HTTP：网络实际只有 lo，继承 sysfs 却显示宿主接口。`803b8e353` 改读 `/proc/net/dev`。后继 jwq 又因只创建 Node / Web、没有 serve 循环而第一读 HTTP 400；独立冻结镜像探针确认错误正文。`b79d58e58` 补真实 `serve_with` 与正常 shutdown / join。两份都不是有效内存红灯 | 原归档 `memory-lane-controls-terminal.tar.gz` 17 文件 SHA `1ad84c05815c85f18eb1b53162028d6f909d414e87b59684ca679f1056a0a2e3`；`memory-lane-procfs-terminal.tar.gz` 18 文件 SHA `65dee54e75a8a6812c971c2a70eb7751bdcc41d6df3529ae296980fe3500eaf2`。`memory-http-fixture-diagnosis.json` 记录独立网络 / HTTP 原因。jwq 的只读观察器错误路径另已修正并收齐原证据，没有重启测试 |
| 相同真实内存门，候选仍失败 | 红 `73e0477e6` / 绿 `e731860b3` 使用完全相同修正夹具，只有 Web 车道实现不同。两侧各完成一次 12 MiB 预热 + 80 次全量校验，PID / birth / 镜像核对且正常退出。PSS 增长 203220 / 43034 KiB，中位数 1096.5 / 1071.0 ms，p95 1143 / 1124 ms；均在原 32 MiB 断言失败。原先未能发出 HTTP 的失败不能拿来代替此处红灯 | `/tmp/khor-memory-real-serving.wCEuBrbV` exit 1，29 文件 `memory-real-serving-terminal.tar.gz` SHA `63985d8abc2b337971a1f68b8ad4bd88de0f7e41b699aee0c57147cd545f751b`；`memory-real-serving-observed-proof.json` 保留两侧全部原标记和逐次数据。全 Web lib / face 因该门失败尚未执行。后继实际默认线程 Node `/tmp/khor-memory-real-resident.qgijP9wn` exit 78，只是前置未过，未构建 / 执行对应内存负载 |
| 正在推进 | 独立 f8 优化控制正在编译，完成严格快照四项与六项真实 flow 才封存节点，随后才运行原三组现场。独立静默诊断已完成：相同冻结红 / 绿各 81 次全量回复、正常退出，10 s 静默前后增长 174972 / 41859 KiB；最后回复后再静默，PSS 反而微增 4 / 3 KiB，剩余驻留不能只归因于立即取样；原 32 MiB 失败保持 | 优化 `/tmp/khor-inventory-snapshot-optimized.cmp2mFZT`，原 controller PID 234127 / startTicks 11842130750；现场已准备 `/tmp/khor-inventory-snapshot-verify.CiQ0To7U`，先等精确封存物，顺序执行 explicit-sync / NFSv4 / ext4。`inventory-snapshot-{optimized,field}-*` 保存输入、SHA、任务与观察器。静默诊断 `/tmp/khor-memory-response-quiescence.HoDmYCa2` 已 complete，PID 240614 / startTicks 11842164946 已结束。12 文件 `memory-response-quiescence-terminal.tar.gz` SHA `7307604d0f647ec507a872856ae57ceb09e84eb217ce8a42c70f71c2f3bf0f7a`，`memory-response-quiescence-summary.json` 与 `run-memory-response-quiescence.{py,sh}` |

另排队独立实际默认线程 Node 内存诊断 `/tmp/khor-memory-full-resident-diagnostic.CGpNdUV6`（PID 243950 / startTicks 11842185569）。它明确保留前置真实 32 MiB 失败，只在核对两侧 81 次请求和正常 owner 退出后单独测量，不声称全 Web 门已过。完整候选 e731 与 171 节点、相同 f6 载体及 `/proc/PID/exe` 摘要核对，仍使用原 32 MiB；`memory-full-resident-diagnostic-input-*`、`-submission.json` 保存范围与入口。当前等同一全局串行构建锁，未重启旧失败目录。

原内存控制器未执行的 Web lib / face 已作为独立后继开始：`/tmp/khor-memory-web-regressions.MW6IYeki`（PID 245253 / startTicks 11842194692），只使用 e731 冻结镜像并核对 SHA，无编译，私有 HOME / PID / network，低优先级。`run-memory-web-regressions.sh` 和 `memory-web-regressions-*` 保存入口。当前 lib 正在执行，尚无通过结论；即使这些既有门通过也不改变内存失败。

三组原长稳仍是原 PID / birth / 命令和工作目录，最近收件于 `2026-11-30T01:32:25Z`（Lecun 原墙钟 `01:23:07Z`，相差 9 分 18 秒）。空库 14.04 h / 总 PSS 69.65 MiB；两组负载 21.27 / 19.42 h，总 PSS 1301.04 / 1331.94 MiB。原控制器分别 3366967 / 11836785573、2884950 / 11834485746、3003703 / 11835151776，未暂停、注入或重启。`read-original-soak-status.py`、`soak-status-current.json` 和带接收时刻的副本保留实际样本。这些旧源码长稳不能替代最终候选窗口。

资源方面，Turing 首次仅 19.95 GiB，先证明三个已终止夹具的 PID / birth 已消失且无 exe owner，再对字节、权限、属主与 xattr 完全相同、所有链接均在已结束私有夹具内的 ELF runtime 缓存去重。共 23 路径，回收 9.78 GiB；原始 inode / mtime 与逐文件摘要在 `inventory-runtime-images-dedup-result.json`，未改日志、租约、清单或 NFS 状态。之后现场逐例结束才做相同去重。当前 Turing 约 29 GiB、Lecun 约 57 GiB / 可用内存约 99 GiB，原 20 GiB / 12 GiB 现场启动门和单 Cargo job 全局构建锁保留。没有触及生产实例。实际安装版文件打开 Busy 仍在原计划阶段，合并 main 与发布另行决定。

```sh
# 源码 / 已结束原门的精确复现输入均在证据 full-plan-20261129/。
# 新任务必须另建私有目录；不要在已结束或正在跑的输出目录重启。
ssh lecun 'cat /tmp/khor-memory-real-serving.wCEuBrbV/state /tmp/khor-inventory-snapshot-optimized.cmp2mFZT/state /tmp/khor-memory-response-quiescence.HoDmYCa2/state'
ssh turing 'cat /tmp/khor-inventory-optimized-production-verify.LfjOcxWz/cases.exit'
# 原优化现场：run-inventory-optimized-field.sh + 原五个 helper 与 SHA
# 严格库存：run-inventory-snapshot-controls.sh、inventory-snapshot-optimized-input-run.sh
# 真实内存：memory-real-serving-input-run.sh、红/绿完整归档与两份 patch
# 补充静默诊断：run-memory-response-quiescence.sh <新远端私有目录>
```

### 2026-11-30 08:27 已归档状态（库存读取隔离与原生完成记录）

最新源码候选为 `96dcce854f196019b918a2bf2f94ac27f5f984d9`，其中 Web 分车道工作队列待真实红绿验收；测试提交为 `692c8f6e1` / `bd38a83e7`。以下库存与现场记录仍对应冻结的 `171fdc9aad1a7bbd50556887114cf52ad751d95c`，不能当成 96 的整体验收。`171` 在此前 `49cac7a65` 上移动同步库存的实际磁盘读取：独立两个工作席、八个等待位置，保留原逐文档加载、摘要编码、失败 / Deferred 与帧预算，完成 opening 后才发原 ask_early。没有把纯读塞入打开 State 的单重写入席，也未更改发布、ACK、fsync 或持久性约定。实际读取取消后仍持有工作席和本轮压缩保护。NFS 标题、列表超时及在线积压尚未关闭，不能把计时器改善当成整轮迁移验收。

| 项目 | 已核对的实际结果 | 冻结来源、原始证据及剩余工作 |
| --- | --- | --- |
| 实际阻塞读取对照 | `ae5ac8540` 加入实际设备 `.epoch` FIFO 与独立 OS 线程有界释放；相同夹具旧树 1 通过 / 2 失败，响应约 555 / 566 ms。`b2c88181` 只把真实 actor 移入自有子进程，旧树仍 1 通过 / 2 失败，opening 567.19 ms。候选四项全过，answer / opening 为 41.20 / 40.35 ms；两个物理读取占满后取消等待者，仍保留两个席位及两份压缩保护，放行后全部释放。编码一致与未知文档失败均实际检查 | 红为 `ae5ac85409aa1a00d84c00b96e1cb20a234e0536` / `b2c8818123a076729f055a9df7e7c40eabc2bfab`；绿为 `171fdc9aa`。`inventory-reactor-initial-controls.tar.gz` 43 文件，SHA-256 `d8f2a299b7642188593ac1ce79b73a6e1fd62c8d2e17c34257ce8b61cbb332e1`，`inventory-reactor-initial-summary.json`。这些为真实阻塞磁盘读取及 Tokio 响应证据，不代表 NFS 端到端性能已达标 |
| 既有控制与默认构建 flow | 同一绿产物完整存储隔离 7 通过 / 1 ignored（包含上述四项，不能相加），传输状态 28 通过 / 3 ignored。显式逐项执行六个 ignored flow，四项通过；原 30 s / 32 MiB 实际边界两项失败。精确前驱 `b2c88181` 的冻结非优化产物也在相同 setup 断言失败；预算与夹具未放宽，失败仍保留 | 后继 `/tmp/khor-inventory-reactor-followup.EgtG07t9` 终态 exit 101；前驱对照 `/tmp/khor-inventory-flow-baseline.h4Pd8nBr` 已结束。`inventory-reactor-followup-terminal.tar.gz` 39 文件，SHA-256 `fe6ac5b005a472f7d2cd3fc374dbecc91830ff1e1f38df1a82659bcad70085cd`，逐用例 `inventory-reactor-followup-summary.json`。同一 171 优化产物的六项真实 flow 现已全部通过，保留原 30 s / 32 MiB 与真正尾块窗口；18 文件检查点 `inventory-optimized-six-flow-checkpoint.tar.gz` SHA-256 `f7846c10d1af98dea809251ec9696f30715df3ce8ce2dc178c0188ed093629b8`，`inventory-optimized-six-flow-summary.json`。原控制器仍在构建精确优化 Node，持全局与优化目标锁；检查点不是整个控制器完成 |
| 同源码实际 CLI 查询 | 普通查询在真实设备 apply 根门前等待后完成，全部会话 ID 保持。后继只补跑真实非配对发布正控制：发布者仍持元数据检查点，查询 101 ms 成功，发布前文件、身份和信任锚保持；释放后查询 81 ms 成功，原会话 ID 全保留 | `/tmp/khor-inventory-query-qualified.ixiwO1Iw` 完成；`inventory-query-qualified-complete.tar.gz` 14 文件，SHA-256 `e10f15c2f68ac07017691db1ab8569093a864c5bd361b9f9a4d0bcd6f38af63e`，`inventory-query-qualified-summary.json`。原 green 控制器先把四个默认 ignored 当作零执行失败；后继误选旧源码的负向手工诊断，该诊断明确要求 publication-time Busy，而当前 CLI 成功，故原断言 exit 101。两份失败原记录均保留，没有改断言或算作通过；正控制为后继单独实际执行 |
| 当前 Linux 现场短测 | `171fdc9aa` 非优化 Node 已封存，SHA-256 `d90c83afddaec4181f739e74af10f44c32a1654a6b80b53351925bef99f92610`，CLI / 宿主仍为已注明来源的原传输夹具。准备 Turing `/tmp/khor-inventory-production-verify.msb25kJF`，按原封存 NFSv4、3 在线 + 5 离线、默认栈、65 s 冷等待及无 open_shell 的显式同步，随后 NFSv4/ext4 标题与写盘等待采样 | 低优先级私有隔离短测；优化 flow 仍在构建，因此本轮仅为诊断现场，未形成当前完整候选通过结论。`inventory-production-field.path` / `inventory-production-field-controller.json` 在启动完成后写入，`run-inventory-production-field.sh` 保留精确入口；原 49 冷同步、GDB 原路径、PID / 启动时钟和对端查询证据继续见下一节 |
| 官方 macOS 已结束运行 | [46309101879](https://github.com/colehank/khor-build/actions/runs/46309101879) 成功。按每个 Cargo target 最后一条父结果核对，桌面 places 14、connections 3、sync 5、丢回包 7、device IPC 3 / API 1、组件契约 2、桌面更新 15、byte/version 25 / 3 ignored、六组传输共 60、runtime 29 / 1 ignored、update 43 均通过。12 个真实 native-close 父用例全部正常回收，未强制清理且组与 owner 为空；完整签名 scratch SSH 父用例 535.84 s 通过，原测试信任根已恢复且未发布 | 产品来源 `9f051a4710453ee61e8a8d3219b04c7301d713c9`，快照 `0f0b32de39be6468594e53db74dc226cf6098cac`，重建提交 `2f979b5fb021fd38b6daea456e75cb6a32215391`；`native-timestamps-portable-final/` 81 文件、`native-timestamps-portable-final.log`、watch-result、`summarize-native-targets.py`。这是该冻结候选的原生控制，不是安装版 App、Windows、移动或当前 171 的验收。此前间歇 EPERM 失败记录未删，清理保护规则未修改 |
| 原生诊断与长稳原任务 | 实际 SSH 探针 60 项通过后，完整诊断 [46318476847](https://github.com/colehank/khor-build/actions/runs/46318476847) 也结束成功，84 文件已收取并逐文件封存摘要。ACP / 旧导入 5 / 8、列表 14、桌面 sync 5、丢回包 9、byte/version 25 / 3 ignored、六组传输 60、runtime 29 / 1 ignored 与 update 43 均通过；12 个真实关闭父用例全部正常回收，完整签名 scratch SSH 通过、原信任根恢复且未发布 | 来源 `bbe5cfd63bc63d031096761aac1c9f5dd9fcb747` = 49 + 仅日志，快照 `b7fd99aee9b3edd2b8e35320c476596064d48e02`，重建 `4bc5b5bb0f082b31480e0f7264d728fc8814b281`。`native-ssh-owner-trace-final/`、`native-ssh-owner-trace-verified-summary.json`、`native-ssh-owner-trace-verified-targets.log`。不含 171 / 96，不能作为当前候选的原生验收。此前 EPERM 仍为未复现的旧失败，保护规则未改。三组原长稳继续运行，最近完整 PID / birth 核对及 23:34:49 的 12.22 / 19.47 / 17.63 h 样本见 `soak-status-current.json`；后续只读 smaps 证据详见内存调查 |

本节证据相对路径均在 `full-plan-20261129/`。本机只做源码、封存与协调。Lecun 最近可用磁盘约 71 GiB、可用内存约 101 GiB，Turing 约 31 GiB；后者启动门仍为可用磁盘 20 GiB / 内存 12 GiB。继续跟踪原任务，原输出目录不能重启。

```sh
ssh lecun 'cat /tmp/khor-inventory-optimized-qualified.TvdWFW2C/state'
ssh turing 'cat /tmp/khor-inventory-production-verify.msb25kJF/explicit-sync/state'
gh run view 46318476847 --repo colehank/khor-build --json status,conclusion,jobs,url
# 原始前后对照命令：full-plan-20261129/run-inventory-reactor-{red,red-v2,green}.sh
# 默认构建补测与前驱对照：run-inventory-reactor-followup.sh、run-inventory-flow-baseline.sh
# 正控制与同源码节点：run-inventory-query-positive-and-server.sh
# 优化完整六项与节点：run-inventory-optimized-flows-and-server.sh "$d" 171fdc9aad1a7bbd50556887114cf52ad751d95c
# 优化复现先在 Lecun 新建空的私有 $d，复制该脚本为 run.sh、inventory-reactor-green-source.tar.gz 为 source.tar.gz，
# 并按 inventory-optimized-qualified-controller.json 的源码摘要写 archive.sha256；每轮结果使用新目录。
```

本轮 Turing 三项均已结束并按实际控制器 PID / startTicks 确认退出：`inventory-production-field-terminal.tar.gz` 85 文件，SHA-256 `53358b60ae11ab4a118dff33fe5b014feb01c8a83479937b6c8a7aedc7b81256`，摘要 `inventory-production-field-summary.json`。171 的显式同步默认栈、65 s 冷等待、无 open_shell，GDB 实际命中原 `line_to_inner` 冷路径，请求退出 0 / 122024.34 ms；节点 PID 150 / startTicks 348079190 与端点保持，三个在线对端随后 874.99 / 177.19 / 197.62 ms 可查询。仍有 devices / roster / receipts 待处理和五个离线超时，不是全收敛。最终 `explicit-sync.json` 与实际 GDB marker / 栈为准，初期 probe sidecar 的 false 不代表最终路径。NFSv4 / ext4 标题分别 99869.04 / 21054.60 ms；NFS 两次列表超时 5107.54 / 5057.09 ms，ext4 无该超时。采样仍见 NFS RPC 文件调用和 fsync 等待；与先前不同诊断源码 / 单次波动不能拼成单变量性能改善结论。

新增 [内存调查](runtime-memory-investigation.md) 封存八个原长稳节点的只读 smaps，并在新隔离实例复现真实 12 MiB 文本回复的 arena 保留。旧优化 2931 的默认 / 仅临时大块映射控制最终 PSS 355.83 / 60.03 MiB，但读取中位数 75.25 / 107.93 ms；未把此配置加入产品。两次真实空闲 trim 仅减少 1028 / 84 KiB，排除按成功返回定期 trim 的捷径。原始对照 54 文件 SHA `747308491506e65d09c2f31187d89ed1778f0887a0bfa086462cb98efff39395`；trim 35 文件 SHA `9ac25e02cacde8af665439e5387b065dc3b480ff58faeabe8cf1e3e2bb7eda45`；各自摘要和 C / Python / shell 复现输入均在证据目录。旧大文本复现只定位了一条滞留路径，现场 GiB 及最终内存预算尚未关闭。

原 171 优化六项已通过，继续观察同一控制器的精确 Node 构建；原生 46318476847 已结束成功并完成收集。原 171 优化只读观察器 PID 72452，结果写 `inventory-optimized-qualified-{current,collection}.json`，观察到期不是任务终止。新内存队列候选 96 的真实同夹具红 bd38 / 绿 96 控制器为 `/tmp/khor-memory-lane-controls.TQSJagJR`，持同一全局构建锁排队，单 Cargo job，原默认源码槽在完整验证后才变更。输入、原启动与 SHA 在 `memory-lane-controls-controller.json` / `run-memory-lane-controls.sh`；该门尚无通过结论，实际控制器 PID 172619 / startTicks 11841750872，另有只读观察器 PID 83993（六小时窗口）。现场结果有改善也须保留旧失败和实际预算，不可把离线对端的超时写成全部同步完成。随后继续上表完整阶段 0–4、第 6 节矩阵和客户端剩余入口。实际安装版文件打开 Busy 留在原阶段；合并与发布另行决定。

### 2026-11-30 06:50 已归档状态（导入验收、设备版本读取与原生诊断）

当前功能候选为 `49cac7a6541984f24dcd37c185915f4c04a33da3`，设备版本的严格快照复用已通过本轮 Linux 控制与独立冷同步，NFS 标题延迟、列表 Busy 和在线积压仍未关闭；旧导入列表 / 批量和 ACP 来源导入已完成本轮 Linux 控制。更早的现场与原生结果仍对应各自冻结构建。迁移的完整完成条件保持不变。

| 项目 | 实际状态 | 提交与原始证据 |
| --- | --- | --- |
| 设备版本读取候选 | `216b04674` 的真实旧断言复现只读查询新增 writer pen（1→2），其余两项正控制通过。`d92c47d96` / `49cac7a65` 复用既有严格设备 SnapshotReader，并携带同一已校验 epoch；缺失、不完整、变化中或旧代次沿用原恢复。修正版版本三项通过（0.37 s），完整 doc_transfer_state 28 通过 / 3 ignored（11.78 s），trust 20 通过（8.50 s），store 26 通过（45.40 s）；六组传输 12 / 4 / 9 / 8 / 22 / 5 全过，pending-cache 六项全过。版本三项包含于完整过滤组，不能相加 | 真实来源仍为红 `216b04674dedf9c21996e9cd1ba50de2b66e4e1e` / 绿 `49cac7a6541984f24dcd37c185915f4c04a33da3`。v2 `/tmp/khor-device-version-controls-v2.gosnCBSS` 在上述多数门完成后因把手工测量 catchup 的默认零执行当作失败而退出 1；源码明确 Not a gate / ignore=measurement，未伪记通过。后继 `/tmp/khor-device-version-followup.iCH46Lio` 逐项检查实际终态、原结果末行、原日志摘要和完整相同源码，再仅补跑未执行的 lookup 四项（0.29 s）及 pending-cache 六项（0.17 s）。组合摘要 `device-version-qualified-controls-summary.json`；原 v2 52 文件 `device-version-controls-v2-terminal.tar.gz` SHA-256 `e87456a6a9bcbbab7a2005bdacd129da2af1edf012b4a1224eab4be53b6383c8`，后继及两个未构建即退出 78 的依赖根共 23 文件 `device-version-followup-complete.tar.gz` SHA-256 `4261ef864f926c2af13868970289f53e1f325715e6ba44fa7745bcd2f94dcb22`。原 E0063 准备失败 28 文件归档继续保留；实际 NFS 现场和性能尚未验收 |
| Darwin 独立进程探针 | 官方 C 探针 `46313369925` 的 72 次，以及实际产品 Session / join_process 模块探针 `46314745407` 的 80 次均结束。后者每种 shell / ssh -V / 三类快速 ProxyCommand 各 16 次，无超时或 supervisor 错误；故意关闭的 ProxyCommand 返回正常 SSH 状态 255。所有观察到的 killpg EPERM 均仅枚举到原自有已退出 leader，符合既有保护，未复现完整 SSH 安装错误 | `darwin-owned-exit-probe-46313369925/`、`darwin-finite-owner-probe-46314745407/`、`darwin-finite-owner-probe-summary.json`、`darwin-owned-exit-findings.md`。前次 `46314556832` 仅 standalone Lock 未裁剪而准备失败，原记录保留；成功版验证其 46 个 registry 包全部属于原产品 Lock。生产清理规则未改；需要完整失败现场的分支与成员证据 |
| 旧导入列表与批量入口 | `2b0d178ca` 保留原候选行、顺序、只读观察和首拒停止；独立 `face_imports` 读取共用四席，批量一个实际工作席与八个等待位置，实际工作结束才释放。修正后相同夹具旧树 `804f64d4a` 为 3 通过 / 5 失败（9.55 s），候选 `7ced265f1` 八项全过（2.21 s）；九项真实连接丢回包通过（4.53 s），移动静态约定通过 | Lecun `/tmp/khor-legacy-import-controls-v2.73FHmGwH` 已结束。`legacy-import-controls-v2-complete.tar.gz` 31 文件，SHA-256 `a51c3bb43a0043640196eabdc5bf1cbb2518a0d554a52e7919b286eeb7fccae7`，`legacy-import-controls-v2-summary.json`、`run-legacy-import-controls-v2.sh`。初轮 `/tmp/khor-legacy-import-controls.ssWl7WXs` 因夹具对 Arc<Node> 调用消费 self 的 serve 而编译 E0507，未执行测试；归档 `legacy-import-preparation-failed.tar.gz` SHA-256 `a104c5f1e235588d265a2257a8959fb5a3a5103cf0c887913e49810ddbf4af73`。两版均使用正确的实际 owned Node 夹具，编译失败不计红灯。旧能力、无常驻、发送前过大批次及过大列表兼容边界，大帧 / 取消 / 实际 App 仍须最终验收 |
| ACP 导入归属 | `ce540a5be` 增加五项真实桌面 / 进程内归属夹具；`7325beb45` 复用原 `SessionImport`，在构造 Node 前检查规范来源 ID、16 KiB 元数据预算并转交。已发送错误不回退；已有 Arc<Node> 使用自己的端点并保留原 SLOW 预算。来源回复校验、原导入令牌 / 未知结果、只读不启动提供方规则保留；无常驻沿用异步打开节点的原路径 | Lecun `/tmp/khor-import-owner-controls-v2.IoQsvGGE` 已结束：相同正确夹具红 `ce540a5be` 1 通过 / 4 失败，绿 `7325beb45` 五项全部通过（0.82 s）；八项真实连接回包丢失全部通过（4.03 s），移动静态约定通过。完整 `import-owner-controls-complete.tar.gz`，46 文件，SHA-256 `7057575ad588765eda8e446e77e3798cb2a37c31be09f51e8fe61f054342856a`；逐组 `import-owner-controls-summary.json`。原 `/tmp/khor-import-owner-controls.KYF0v1sd` 漏复制 generic 身份文件，export 掩盖子命令失败，已核对 PID / 启动时钟 / cwd 后只停止其 cargo timeout 子进程，退出 143；`preparation-failure.json` 保留，不能计作红控制。v2 补齐身份文件、分开赋值与 export，修正冻结产物文件名；输入包沿用初轮的两个 planned lineage 字段，实际 v2 前驱与源码槽由原脚本核对，澄清记录 `import-owner-controls-lineage-correction.json` 与完整归档一起保存，原输入未改；`run-import-owner-controls-v2.sh` 与 `import-owner-*`。后继 `/tmp/khor-import-wire-controls.0SG9yhZY` 已结束，8 项既有导入单测通过（0.51 s）、一项真实 IPC / QUIC 来源提供方用例通过（2.14 s），只读不启动、目标来源及拒绝伪造导入意图的断言均保留。完整 `import-wire-controls-complete.tar.gz`，15 文件，SHA-256 `b731bae6f31a4339dde9d6c0d3f9d03a724d8634208567d05405bc3b13ad5e23`。旧两个入口的后续迁移见上一行，不能称整个导入与真实 App 验收已完成 |
| 工作区时间戳 | `15285ad34` 将 `workspaces::touched` 的既有 `TouchedOn` 转交移到 Node 构造之前；端点损坏、拒绝、超时及丢回包均不授权另开节点。进程内 API 复用已有 Arc<Node>；本机读取共用有限阻塞席位，实际读取结束才归还。原路径解析、远端设备拒绝、毫秒时间戳及空目录 0 保留 | `9f051a471` 修正两个外部调用点为既有公开 `khor_node::NodeClient` 导出；内部合法私有引用未改。当前正确旧树 `cdcf9c1f9` 为 `32f34eee6` 加同一夹具 |
| Linux 时间戳前后对照 | Lecun `/tmp/khor-touched-controls-v3.zCDRMGvC` 已完成。相同正确夹具旧树 11 通过 / 3 失败，候选 14 通过 / 0 失败（3.70 s）；七项真实连接回包丢失用例通过（3.53 s），移动源码约定检查通过。包括持初始化锁的常驻 / 进程内读取、坏端点无身份副作用、实际文件毫秒值及无常驻控制 | 初轮 `/tmp/khor-touched-controls.UFa3lqHp` 因共享 target 中过期的生成目录缺四个文案符号而编译失败；v2 校正自有源码时钟和完整归档后，旧树达到预期失败，候选因公开导出引用错误 E0603 失败。两份失败保留。v3 逐文件核对完整旧 / 新归档、重新生成并验证四个符号，才计入通过 |
| NFS 实际阻塞点 | 诊断 `82dc9b242` 的 NFSv4 / ext4 均已结束，标题分别 114251.65 / 7065.27 ms，四个节点持续可查。NFS 主节点 12 次 `open_initialize` 合计 22990 ms、单次最大 2493 ms；对端一 17 次合计 41751 ms、最大 5570 ms。实际 `renameat2(RENAME_NOREPLACE)` 在 NFS 返回 EINVAL，同一 OS 线程的初始化窗口分别有 10 / 17 次同时创建未使用的 `.initializing` 与实际 `.stages/<id>` 三个文件；ext4 未见该重复 | Turing `/tmp/khor-stage-storage-trace-verify.Bz1kyjFh/{nfs4,ext4}`。完整 `stage-storage-field-complete.tar.gz`，56 文件，SHA-256 `61c166851a97122a4c82cff776db188d6d3b32f951c774c69ec1bc3145ef175d`；`summarize-stage-storage.py` 与 `stage-storage-completed-summary.json` 按同 TID 和时间窗关联。阶段嵌套 / 线程重叠，不能相加为端到端耗时，原始 syscall 数也不等于全部带分段日志的调用数 |
| 最小发布修复 | `6fef8f531` 添加真实 portable 发布、删除空阶段命名空间、重开 store 后再次发布的故障回归。旧实现实际进入不再需要的 native 初始化并失败，已有尾部恢复正控制通过。`1c9e17990` 只在 portable 发布和旧 initializer 清理均成功后记住规范化根目录；之后直接走原 portable 发布。进程内提示最多 16 个路径，重开 store 或删除空 `.stages` 后仍可用 | 原 quota、gate、owner、manifest、checkpoint、校验、文件与 owner 记录的同步屏障、确认和持久性约定保持。无磁盘格式、超时预算或确认放宽。提示淘汰 / 锁中毒仅回到原有效路径；现场延迟改善仍待下列对照，不能提前宣布解决 |
| portable 控制结果 | `/tmp/khor-portable-reuse-controls.9x583600` 的旧树 `6fef8f531` 在目标断言失败，候选 `1c9e17990` 六组传输集成分别 12 / 4 / 9 / 8 / 22 / 5 项全过，共 60 项。原控制脚本误将字节单测与 integration transfer stdout 写入同名日志；覆盖发生后未把原单测 stdout 当证据。冻结的同一测试产物另在全新私有 HOME / runtime / 命名空间复核，25 项通过（2.85 s，3 个父用例会驱动的辅助 worker 默认 ignored） | 复核 `/tmp/khor-portable-unit-recheck.Q52Ln5G8`，产物 SHA-256 `507997e95e9d7e8b73550ca53f10cbc1f3ad48d24d5fb023b8c4071b3d8e96d2`。随后旧快照的节点构建因已知的外部导出引用错误被精准停止，退出 143，`node-build-superseded.json` 保存 PID / 启动时钟 / cwd 与原因，不能称该控制器整体成功或已封存节点。`9f051a471` 仅修两处 Sync 之外的消费者引用 |
| 当前完整控制归档 | 时间戳三轮、portable 红绿控制、单测复核、生成目录核对及构建停止原因一并收齐，共 109 文件 | `timestamp-and-portable-controls.tar.gz`，SHA-256 `ade08a2ab9ca2e286b6776343b722452a976de3f111a723d3daff7a7001a3472`；解包 `timestamp-and-portable-controls/`，逐组日志摘要 `timestamp-and-portable-controls-summary.json`。原执行命令为 `run-touched-controls-v3.sh` 与 `run-portable-reuse-controls.sh`；输入 `touched-v3-*` / `portable-reuse-*` 记录完整 source ID、归档与补丁。原槽不能原地重跑，复现应建新私有目录并取得相同全局锁 |
| 修复前后现场对照 | 诊断 `3df502f65e110b009bc7cf2c2058375bb375bcb6` 只在 `82dc9b242` 同一诊断源码上加入 33 行生产修复，已在 Lecun `/tmp/khor-portable-storage-trace.t2dNZLEh` 单 job 构建、封存，节点 SHA-256 `c512e8a15662e0b954a69950ebe8a067e77680586469d4e05a94bf89329f7aa8`。Turing `/tmp/khor-portable-storage-verify.hSqO2XaY/{nfs4,ext4}` 均已结束 | `portable-storage-trace-{source.json,source.tar.gz,archive.sha256,build.path}`、`transfer-portable-storage-field.sh`、`portable-storage-field*`。沿用原封存 NFS 数据、三活五离线、默认栈与相同低优先级采样。NFS 标题由 114251.65 变为 109117.75 ms，ext4 由 7065.27 变为 18594.36 ms；单轮波动不足以证明整体延迟改善。NFS 主节点初始化累计 22990 → 13727 ms，重复窗口 10 → 0；对端一 41751 → 23672 ms、17 → 1，保留首次 portable 探测。实际锁内工作和队列仍待继续定位，源码与下一步真实锁断言方案在 `nfs-next-critical-section.md`，该方案尚未实施。`portable-storage-field-complete.tar.gz` 56 文件，SHA-256 `d65aadfe1d518e37c6f5afff73b6bc2096c22368d933e8749c9042645ab946fb`；解析 `portable-storage-completed-summary.json`、`portable-storage-paired-comparison.json`，不把嵌套耗时相加 |
| 当前产品显式同步 | `9f051a471` 的 Lecun `/tmp/khor-portable-production.1FsoiDR3` 构建和封存完成，节点 SHA-256 `25d8ea74c4bc4c98fc3ee504791750d82f4c26226d74bebe68884a1c5b1b0209`。Turing `/tmp/khor-portable-product-verify.KHuxSwP7/explicit-sync` 已结束：默认栈、65 秒冷等待、GDB 实际命中原 `line_to_inner`，CLI 99076.84 ms 完成、退出 0；PID 150 / 启动时钟 347111661 保持，三台对端随后分别在 150.92 / 124.22 / 155.56 ms 可查询。仍有 devices / roster / receipts 积压和五条离线超时 | 完全独立于 `open_shell`。原始 `portable-product-field-complete.tar.gz`，36 文件，SHA-256 `a0571e5064f31b866f6b2bdb798279557d709cea34e7b8a13ee388d7a015ba6e`，`explicit-sync/result/{explicit-sync.json,explicit-route-gdb.log}`。最终结果根据实际 GDB 命中记为 `originalColdPathConfirmed=true`；早期 attach 侧车 JSON 仍保留初始 false，不能用它替代结束时的实际日志。两份构建控制 / 元数据 / 摘要 `portable-builds-complete.tar.gz`，24 文件，SHA-256 `022af6a1e3a8db6b91d31835eea73d5701e48a7cd521791471cac6b4168a1527`。`portable-production-*` 与原启动脚本可重建；不能把 CLI 完成当作积压清空或全计划完成 |
| 官方 macOS | `46304448284`（`38b3bb09b`）已结束失败；工作区 / 最近访问 10、连接 3、同步 5、六类回包丢失 6、设备 IPC 3 / API 1、字节 24、六组传输 60、运行时 29 / 安装 43 均通过，十二个真实 native close 父用例全部通过且私有 owner 已回收。随后真实签名 SSH 的第一次经 jump 安装显示已下载 / 启动，但本机 SSH 清理报 EPERM；后续 SSH 用例没有执行 | `native-place-writes-final/`、`.log`、watch receipt 已收齐。`summarize-native-targets.py` 按每个 Cargo target 的最后父结果整理 `test-summary.json`，避免以最后一个 doc-test 0 项或 integration target 4 项替代整组数量。`node-native-close/result.json` 的 12 个实际 exit=0、无强制清理、组消失与空 remaining owners 已核对。`9f051a471` 的 [46309101879](https://github.com/colehank/khor-build/actions/runs/46309101879) 已从 pending 进入官方 `macos-26` 执行，原请求 / source receipt 保留。待派发的本机 27770 控制器在确认尚未 dispatch 后单独停止，原因是新出现的 SSH EPERM 需定位，亦应纳入旧导入后继；`native-import-owner-deferred-superseded.json` 保存实际 PID / 命令和前态，冻结 `7325` worktree 保留。未取消正在运行的 GitHub 任务，禁止直接重启旧任务。独立官方 Darwin 小探针已准备，只观察自有已退出子进程的 waitid / killpg / group 枚举，先取得实际错误分支，未修改生产退出策略 |
| 文档读取细分诊断 | `18fa5d16089fc8eab50099f2df1885ca3d239666` 两组已结束：NFSv4 标题 95173.77 ms、ext4 44168.60 ms；NFS 两次主节点列表 Busy 为 5046.97 / 5123.43 ms，ext4 无列表 Busy。同 TID 的 Context::version 设备读取 3114 ms 中，2730 ms 等在 READING 门；另两次为 2501 / 1991、2284 / 2129 ms。67 次记录到的主节点可写版本读取合计 18369 ms，其中设备为 40 次 / 17073 ms（其余是 roster 与 titles）；旧叙述将总数当作设备数，按逐文档原始记录更正。不能把线程 / 嵌套时段相加为端到端耗时 | Lecun `/tmp/khor-store-read-trace.kE7PdvaG` 已封存节点 SHA-256 `dce93067e120d4fe01c26017a9c8e28da84ec79aad507d438e8da417f22f7cd6`，Turing `/tmp/khor-store-read-trace-verify.WrFyN9ml/{nfs4,ext4}`。完整 `store-read-trace-field-complete.tar.gz` 56 文件，SHA-256 `b3fdddc04667a74a578405afa8ee37df6217d5cb4c8f42ca1f77d3916e25d20d`；`summarize-store-read-trace.py`、`store-read-trace-completed-summary.json`、`nfs-next-critical-section.md`。Loaded 实际持共享 pile 锁，不能按错误的“stage 独占 pile”假设拆临界区。单轮差异与诊断开销不能计作性能修复 |
| Turing 余量与长稳 | 追加已结束 portable 镜像的安全硬链接去重处理 29 路径，释放 11.6577 GiB；18fa 两组结束后余量约 27 GiB；再对这些已结束镜像处理 17 路径，释放 6.7417 GiB，实际余量回到 33.0737 GiB。最新三个现场用例全部结束后又合并 24 个已结束镜像路径，释放 9.8285 GiB，余量为 31.2355 GiB；`device-version-runtime-images-dedup-result.json` 逐路径留账。仅处理所有链接均属终止夹具、无活跃执行、字节 / 权限 / 属主 / xattr 一致的 ELF，inode / mtime 留账；数据与日志未改。Lecun UTC 22:36:11 的原三组分别 11.25 h / 69.50 MiB、18.50 h / 1269.08 MiB、16.65 h / 1286.08 MiB，样本年龄 1–8 秒；三个实际控制 PID / 启动时钟再次核对仍活跃 | `portable-runtime-images-dedup-result.json` / `portable-runtime-images-dedup-summary.json` 与 `store-read-runtime-images-dedup-result.json` / `store-read-runtime-images-dedup-summary.json` 与 `soak-status-current.json`。原控制器继续运行，旧构建不替代最终候选长稳；Lecun 设备版本控制启动前约 77 GiB / 101 GiB 可用内存，继续单 Cargo job 和全局串行锁 |

设备版本现场链已经结束。匹配诊断 `35152b2bfc2b852c672ac949a3f6ec3d80b7efe6`（`18fa5d160` 加两个生产提交）在 Lecun `/tmp/khor-device-version-qualified-trace.YaC8q8Uz` 构建 5m51s，节点 SHA-256 `1ad09b6094eadaf4d418564112cbdf9ce86d0c8043c180d573905d9841c0cc95`；Turing `/tmp/khor-device-version-qualified-trace-verify.715RrmIT/{nfs4,ext4}` 标题为 115409.91 / 12501.49 ms，NFS 仍两次列表超时 5127.99 / 5027.66 ms，ext4 无。原 18fa 两组为 95173.77 / 44168.60 ms，单轮变化不证明端到端因果改善；标题延迟与 Busy 未关闭。新两组没有设备 Context::version 可写加载记录，严格快照命中发生在这些日志之前，不能说读取成本为零。逐文档复核将原总计 67 次 / 18369 ms 明确拆为设备 40 / 17073、roster 21 / 694、titles 6 / 602。`summarize-device-version-paired-field.py` 从各实际提交推导调用点 181 / 196，按同一函数名映射比较，输出 `device-version-paired-field-summary.json`。完整新诊断 58 文件 `device-version-qualified-trace-field-complete.tar.gz` SHA-256 `9bb88fb9c1522494c168179733893d0dba2efa8ca8e2de8ccbc972a229281fc5`。

实际产品 `49cac7a6541984f24dcd37c185915f4c04a33da3` 在 Lecun `/tmp/khor-device-version-qualified-production.Go7PvY4b` 构建 5m59s，节点 SHA-256 `9083769a5e006dc204e1c5608c829c359eb35ea262cb0638789c5b4f10aff711`。Turing `/tmp/khor-device-version-qualified-production-verify.T6F5n91p/explicit-sync` 默认栈 / 65 秒冷等待，GDB 确认独立 handoff 后进入原 line_to_inner；CLI 退出 0、90352.97 ms。PID 150 / 启动时钟 347659129 保持，端点 PID 仍为 150，三台对端后查 98.20 / 110.24 / 96.03 ms。在线仍有 devices / roster / receipts 积压，五个离线条目超时，不能称已收敛。完整 37 文件 `device-version-qualified-production-field-complete.tar.gz` SHA-256 `4e151112b3567ba09b24536bccdfe68d4ea7987b71ca54ef58be54adaf280cb4`，摘要 `device-version-qualified-production-sync-summary.json`；两份精确构建及封存元数据共 24 文件 `device-version-qualified-builds-complete.tar.gz` SHA-256 `d221fe04320bdb3f22d86af37d5b61a3970a2cc0770fa83f3c9d81fe10347102`。旧 v2 依赖构建按门禁退出 78，传输退出 70，未运行现场用例，所有原根与准备失败收据均保留。

复现使用新 Lecun 私有目录，复制 `device-version-v2-{red,green}-source.tar.gz`、`device-version-v2-green.patch` 与 `replay-device-version-qualified-controls.sh`；将 `device-version-qualified-source-identities.json` 复制为 `source-identities.json`，`device-version-qualified-inputs.sha256` 复制为 `inputs.sha256`。这个 fresh-source 入口保留同一实际测试与断言，明确排除源码标记为非门禁的 catchup 手工测量；已做 bash 语法检查，本轮未为它重复运行整套。原 v2 控制与 replay 脚本都保持原样，仅用于查阅实际历史，不用旧 replay 重新执行错误的测量门。不要覆盖旧结果根。

```sh
# Lecun：复制上述冻结 payload 到新建的 $d 后执行。
nice -n 10 ionice -c3 bash "$d/replay-device-version-qualified-controls.sh" "$d"
# 当前原运行只读观察：
ssh lecun 'cat /tmp/khor-device-version-followup.iCH46Lio/state'
ssh lecun 'cat /tmp/khor-device-version-qualified-trace.YaC8q8Uz/state'
```

独立同步复现入口为 `full-plan-20261129/replay-device-version-qualified-production-sync.sh`，在 Turing 用新建、空的 `/tmp` 目录作为唯一参数：`nice -n 12 ionice -c3 bash replay-device-version-qualified-production-sync.sh "$d"`。脚本先检查原四个 helper 与三件产物摘要，再复用封存种子、默认栈、65 秒冷等待与无 open_shell 的模式；已做 bash 语法检查，本轮未重复执行同一场景。原运行按各自结果文件和实际 GDB 栈验收，不能用早期探针 sidecar 代替最终路径确认。

下一步验证同步库存读取对运行时的影响：实际源码 `link.rs::opening` 在 ask_early 之前同步遍历文档，`answer_versions` 在异步方法内直接调用 with_doc / load_pile。新 NFS 主节点对应设备加载分别 40 次 / 2731 ms、9 次 / 1620 ms；传输 offer 的设备 / roster 正文合计分别 20459 / 18723 ms，设备 apply 正文 18038 ms。它们是嵌套 / 并发计时，不能相加为标题端到端耗时。先补实际阻塞 I/O 下的计时器 / 查询响应测试，再决定有限读工作席的最小迁移；保留 0-RTT 开场顺序、原 wire 预算与失败语义，取消后许可随实际工作持有。现有 transfer on_worker 只有一个重席，会打开可变 State，不能把纯库存读取直接塞进 doc_step 并添加不必要的持久事务。State 发布、ACK、fsync 与持久性约定继续保留，当前没有该后继实现或通过结论。更细记录在 `nfs-next-critical-section.md`。

官方原生 `46309101879`（产品 `9f051a471`）仍在执行，继续观察同一运行。仅等待、尚未推快照 / 派发的 ACP 提交控制器已按 PID 与命令核对后停止；`native-import-owner-deferred-superseded.json` 记录它被更完整候选和 SSH 诊断取代，旧 waiting JSON 为过期观察，不表示仍有待派发任务。官方控制分支 `9337c46397b716f29d8f7a65e718486f90e5078f` 已推送，新增旧导入八项门禁；没有因此重启当前原生运行。下一份快照先核对唯一 pending 槽与实际来源，避免覆盖既有待执行运行。 官方控制 `133edea77798460a03701c9aa59abaabd435b0be` 的独立 [46317771122](https://github.com/colehank/khor-build/actions/runs/46317771122) 已成功：真实私有 direct / jump / 1 MiB stdin / 输出尾部 / 短后台各 12 次，共 60 次，输出与状态正确，无超时或 owner 错误；两台自有 sshd 已回收，60 次完整成员枚举仍仅原 leader。原 native 的四个监督源码摘要与本次产品一致，未复现完整签名安装失败，生产策略未改。完整证据 `darwin-scratch-ssh-owner-probe-46317771122/`、摘要 `darwin-scratch-ssh-owner-probe-summary.json`、源码比对 `darwin-owner-native-source-comparison.json`。 完整诊断分支 `verify/runtime-ssh-owner-trace-20261130@bbe5cfd63bc63d031096761aac1c9f5dd9fcb747` 基于已过 Linux 控制的 49cac7a65，仅新增 Darwin terminate errno、退出查询 / 期限和原双槽 / 额外 128 槽成员记录，不改原判断与 100 ms 期限。其全量官方 native [46318476847](https://github.com/colehank/khor-build/actions/runs/46318476847) 已提交，排在原 46309101879 后，不重启旧运行。源码树 `e7b7f7fe7b6bf27fcb2f9c406378024705ca7f61`、快照 `b7fd99aee9b3edd2b8e35320c476596064d48e02`、请求 `fef0264f5350436b8d308e6263fc72f4`、控制 133edea；`native-ssh-owner-trace-submit.log` / `watch-ssh-owner-trace-native.py`。只读观察器窗口延长到 9 小时以覆盖排队与实际运行，仅替换观察进程，未重派任务，旧观察收据保留。

本节证据相对路径均位于 `full-plan-20261129/`。只读跟踪与复现入口：

```sh
ssh lecun 'cat /tmp/khor-touched-controls-v3.zCDRMGvC/state'
ssh lecun 'cat /tmp/khor-portable-production.1FsoiDR3/state'
ssh turing 'cat /tmp/khor-portable-storage-verify.hSqO2XaY/nfs4/state'
ssh turing 'cat /tmp/khor-portable-product-verify.KHuxSwP7/explicit-sync/state'
gh run view 46309101879 --repo colehank/khor-build --json status,conclusion,jobs,url
# 完整原始启动命令和参数：证据目录 full-plan-20261129/
# run-touched-controls-v3.sh、run-portable-reuse-controls.sh、
# lecun-stage-storage-trace-build.sh、transfer-portable-{storage,product}-field.sh
```

后续继续收口导入、凭据 / 账户 / 信任 / 设置 / 任务 / 历史 / 文件 / 事件入口，验证 NFS 修复后的标题与积压，并执行上表完整阶段 0–4 和第 6 节矩阵。实际安装版文件打开 Busy 保留在原计划阶段。macOS / Windows 安装包、真实 App 与服务并发、移动包及真机锁屏切网、最终候选长稳和真实整机重启仍未完成。合并与发布仍另行决定。

### 2026-11-30 04:08 已归档状态（列表写入与存储分段）

当前功能候选为 `38b3bb09b0be2d7c053aaa73a395c7356778c096`。本轮继续阶段 3 的写入归属，并为 NFS 的实际慢路径增加独立诊断，没有将诊断合入产品。

| 项目 | 实际状态 | 提交与原始证据 |
| --- | --- | --- |
| 工作区与最近访问修改 | `38b3bb09b` 增加独立 `face_place_edits` 能力与尾部追加的 `FacePlaceEdit` / `FacePlaceEdited`，涵盖工作区增加、移除、置顶，以及访问、按机器或设备身份遗忘。普通桌面入口异步转交，本进程 API 使用已有 Arc<Node>。写入使用一个工作席位和八个等待位置，工作开始后由实际阻塞调用持有席位；添加目录仍做原有目标目录校验，副作用确认及两类超时预算保留 | 已声明该能力的常驻发出后失败不另开节点重放；旧能力、无常驻和发送前的超大请求保留既有兼容路径。大帧兼容路径与最终桌面归属仍须核对，不能把这一批当作所有桌面入口已收口。英语 / 中文确认未定与忙碌文案、Tauri 异步声明和移动源码清单一并更新 |
| Linux 真实前后对照 | 旧树 `b363d558de73bdcf2dcdcc250c4a1710aa3ee434` 使用相同正确夹具，7 通过 / 3 失败：两种持初始化锁的写入提前 Busy，声明写入能力却无应答的路径错误地落到本地写入。候选十项全部通过，3.36 s；新旧能力、目录保留、重复添加保持置顶、访问来源、读者唤醒与无常驻控制均覆盖 | Lecun `/tmp/khor-place-writes-controls.JWQDj3DY` 已结束。旧树为 `3822d313d` 加同一夹具；候选测试产物 SHA-256 `7ab289f970cfe730c38aeb4c6f6a0f50c067a01483dafaffb9a1e4039f3fad94`。单 job 构建旧 / 新分别 48.42 s / 3m04s；复用已结束的列表控制私有源码槽，变更前核对两个前驱控制器实际退出，并逐文件核对完整归档 |
| 丢失回包与静态约定 | 六项真实本机连接的回包丢失用例全部通过，3.03 s，包含新增访问写入、原会话 / 设备 / 关闭 / 草稿 / 上下文入口；服务端收下后丢弃回应，客户端不再请求、不创建身份。移动端源码约定检查通过 | IPC 产物 SHA-256 `008d5ae3aaaae41fac8732614a181dca12960608eeeffaf105e9efeedf4fd409`。`place-writes-controls-complete.tar.gz` 共 26 文件、SHA-256 `3b50677ead581c1cd159f2210d34ba660380b0a1a9a89a0117c5d024e80d471a`，本机解包 `place-writes-controls-results/`。这些用例不代替真实 App、远端目录、取消 / 大帧边界、安装包和真机验收 |
| 官方 macOS 别名修正 | `46302271363` 已结束失败，但 `57534cc5a` 的传输恢复 24 项与六组 60 项集成全部通过，原先五项故障注入失败已排除。该快照在工作区读测试出现 `/var` 与 `/private/var` 预期路径差异，三项失败、两项通过；尚未执行到原生关闭及 SSH | 完整 `native-transfer-alias-final/`、`native-transfer-alias-final.log` 和 `native-transfer-alias-watch-result.json` 已收到。实际工作区行为一直返回物理路径；当前 `38b3bb09b` 的夹具在 seed 时取物理路径，产品行为未因此改变 |
| 官方 macOS 当前任务 | 含写入迁移及路径夹具修正的 [46304448284](https://github.com/colehank/khor-build/actions/runs/46304448284) 正在官方 `macos-26` 执行。控制分支 `e32c3bf` 加入六类回包丢失门；列表门将执行当前十项用例 | 基线 `38b3bb09b`、快照 `066dea9b1d2985af616f243773b841a602f93308`、树 `e7e8087d9f99761a3b45fb942155f1fe1e08b77a`、请求 `dc2a88be8eef4f069ea091d04e46b9db`。`native-place-writes-submit.log`、`watch-place-writes-native.py` 及 `native-place-writes-*`；不重启旧任务，不把上一份快照的通过项当作新快照结果 |
| NFS 下一层诊断 | 独立分支 `verify/runtime-stage-storage-trace-20261130` 的 `82dc9b242ae84e1cc302feec56ab3fff9f6a69e5` 基于 `ccb5c5928` 并带入 `69933564e` 的条件截断修复，分别记录实际 OS 线程上的进程内门锁、门文件、系统锁、初始化与 portable 核对、保留量扫描、owner、创建、清单、文件打开、恢复和 owner 记录耗时。原锁、校验、写入确认和同步顺序均保留 | Lecun `/tmp/khor-stage-storage-trace.0TGmYn3k`，PID 4038793 / 启动时钟 11840165035，在前一批完成后取得同一全局锁，单 job 编译中。`stage-storage-trace-source.json`、源码归档 / 摘要、`lecun-stage-storage-trace-build.sh`。Turing `/tmp/khor-stage-storage-trace-verify.Bz1kyjFh` 已准备原封存夹具，等待精确封存产物后依次运行 NFSv4 / ext4；本机传递控制器 PID 27771，启动时间 04:02:12 SGT，实际命令行已核对 |
| Turing 余量 | 仅在相关夹具均结束且无进程执行其镜像后，对 28 个归属完整、字节 / 模式 / owner / xattr 一致的只读 ELF 路径去重，释放 11.22 GiB，余量约 34.21 GiB。未改种子、状态、清单、租约或日志 | `/tmp/khor-runtime-executable-dedup.SzMVJIKp`；`deduplicate-completed-recovery-runtime-images.py`、`recovery-runtime-images-dedup-result.json` 保留旧 / 新 inode 和 mtime。Turing 后续短测继续 nice 12 / ionice 3，并保留 20 GiB 启动门 |
| 原三组长稳 | 最近样本（Lecun UTC 19:54:51，机器时钟有偏差）：100 小时空库 8.55 h / 69.38 MiB，两组 72 小时负载 15.81 h / 1228.55 MiB、13.95 h / 1255.91 MiB；样本年龄 3–48 秒。三组原控制器的 PID、启动时钟及私有目录对应命令行均再次核对仍存活 | `soak-status-current.json`。继续原窗口；旧构建仍不能代替最终候选的长稳，现场 GiB 级匿名页增长的根因仍未关闭 |

本节相对路径均位于证据目录 `full-plan-20261129/`。本机继续只做源码、归档与远端协调；发布、合并和生产变更未授权。

```sh
# 冻结前后树、完整构建 / 命名空间 / 私有 HOME 命令与原始退出码检查：
# full-plan-20261129/run-place-writes-controls.sh
# 输入：place-writes-{red,green}-source.tar.gz、place-writes-{slot,green}.patch、
#       place-writes-source-identities.json、place-writes-inputs.sha256
# 原执行复用了已结束的源码槽，不能原地重启；仅观察：
ssh lecun 'cat /tmp/khor-place-writes-controls.JWQDj3DY/state'
ssh lecun 'cat /tmp/khor-stage-storage-trace.0TGmYn3k/state'
gh run view 46304448284 --repo colehank/khor-build --json status,conclusion,jobs,url
```

本批当时仍需处理 `workspaces::touched`（已在上节完成 Linux 控制）、导入与其他桌面读写 / 事件 / 凭据入口，继续 NFS 标题延迟和在线积压定位，并完成完整计划中的最终性能、真实 App 生命周期、跨平台安装 / 回退和移动真机验收。实际安装版文件打开 Busy 保留在原计划阶段。

### 2026-11-30 03:44 已归档状态（传输恢复与列表客户端）

本轮完成一项保留持久性约定的传输恢复修复，并继续核对原生验收和桌面剩余入口。下面区分已执行证据与仍在排队的验证。

| 项目 | 实际状态 | 提交、原始证据与下一步 |
| --- | --- | --- |
| 传输文件恢复 | `69933564e` 仅在实际存在多余尾部时截断 body / offsets；校验与两次 `sync_all` 均保留。`460a3b231` 的真实文件对照复现原实现重开时改写已校验文件 mtime；异常 body 与半截 checkpoint 的恢复控制通过。候选 24 项字节 / 文档协议单测及六组 60 项传输集成测试全部通过 | Lecun `/tmp/khor-recovery-truncate-controls.OupWvK2H`、`/tmp/khor-recovery-document-controls.XeXegayD` 均结束。单测两项及集成两项 ignored 均是由父测试实际启动的辅助 worker。原始 `recover-controls-complete.tar.gz`，SHA-256 `cb4dd62030bf7909c7e605d7f4c66c5647eaaf3135d1d6f3d134e72529426a08`；源码、输入摘要和脚本 `recover-*` / `run-recovery-{controls,document-controls}.sh` |
| 同一候选 NFS / ext4 | 节点 SHA-256 `5000c809bb70fb9b27ba89f3a659c63770eac60f7dcac3cb448f0a3c3ab63499`。NFSv4 标题 111438.39 ms、ext4 20017.81 ms。现有单轮结果仍有明显波动，不能认为标题延迟已解决 | Turing `/tmp/khor-recovery-truncate-verify.RKFpuxAM/{nfs4,ext4}`。原始 `recover-field-complete.tar.gz`（82 文件），SHA-256 `b4e6d11e19ee71a039e63b395bec8257fd30062654410d10bb22923d516c7439`；本机解包 `recover-field-results/` |
| 同一候选独立显式同步 | 默认线程栈、65 秒冷等待，实际命中原 `line_to_inner` 冷路径。CLI 130804.99 ms 完成、退出码 0；PID 150 / 启动时钟 346303506 保持，三台对端随后分别在 174.76 / 194.60 / 128.52 ms 内可查。在线报告仍有 devices / receipts 积压，五条离线记录超时 | 同根 `explicit-sync/result/{explicit-sync.json,explicit-route-gdb.log}`；`routeProbe.available=true`、`originalColdPathConfirmed=true`。仍与 `288ea5f9d` 的严格冷路径崩溃基线对照，不能把 CLI 完成当作积压清空。`transfer-recovery-field.sh` 使用独立 helper，未先调用 `open_shell` |
| 出站分段定位 | `ccb5c5928` 两组已结束：NFSv4 标题 97199.88 ms、ext4 35601.89 ms。NFS 主节点 devices 的三次 stage 合计 13851 ms，其中 receive 7115 ms、42 次 append 合计 6644 ms；同组普通版本读取亦有明显耗时。分段记录不支持把全部问题归因于一次文档重载 | `outbound-phase-trace-field-results.tar.gz`（54 文件），SHA-256 `e777820ff2fa11e3892f74a564a044afa7432f03cbefc61d4081e6f382018142`；解析 `outbound-phase-trace-completed-summary.json`。阶段会嵌套、线程会重叠，不能相加为端到端耗时。继续沿 stage 创建 / 重开与共享工作席位等待定位，不先放宽 30 秒 / 32 MiB 预算 |
| 官方 macOS `46292721297` | 已结束失败；连接 3、同步 5、设备 IPC 3、进程内设备 API 1 项通过。原生生命周期前 5 项通过，第 6 项夹具在将 endpoint.json 设为目录后构造节点，因严格发现错误提前结束。未执行到 SSH 验收 | 全部 `native-client-ssh-final/`、`native-client-ssh-final.log`、`test-summary.json`、`node-native-close/result.json` 与 `case-06.log`。不能沿用更早 32ff 快照的 12 项全过结论 |
| 生命周期夹具修正 | `1f312d98e` 将故障注入移到节点构造后。Lecun 首轮随后在故障尚未移除时的旧 API 查询处遇到相同发现错误，前五个父用例仍通过。`ab8622108` 将故障清除移到恢复查询之前；原有旧所有者、可重新启动及停服后的拒绝旧节点断言均保留。修正后的 12 个真实父用例已全部通过 | `/tmp/khor-place-native-bindings.lheVMdEO`，源码 `31970b15e`，复用经哈希核对的 Node 测试产物 `50ccb50576bedba4804b910d7a75ec8c4a9ad1cd67e565b04dc37bb29933dae5`，实际 CLI worker 身份另存 `worker-identity.json`。首轮 `/tmp/khor-startup-close-controls.5sIk8Mk7` 的失败仍保留，不改写旧结论 |
| 新列表客户端 | `fb28a75bc` 将工作区 / 最近访问读模型移到节点，追加本机查询能力版本 6 和有界回应；桌面异步查询、本进程 API 直接复用 Arc<Node>。版本 1–5 查询协商不变，无常驻、旧能力及超大列表保留计划已有兼容路径，发出后的错误不另开节点。Linux 五项功能及七项 IPC 回归全部通过 | 源码 `31970b15e`，Lecun `/tmp/khor-place-query-controls-v2.0gsAuWtD`：正确旧树 `589886d3e` 为 4 失败 / 1 兼容控制通过；候选五项 1.00 s，IPC 七项 0.47 s（含两项新列表帧控制）。完整 `places-controls-complete.tar.gz` 共 56 文件，SHA-256 `e52245e07f36d47d9ba5a0c8b156f96e9dbf1b344b59738323c9b35c17def2ea`；`places-v2-*`、`run-place-query-controls-v2.sh`。实际 App、修改入口和事件收口继续执行 |
| 实际类型生成 | Lecun 单 job 执行 `cargo run --offline --locked -j 1 -p khor-gui-core --bin gen_bindings` 成功，实际生成 225 份类型，列表行字段和相对类型依赖完整；移动源码约定检查通过 | 同一 `places-controls-complete.tar.gz`。早期采集错用了非递归 glob，得到两个空对象，不能据此声称生成前后无差异；生成文件受 git 忽略，也不在源码归档内。`validate-generated-place-bindings.py`、`bindings-actual-result.json` 和 225 文件哈希替代该结论。这不是前端编译、原生包或真机验收 |
| 列表夹具准备失败 | 首轮传入空机器名，四项停在 seed 阶段；另一项实际暴露旧路径在无应答时初始化节点。该轮整体不是有效红灯对照 | `/tmp/khor-place-query-controls.Gg6u6Yrl` 已终止，保留归档、日志与源码槽。`31970b15e` 使用节点自己的名称；独立红树与候选使用同一正确夹具。v2 在核对终止状态后复用私有 source 槽，并逐文件核对完整归档 |
| 原长稳 | 最近采样（Lecun UTC 19:26:58，机器时钟有偏差）：100 小时空库约 8.09 h / 69.36 MiB，两组 72 小时负载约 15.34 h / 1220.72 MiB、13.50 h / 1249.60 MiB，样本年龄 9–55 秒。三组控制器 PID / 启动时钟及私有目录对应的实际命令行均核对仍在运行 | `soak-status-current.json`；继续原任务，旧构建长测仍不能替代最终候选窗口 |
| 官方 macOS 第二个旧快照 | 修正 SSH 组件报告契约的 `46294791244` 已结束失败；基线 `38022ad31` 不含后来的生命周期夹具修正，仍为原生关闭前五项通过、第六项 EISDIR 提前失败，未执行到 SSH | `native-ssh-contracts-final/`、`native-ssh-contracts-final.log`、`native-ssh-contracts-watch-result.json`；保留该快照自己的结论 |
| 官方 macOS 完整新快照 | `46301366289` 已结束失败。基线 `0a98e734d` / 功能源码 `31970b15e` 包含两处关闭夹具修正、列表迁移及恢复修复；49 项溯源控制通过，字节传输单测 19 通过 / 5 失败 / 2 辅助 worker。新增两项真实文件恢复用例通过，五项失败均在故障注入实际暂停前退出；尚未执行后续生命周期与 SSH | 快照 `2608ae058aa410acbfbdae1a4bf1257266475439`、树 `2f443f909fa62b6464df2146fdb97553e409627a`、请求 `c7f3c49b8d2341619f9853ebb7c1bb33`、控制分支 `855a4de`。`native-places-recovery-final/`、`native-places-recovery-final.log`、`native-places-recovery-development-failed.log` 与观察器结果均已收齐 |
| 测试根目录别名 | Lecun 用封存的 `69933564e` 测试产物，将私有临时父目录经 symlink 传入，复现完全相同的五项失败（19 通过 / 5 失败）。`TransferStore::open` 会规范化路径，测试钩子原先按原始拼写比较，故 macOS `/var` 与 `/private/var` 等别名错过故障阶段。`57534cc5a` 仅修正测试钩子匹配，并让真实初始化 / portable 取消用例覆盖别名父目录，未改产品逻辑。修正后普通与别名父目录两组均 24 通过 / 0 失败，各约 2.4 s | Lecun `/tmp/khor-transfer-alias-controls.Dra5zncW` 已结束，单 job 编译 47.47 s；测试产物 SHA-256 `7427ee1f576778d99d6995f2753c00e6249f30f8e262632eadbb79011059f362`。两组的两项 ignored 均是父测试实际启动、杀死并回收的 worker。`alias-controls-complete.tar.gz` 共 19 文件、SHA-256 `4892820dd3fc09c9d7112614754c834ca9eac6456d7c0fde4b450d2039a41cf5`；`run-transfer-alias-controls.sh`、`alias-green-source.tar.gz`、`alias-source-identities.json`、`alias-inputs.sha256` 保存复跑命令与完整输入 |
| 官方 macOS 当前任务 | 已向官方 `macos-26` 提交包含别名修正的 `57534cc5a`，任务 [46302271363](https://github.com/colehank/khor-build/actions/runs/46302271363)；继续全套恢复、列表、IPC、生命周期及 SSH 门 | 快照 `cc063a69e865efbd7d8c2dcfb8abb522930d7337`、树 `424accae8ca49eb2437f21b9e5eea36f5626a928`、请求 `2ed59360c40147438fc389a86ccdb5c6`、控制分支 `855a4de`。`native-transfer-alias-submit.log`、`watch-transfer-alias-native.py` 与 `native-transfer-alias-*`。发布、合并与生产变更仍未授权 |

本节相对证据路径均位于证据目录的 `full-plan-20261129/`。Mac 本机只做源码操作；Lecun 全部构建使用同一串行锁和单个 Cargo job。Turing 两组分段诊断结束后才去重其归属完整、无活跃所有者的 ELF 运行镜像：`/tmp/khor-runtime-executable-dedup.Ln1bgcMC` 处理 19 个路径，释放 7.62 GiB、余量约 34.26 GiB，详细 inode / mtime / 哈希在 `outbound-runtime-images-dedup-result.json`，未动种子、清单、租约、日志或真实 Khor 状态。

最新磁盘检查：本机外盘约 91 GiB、Lecun `/tmp` 约 93 GiB、Turing `/tmp` 约 24 GiB 可用。Turing 未启动新夹具。`recover-ftruncate-comparison.json` 对封存的旧诊断与 `69933564e` 系统调用记录按调用起点计数：NFS 主节点 / 对端的 body、offsets 各为 18 / 20 次，候选各为零；ext4 原为 21 / 36 次，候选各为零，owner 控制文件的操作仍存在。该结果确认移除了已完整内容的重复截断，不证明端到端延迟改善；原有两次同步屏障继续保留。

```sh
# 只观察原任务；不要在原输出目录重启。
ssh lecun 'cat /tmp/khor-place-query-controls-v2.0gsAuWtD/state'
ssh lecun 'cat /tmp/khor-place-native-bindings.lheVMdEO/state'
ssh lecun 'cat /tmp/khor-transfer-alias-controls.Dra5zncW/state'
ssh turing 'cat /tmp/khor-recovery-truncate-verify.RKFpuxAM/explicit-sync/state'
gh run view 46302271363 --repo colehank/khor-build --json status,conclusion,jobs,url
```

目录别名复现使用 `KHOR_TRANSFER_SCRATCH=<私有目录的别名>`，在私有 HOME、运行目录、用户 / PID / 网络命名空间内执行对应冻结测试产物的 `'transfer::' --nocapture --test-threads=1`。完整命令、退出码检查、二进制身份及两组候选命令都在 `run-transfer-alias-controls.sh`；另建输出目录复跑，不能在已归档目录重新启动控制器。

剩余重点：NFS 端到端标题延迟与在线积压、现场 GiB 增长根因、其余桌面读写 / 事件与凭据边界、最终构建的完整长稳、真实 App 生命周期、三平台安装与回退，以及移动端包与真机接续。实际安装版文件打开 Busy 仍留在原计划阶段。

### 2026-11-30 02:29 已归档状态

本轮完成了连接诊断、桌面显式同步的客户端入口，以及端点读取失败时的拒绝回退；真实 Linux 合并对照通过。全计划继续执行，下面按构建身份记录结果。

| 项目 | 实际结果 | 证据与下一步 |
| --- | --- | --- |
| Linux 优化 flow / 节点封存 | `b532f043b` 的六项 flow 全部通过，节点已封存；release 构建 41m49s。节点 SHA-256 为 `6374e4b5d375c05fb11f97c3de1d0ea6a98a3eac6ca44136ec3d1733e87a9453` | Lecun `/tmp/khor-fair-visit-optimized.GOzaYAhd/artifacts`；本机 `fair-visit-optimized-results/sealed-results.tar.gz`。未改变原有 30 秒 / 32 MiB 预算 |
| NFS 分段诊断对照 | `879aca6ee`（基于 b532，仅诊断）的 NFSv4 标题为 118741.90 ms，ext4 为 25422.29 ms。日志记录上轮 devices 后从 roster 开始，以及上轮 roster 后从 titles 开始 | Turing `/tmp/khor-fairness-trace-verify.ARS9Gydy`；本机 `fairness-trace-field-results/completed-core-results.tar.gz` 已收核心日志，完整 strace 仍保留在远端。此前同源非诊断 NFS 超过 180 秒的结果仍保留，尚不能认为延迟稳定或积压已清空 |
| 文档重载细分诊断 | `636f02af3` 两组已结束：NFSv4 标题 121263.41 ms，ext4 4149.38 ms。NFS 主节点设备出站准备三次：load 合计 128 ms、正文 / 析构合计 20589 ms；设备 apply 四次正文合计 18658 ms。51 次设备版本读取 load 合计 14176 ms，不能据此把全部延迟归于版本查询 | Lecun `/tmp/khor-document-load-trace.lH1bPQnD`，单 job 5m53s；节点 SHA-256 `54698c3ffb94bc387c31067e3bc718af3d31af9dbe70aa6f78e3b34406695486`。Turing `/tmp/khor-document-load-trace-verify.AjaVICpM` 的原种子、默认栈和相同拓扑对照。原始 `document-load-trace-field-results.tar.gz`（54 文件，SHA-256 `1125b8332923d229a2e5cd2245e2ae52d70090c63067fa0db61f829638128935`），解析 `document-load-trace-completed-summary.json`。线程与阶段可能重叠，这些累计值不相加为端到端耗时 |
| 出站准备下一层诊断 | 独立诊断分支追加 `ccb5c59288fc711479e950202ede5639624e8fd9`，分别计时 flush、导出、内容校验、stage receive / append / progress。仅记录既有调用耗时，全部原有写入与检查点顺序保留 | Lecun `/tmp/khor-outbound-phase-trace.ZctLvEA7`，控制 PID 3924962 / 启动时钟 11839591916，单 job 构建中；Turing `/tmp/khor-outbound-phase-trace-verify.BL1n2r2P` 等待封存产物后顺序复跑相同 NFSv4/ext4。本机 `outbound-phase-trace-*`、`lecun-outbound-phase-trace-build.sh`、`transfer-outbound-phase-trace.sh`。未把诊断提交合入产品分支，也未先改持久性或并发预算 |
| 优化标题对照 | 同一 b532 优化节点的 NFSv4 为 84228.47 ms，ext4 为 11849.37 ms，两项完成 | Turing `/tmp/khor-fair-visit-optimized-verify.XETE6WVQ/{nfs4,ext4}`。NFS 仍明显慢于 ext4，继续沿实际步骤和存储等待定位 |
| 优化显式同步 | v4 实际发出 `khor sync`，88586.23 ms 完成、退出码 0；PID 150 / 启动时钟 345954999 保持，三台对端随后可查，分别为 65.41 / 1394.78 / 424.50 ms。在线仍有 devices、roster、receipts 积压，五条离线记录超时 | Turing 同根 `explicit-sync-v4`；本机 `fair-visit-optimized-field-results/explicit-sync-v4/result/explicit-sync.json` 与 GDB / 探针原始记录。默认栈和 65 秒冷等待未改。优化产物完全去符号，`routeProbe.available=false`、`originalColdPathConfirmed=false`，不能据此宣称优化版命中已确认；非优化旧版 / 候选的严格冷路径对照独立保留。v1 夹具选项、v2 磁盘门、v3 符号准备失败均未发出请求，全部保留 |
| 连接诊断与桌面同步 | `f6226fafd` 让连接诊断先查常驻，无应答只读本地配置；`2ebd7118a` 让桌面同步先转交，发出后的错误不另建节点。`37ec67bfe` 让损坏 / 无法读取的端点记录返回错误，文件缺失和死 PID 保留原语义 | 合并旧树 `b45af8c14873f186b2adc121e1473ccc42adb9ec` 与候选 `f47141b528f564f262ec59e3b85c5c0a9fff11e2`。Lecun `/tmp/khor-client-controls-v2.xllaLNRz`：旧树连接 3 项失败、同步 1 通过 / 4 失败；候选连接 3 / 同步与故障 5 项全部通过。每项失败均检查请求或副作用断言 |
| 同一候选设备编辑 | 上述 Linux 合并候选的三项设备 IPC 与一项进程内 API 回归也全部通过，整批 12 项通过；完整原始结果已收到本机 | `client-controls-v2-complete.tar.gz`、`client-controls-v2-results/` 与 `run-client-controls-acceptance-v2.sh`；来源 / 摘要 `client-controls-v2-source-identities.json`、`client-controls-v2-inputs.sha256`。复用终止的前驱私有 source 槽，逐文件校对 3354 个归档文件，保留两版完整归档和二进制摘要 |
| 夹具准备错误 | 首轮连接构建复用了旧 catalog 生成物，缺少两条已在源码中的设备文案。另两轮在抢启动时的 gate 阶段失败；新增有界等待后又由实际编译发现 `TryLockError` 类型处理错误，均已修正 | `connections-compiler-errors.txt`、`client-initial-controls/` 和各原远端目录均保留。校正等待为 `TryLockError::WouldBlock`，见 [标准库定义](https://doc.rust-lang.org/std/fs/enum.TryLockError.html)。准备失败不计作产品红灯；本轮合并对照使用同一正确夹具检查旧 / 新实现 |
| Cargo 生成物时钟 | Git 归档时间早于共用 target 的产物时，Cargo 曾把旧 catalog 标为 fresh。后续控制先按工作机时间更新归档输入 mtime，内容保持精确归档；同槽的下一版只应用经验证的 diff | `run-connections-acceptance-v2.sh` 保存时钟处理，`run-client-controls-acceptance.sh` / `run-client-controls-acceptance-v2.sh` 保存最终源码校对与生成 API 检查。已排队的旧 v2 连接控制因已确认的夹具错误停止，原因收据仍在 `/tmp/khor-connections-client-v2.IgBwHxNx/superseded.json` |
| 官方 macOS 原生 `46281701938` | 已结束失败。49 项来源控制、三项设备 IPC、一项进程内设备 API、12 项真实 runtime-close 和 7 项 keeper 回归通过；共享 UI revision 的来源登记已实际通过。最后的签名 SSH 安装夹具因目标缺少 khor-server 失败 | 产品基线 32ffacb23，快照 / 树身份见归档记录。完整原始证据 `native-device-provenance-final/`、`native-device-provenance-final.log`、`native-device-provenance-failure.log`，39 组 Rust 日志摘要 `test-summary.json`。不是原生整体验收通过 |
| SSH 夹具修复候选与官方复跑 | `3722a5429` 在临时测试签名根下编译并冻结节点、宿主与 keeper，再内嵌到测试 CLI。官方 macOS 原生运行 [46292721297](https://github.com/colehank/khor-build/actions/runs/46292721297) 已进入 development 步骤，结果待出 | 产品基线 `d018ae369ca4842a57c4c402566d98e5736a9a55`，树 `5fbfd88aface7a25af2182852526b8315e31bd57`，快照 `2042501d494257019b046487c12400df28527e4a`，请求 `e2adf445ad024cb7a734cfabbbec2d98`；控制分支 `20852cb` 增加连接 / 同步 8 项。`native-client-ssh-submit.log`、`watch-client-ssh-native.py` 和独立观察结果持续留存。未重复提交，也未使用自托管 Mac |
| SSH 夹具报告契约复核 | `3722a5429` 新增夹具的校验有两项准备缺陷：把 `_runtime_info` 的角色 / 协议当作含构建身份的 `_release_info`，以及在 macOS 要求 Linux keeper。`2d74f58d7` 已按实际入口修正：节点分别检查两种报告，宿主只检查角色 / 协议，keeper 只在 Linux 编译并保留真实 Cargo 生产者与字节来源，不调用其不存在的报告入口 | 独立报告形状控制 `companion-report-contracts.json` 使用 Lecun 的真实封存节点与宿主，在私有 HOME 中核对，不能代替临时签名完整 SSH 验收。`46292721297` 的旧快照不含本修正，其他原生回归继续跟踪，已知有缺陷的准备流程不能记为通过。修正后官方原生 [46294791244](https://github.com/colehank/khor-build/actions/runs/46294791244) 已提交，等待同一串行原生组：基线 `38022ad315b36504d473ad850ea37fd6e46e44eb`，树 `3f2275e91769a8bad21817020c9176f3fd496d9c`，快照 `1e121768ca3d85112c839bb7819192c25947d88f`，请求 `e5f05f68ea6941b4a42eeb2e97555a12`；独立记录 `native-ssh-contracts-*` / `watch-ssh-contracts-native.py`。保留旧失败证据 |
| Turing 磁盘 | 首次对 24 个已结束运行镜像路径去重，余量从 17.91 回到 28.09 GiB。优化复测结束后，第二次在相同约束下处理 33 个路径，释放 11.65 GiB，余量从 22.64 回到 34.29 GiB，为两组诊断保留空间 | 第三次在新诊断两组都结束后，处理 22 个镜像路径，释放 7.72 GiB，余量回到 34.32 GiB。三次收据 `/tmp/khor-runtime-executable-dedup.{8kVP4hOB,rVinK9hu,eWSpIo67}`；本机 `runtime-images-dedup-result.json`、`optimized-runtime-images-dedup-result.json`、`doc-load-runtime-images-dedup-result.json`。仅合并字节、模式、属主及 xattr 相同且所有硬链接都属于已结束私有夹具的只读 ELF；逐次核对无活跃所有者。旧 inode / mtime 已留账，未改 NFS 种子、状态、清单、租约及日志 |
| 原长稳 | 最近一次采样（Lecun UTC 18:18:22，机器时钟约慢 9 分 40 秒）：100 小时空库约 6.95 h / 69.32 MiB，两组 72 小时负载约 14.20 h / 1211.47 MiB、12.34 h / 1224.93 MiB，样本年龄 14–70 秒 | `soak-status-current.json`；原控制进程继续跟踪，不重启。旧构建长测不能替代最终候选窗口 |

本轮 source-only 工作树新增源码提交还包括 `bde6cd318` / `ad081c038` 的回归，以及 `84145c68c` / `f47141b52` 的夹具修正。独立旧树工作树为 `/Volumes/disk0/Khor/worktrees/current/khor-runtime-client-controls-red-20261130`，只用于封存测试对照。桌面清点已扩展到其他 core 模块，见 [客户端清单](runtime-client-audit.md)。账户、网络设置、命令台、历史、工作区及其他修改和事件入口仍须收口。

完整存储诊断日志已归档到 `turing-completed-storage-raw-v2.tar.gz`（159 个文件，解包 72.43 MB，SHA-256 `ff2ac127f67d8194ae699b4e1bc7f067cec0c47408473174de3681774cf452a0`）。`summarize-storage-traces.py` / `completed-storage-trace-summary.json` 同时保留 strace 报告时长及 unfinished/resumed 墙钟跨度，线程间求和不能当作标题端到端耗时；解析不完整项单列。收集器第一次误包含保留的运行镜像，已主动停止，部分归档与原因收据保留；v2 只收白名单诊断文件。

本轮所有相对原始路径位于证据目录的 `full-plan-20261129/`。最新复现入口：`replay-client-controls.sh` 在新私有目录解包完整归档，先规范工作机 mtime，再使用本轮的正确旧树与候选。其 payload 文件名沿用 `client-controls-v2-*`；复制 `client-controls-v2-source-identities.json` 为 `source-identities.json` 并为本次 payload 生成 `inputs.sha256`，供脚本执行前核对。实际已通过的 v2 脚本复用了既有私有 source 槽，其执行记录继续保留，不在原槽重复运行。

```sh
# 新建私有目录并复制该轮归档、patch、摘要与控制脚本后执行；不要在原结果上重启。
nice -n 10 ionice -c3 bash replay-client-controls.sh "$d"
ssh lecun 'cat /tmp/khor-client-controls-v2.xllaLNRz/state'
ssh turing 'cat /tmp/khor-fair-visit-optimized-verify.XETE6WVQ/explicit-sync-v4/state'
gh run view 46294791244 --repo colehank/khor-build --json status,conclusion,jobs,url
```

优化显式同步的独立复现入口是证据目录 `full-plan-20261129/replay-optimized-explicit-sync.sh`：在 Turing 新建 `/tmp/khor-optimized-sync-replay.XXXXXXXX` 空目录后将其作为唯一参数执行。脚本复用封存产物与 v4 四个已校验 helper，保留原 NFSv4 种子、默认栈、65 秒冷等待和无 `open_shell` 的模式；不会覆盖旧结果。该复现脚本已做语法检查，本轮未为它重复启动同一场景。

CLI 请求完成、同 PID / 启动时钟、对端可查及冷路径探针分别验收。实际安装版文件打开 Busy、正式签名安装与回退、真实 App 生命周期、Windows 原生及移动真机仍按完整计划阶段执行；合并与发布另行决定。

### 2026-11-30 00:38 已归档状态

上一轮是实际进展：追加冷路径证据，完成设备编辑候选实现，并修复官方原生构建发现的输入登记遗漏。整体计划继续执行，以下各项仍按最终候选、真实平台和安装包范围验收。

| 项目 | 最新实际结果 | 后续动作与证据 |
| --- | --- | --- |
| `b532f043b` 非优化显式同步 | 默认线程栈、65 秒冷等待，GDB 从 `handoff_operation` 进入相同 `line_to_inner` 路径。请求 128837.43 ms 完成、退出码 0，PID 150 / 启动时钟 345178847 保持；三台对端后续查询 200.25 / 181.25 / 435.77 ms。在线仍有 devices、receipts 积压，五条离线记录超时 | `full-plan-20261129/fair-visit-field-results/explicit-sync/` 的 `explicit-sync.json`、`explicit-route-gdb.log`，汇总 `comparison.json`。此构建没有后续设备编辑候选 |
| `b532f043b` 标题对照 | ext4 为 25993.83 ms，NFSv4 仍超过 180 秒。跨轮起点回归通过，标题传播尚未修复 | 同目录 `nfs4/`、`ext4/` 原始记录。继续查真实轮次起点、所选文档与实际工作耗时 |
| Linux 优化版完整 flow 门禁 | Lecun `/tmp/khor-fair-visit-optimized.GOzaYAhd` 的六项真实 flow 回归已全部通过，正在封存节点。编译阶段单个 rustc 持续消耗 CPU，曾记录 RSS 约 11.62 GiB；当时可用内存约 90.62 GiB，磁盘约 112 GiB | 来源仍为 `b532f043b`。原有 30 秒和 32 MiB 预算下全部通过。原始记录 `fair-visit-optimized-results/`。非优化四通过、两边界失败及旧版同配置失败的记录继续保留 |
| 新增 NFS 轮次诊断 | 独立工作树 `/Volumes/disk0/Khor/worktrees/current/khor-runtime-fairness-trace-20261129`，提交 `879aca6ee7997d81215a178e1a5c208c01af87be`。仅增加轮次游标、入选文档、实际步骤、排队和发布时序日志 | Lecun `/tmp/khor-fairness-trace.9h9g1Zog`，PID 3753252 正等串行构建锁。封存后由 `transfer-fairness-trace.sh` 传到 Turing `/tmp/khor-fairness-trace-verify.ARS9Gydy`，接在已结束的显式同步夹具之后串行复跑 NFSv4/ext4。未更改持久性和写入确认 |
| 官方 macOS 原生验证 `46276345058` | 已结束失败。此前 runtime/update、真实 Bun agent 租约、ACP 设置与进程、文件交付、历史导出、桌面升级 15 项和组件契约 2 项通过；在 CLI 来源校验处拒绝未登记的 `apps/gui/ui_revision.rs`，后续原生用例没有执行 | 全部日志和收据在 `native-hosted-final/`、`native-hosted-final/test-summary.json`，失败详情 `native-hosted-bun-failure.log`。不能记作原生整体验收通过 |
| 来源登记修复 | `32ffacb2358b68f1dab685b46b6a9d2442582cf6` 为 khor-web 和 khor-gui 分别显式冻结 `apps/gui/ui_revision.rs`。两项新增控制先因相同遗漏失败，再通过；Lecun Python 3.11 全部 49 项控制通过，仍拒绝源码变化后的旧产物 | `provenance-revision-red.log`、`provenance-revision-ui-green.log`、`provenance-revision-green-final.log`。首次全套的五个文件时间顺序失败另存 `provenance-revision-full-initial.log`；仅在测试 prepare 后等待 20 ms，让模拟产物晚于准备时刻，实际构建校验没有时间容差或豁免 |
| 设备编辑迁移候选 | `393a141a6` 让置顶、改名、关注目录、接收目录、忘记设备和按设备暂停经常驻节点执行；新增消息尾部追加，按独立能力协商，已发送请求回包丢失时禁止直接重写。一个写槽与八个等待名额由实际工作持有；成功写入唤醒已有读者。`b905db69b` 让进程内 Web/API 直接用已有节点 | 新增三项真实 IPC / 回包丢失 / 旧能力回退回归，以及一项关闭客户端入口、持初始化锁的进程内 API 回归。尚待实际构建执行，真实 App 和安装包验收继续单列。移动命令改为异步，超大旧式列表兼容路径仍有 Node 构造，需要在完整客户端收口时核对 |
| 新官方 macOS 原生验证 | [46281701938](https://github.com/colehank/khor-build/actions/runs/46281701938)，请求 `d454c3bb95254f6a84b291b347982ee7`，产品基线 `32ffacb23`，快照 `b6938e81167efce82679f43a18cb774821f3931a`，源码树 `4a48ecc324c7fd3030b0026603ffb251fe2e1dd1`。prepare 已成功，development 正运行 | 控制分支 `verify/runtime-architecture-20261129` 的提交 `91dc0f1` 在完整原生流程增加 49 项控制、设备 IPC 和进程内 API 用例。收据 `native-device-provenance-submit.log`，只读跟踪脚本 `watch-device-native.py` 结束后收集原始证据。未跟踪文件没有进入快照 |
| 桌面显式同步发起端候选 | `bde6cd3181eebe0b840cccc42492ffbbabc1cf60` 增加持锁与回包丢失回归，`2ebd7118a5e906ba79ec9fcf07ff1367002b965c` 把 IPC 转交提前到 Node 构造之前。`058253568f19427f8ec2ac4478b692e7aad0f3f2` 补无常驻单次同步回归。继续使用已有 SyncNow 消息和 300 秒节点预算，发出后的错误直接返回 | Lecun `/tmp/khor-desktop-sync-client.e71F0J8Y`，控制 PID 3812692 / 启动时钟 11839058779，已核实活着并等待 Cargo 串行锁。`run-desktop-sync-acceptance.sh` 将跑旧实现两项失败、精确候选三项通过；`desktop-sync-source-identities.json`、`desktop-sync-inputs.sha256` 保存来源。此批覆盖桌面发起端，冷选路路径继续由 Turing 独立夹具核对，尚无本批实际测试结果 |
| 连接诊断客户端候选 | `a59875f915a897bda0978daa531085e850a077bf` 增加三项回归；`f6226fafddc0e15b6c7c9437a6c72f719c5d75b3` 改用 `NodeClient` 查询活连接。节点未启动或未应答时只读中继配置，不创建身份、信任和文档。名称映射沿用设备查询及其旧版/超大表回退 | Lecun `/tmp/khor-connections-client.PTa8DboL`，已核实控制 PID 3802165 / 启动时钟 11838993635，正等待同一串行构建锁。`run-connections-acceptance.sh` 将在私有 HOME、运行目录与 PID/网络命名空间中先跑旧实现三项失败，再跑候选三项通过及设备 IPC / API 四项回归。来源、摘要和控制记录为 `connections-source-identities.json`、`connections-inputs.sha256`、`connections-acceptance-controller.log`。没有把排队当作测试通过 |
| arena 停读对照 | Lecun `/tmp/khor-arena-stalled.wunfdFAc` 已完成。三轮默认恢复期匿名 PSS 为 189.01–201.32 MiB，arena=2 为 55.54–67.52 MiB；CPU 分别增加 100–112 / 99–109 ticks，FD 均回到 26，原 PID / 启动时钟保持 | 完整原始记录 `allocator-arena-stalled/`、`comparison.json`，启动脚本 `run-arena-stalled-control.sh`。此模式没有读取延迟指标，不能据此比较响应速度。参数只在隔离夹具设置 |
| arena 突发读取对照 | Lecun `/tmp/khor-arena-parallel.JWLxAyhy` 已完成六组。每组四批、每批八个并发 12 MiB 请求，默认和 arena=2 每批都只接纳一个，其余七个返回 503。已接纳响应全部校验内容，24 次并发资源查询均成功，PID / 启动时钟和恢复 FD 保持 | `allocator-arena-parallel/`。默认恢复匿名 PSS 100.17–101.29 MiB，arena=2 为 43.80–66.95 MiB；各组已接纳读取中位耗时 93.58–99.70 / 86.61–92.11 ms。这覆盖现有背压下的突发请求，尚未覆盖八个大响应同时处理；生产策略继续保持。最初把 503 当作失败的夹具 `/tmp/khor-arena-parallel.U1f1AkWx` 保留 |
| 优化版独立显式同步已排队 | 来源 `b532f043b`，复用六项 flow 门禁后的精确封存产物。Turing `/tmp/khor-fair-visit-optimized-verify.XETE6WVQ` 已备好原夹具，顺序为独立显式同步、NFSv4 标题、ext4 标题 | `transfer-fair-optimized.sh`，本机跟踪 PID 52217，收据 `fair-visit-optimized-transfer-controller.json`。先等构建封存，再接在新诊断 ext4 之后串行运行；没有执行到的用例不能记为通过。检查时 Turing `/tmp` 剩余 32 GiB，仍高于原夹具 20 GiB 保护门槛 |
| 原有长稳 | 三个已核实控制进程继续运行，最近样本年龄为 19–69 秒。100 小时任务约 5.12 h / 69.07 MiB；两组 72 小时任务约 12.36 h / 1172.79 MiB、10.50 h / 1171.97 MiB | `soak-status-current.json`、`soak-process-current.log`。时间窗口不同，不能直接作相同负载窗口比较；最终候选窗口仍须补齐 |

本轮继续分析已归档 `da56c054d` 的分段日志，按完整闭包名称分组，避免 `job=` 中的空格截断归因。NFSv4 主节点传输步骤工作累计 81.84 秒、处理对端请求累计 42.93 秒；对端两项为 42.35 / 64.30 秒。这里只累加对应工作段，不把多个请求的排队时间相加当作端到端延迟。原始日志仍未进入标题动作，新增汇总为 `nfs-trace-results/job-comparison.json`。系统调用汇总 `nfs4-syscalls.json` / `ext4-syscalls.json` 可见大量存储打开和发布操作，tracer 会扰动时序；当前不能只凭 fsync 总和判定根因。下一轮 `KHOR_NFS_VISIT` / `KHOR_NFS_TURN` 将核对跨轮游标与实际入选文档，再决定最小修复。

本轮实际分配器试验的复现入口如下。`$d` 是上述每次新建的隔离目录，目录内保留运行脚本、采样器、共享 helper 和产物摘要；重跑时另建目录并复制 helper，不能在封存结果上重启。

```sh
nice -n 10 ionice -c3 bash "$d/run-arena-stalled-control.sh" "$d"
nice -n 10 ionice -c3 bash "$d/run-arena-parallel-control.sh" "$d"
# 只读核对已有 Linux 构建、排队状态和官方原生运行：
ssh lecun 'cat /tmp/khor-fair-visit-optimized.GOzaYAhd/state'
cat full-plan-20261129/fair-visit-optimized-transfer.state
gh run view 46281701938 --repo colehank/khor-build
```

新增原始记录均位于证据目录的 `full-plan-20261129/`。资源检查和 Cargo 串行约束继续有效。本机没有运行编译或 App，正式签名安装、真实 App 操作及移动真机接续仍按完整计划验收。

### 2026-11-29 已归档及启动记录


- 用户已明确允许向当前公开的 `colehank/khor-build` 推送源码快照并验证，并要求本轮改用 GitHub 官方 runner。控制分支为 `verify/runtime-architecture-20261129`，工作树为 `/Volumes/disk0/Khor/worktrees/current/khor-runtime-validation-control-20261129`。当前控制提交 `2b68e7c3a84d5570619d443ae2ac19fcb2f9f5bc` 使用 `macos-26`，固定 Node 22.19.0、Rust 1.95.0、Bun 1.3.14，单 Cargo job，关闭增量及调试信息。脚本中的专用 Mac 路径仅在本次执行器的临时源码包内替换为 runner 临时目录。
- 原生验证 `46274231490` 在自托管机器的 Set up job 下载 action 时超时，未执行产品命令。重试 `46275469651` 随用户改用官方 runner 的指令取消。官方初次 `46275743863` 成功取得源码和工具链，在 agent 编译前因缺少 Bun 退出，日志与来源收据保存于 `native-hosted-missing-bun/`。补齐固定版本后启动 [官方原生验证 46276345058](https://github.com/colehank/khor-build/actions/runs/46276345058)，目前仍运行。请求 `c41dfb9554c14dc1b300ab279b962a5f`，快照 `78483a685dc5c8ac44542995c1a99afe0e964b5d`，产品基线 `155f45a058ae216a307c42c37ec33ee4defcbf84`，源码树 `1cfa5d0646889b79a5e3e0a3486264a5a5f440e8`，没有未跟踪文件。后续调度命令继续明确传入该控制分支。
- [跨平台契约矩阵 46274900679](https://github.com/colehank/khor-build/actions/runs/46274900679) 已全部成功。Ubuntu/macOS 分别通过 29 项运行时和 43 项升级测试，Windows 通过 26 项运行时和 29 项升级测试，另有隔离子进程辅助测试。iOS 共享运行时编译成功。Unix 的真实 Bun agent 租约测试因需要实际二进制而忽略，正在完整原生任务中执行。此矩阵源为 `830693d57` 的快照 `f422eb4a94854b49349101812518552124978f6c`，源码树 `6e0f3270306c9f8768a075b061476497e7dc1fb9`。原始日志在 `contracts/`。它覆盖共享契约，完整 Windows 安装包和移动真机验收仍待执行。
- NFS 分段诊断为隔离提交 `da56c054de8dd52543aef77bd66ebb6ff12bd90e`，Lecun 构建 `/tmp/khor-nfs-step-trace.lUWYSx53`，Turing `/tmp/khor-nfs-step-verify.UrSi5XKs`。串行 ext4 用例在 9330.45 ms 收到标题，NFSv4 超过 180 秒仍未进入标题交换。NFS 主节点记录 devices 16 次、roster 2 次，对端 devices 11 次、roster 3 次，两端标题动作均为零。工作席位排队最长为 17.632 / 24.416 秒，说明早期文档的重工作占满多轮预算，不能把整段延迟归为一次 fsync。原始诊断、文件系统等待和汇总位于 `nfs-trace-results/`，写盘、发布和确认约定未改。
- `3afd0994b830eee9370a34b777910cb1e9977753` 增加真实双节点的跨轮饥饿回归，等待现有 30 秒预算实际用尽，再检查下一轮先处理小文档。`b532f043b44d8ec471594db11d0b14f6c6f9b95b` 将上次实际尝试的文档保存在既有 peer round 状态中，下一轮从其后继续，汇总顺序仍固定。配对专用路径、字节预算、工作并发、写入确认和持久性保持原约定。旧实现在 Lecun `/tmp/khor-fair-visit-red.BCsP211d` 的回归按预期失败，下一轮先进入 `devices`；候选改为先进入 `seen`，该项通过。候选非优化全套在 `/tmp/khor-fair-visit-green.sBS891GX` 为四项通过、两项失败，完整原始日志在 `fair-visit-green-unoptimized/`。
- 非优化失败的两项为 `a_real_last_single_chunk_budget_defers_a_bidirectional_exchange` 和 `few_op_chat_defers_a_two_body_exchange_with_one_real_chunk_left`，均未在原有 30 秒内达到 32 MiB 的最后一块窗口。相同旧实现、构建配置和私有运行目录对照也在同处失败，分别为 63.11 / 45.07 秒，候选为 62.35 / 48.05 秒。原始对照在 `fair-visit-budget-control/`，远端 `/tmp/khor-budget-control.RTJ9RiPU`。最早两个对照因运行目录权限不够严格，在 resident 启动前失败，保留为排除用例；私有权限修正后才取得上述业务测试结果。测试预算、正文和断言没有缩小或放宽。
- 优化构建的完整六项 flow 复测已排队，来源仍为精确 `b532f043b`，目录 `/tmp/khor-fair-visit-optimized.GOzaYAhd`，控制 PID `3725831`、启动时钟 `11838530539`。它持有现有优化 target 锁，并与其他本轮 Cargo 操作共用串行锁。只有全套通过才封存该优化节点。当前非优化候选另行构建诊断节点，`diagnostic.state`、`diagnostic-artifacts/` 与全套测试失败记录分开保存，不能记作验收通过。
- Turing `/tmp/khor-fair-visit-verify.OpE61krO` 已准备相同 NFSv4/ext4 标题对照。诊断传输脚本 `transfer-fair-diagnostic.sh` 等待精确产物封存并校验摘要后，以低优先级串行运行两种文件系统；控制状态在 `fair-visit-diagnostic-transfer.state`。旧的全套通过门禁传输已经因测试失败退出，保留 `fair-visit-storage-transfer.state`。最终显式同步控制器 PID `546097` 等待 ext4 夹具出现，再由既有 wrapper 等待其退出，随后在 `explicit-sync/` 沿用默认栈、封存 NFS 种子、冷选路与 GDB 记录直接运行 `khor sync`。原始 `288ea5f9d` 冷路径崩溃验收继续保留。
- 本轮最后检查，非优化诊断节点已在 Lecun 封存，`diagnostic.state` 为 `complete`，三件产物摘要在 Turing 均通过校验。优化版六项 flow 构建已进入 `building_real_node_test`。Turing 的 `nfs4/state` 已进入 `running_active_peer_preflight`，`ext4/state` 为 `waiting_for_previous_turing_fixture`，最终显式同步控制器仍等待这一串行链完成。此时官方原生运行 `46276345058` 仍为 `in_progress`。
- 本机源码格式检查确认新增修改通过，`link.rs` 仍有八处与 `bbc4580af` 逐字相同的既有格式差异。记录为 `fair-visit-link-format.log` 和 `fair-visit-format-comparison.json`。本轮新增节点实现尚未进入当前官方原生快照，后续须用最终候选重跑原生门禁。
- 回归夹具一次启动填错完整来源哈希，已停止，保留为 `/tmp/khor-fair-visit-red.3dz1WBtb`，验收排除。正确来源的构建成功后，封存脚本遇到 Lecun Python 3.8 没有 `hashlib.file_digest`。已保留失败状态，用兼容摘要和同一编译产物继续测试，没有覆盖归档源码。具体启动、摘要和兼容续跑脚本均在本批证据目录。
- 分配器对照已完成。使用同一既有文本缓冲修复产物，八次 12 MiB 完整读取后，默认匿名 PSS 从 20.48 到 188.01 MiB，固定阈值组从 18.98 到 21.78 MiB；停读组分别从 21.66 到 201.09 MiB、19.22 到 22.25 MiB。原始数据和进程身份在 `allocator-complete/` 与 `allocator-stalled/`，远端分别为 `/tmp/khor-allocator-control.4qMc0aBd`、`/tmp/khor-allocator-stalled.5DSuZv6c`。参数只在隔离夹具设置。GNU 文档说明显式阈值会关闭动态调整，因此继续测 CPU 与请求耗时后再决定产品方案。[GNU 分配器参数](https://sourceware.org/glibc/manual/latest/html_node/Memory-Allocation-Tunables.html)
- 三轮交错顺序的完整读取耗时对照已完成，远端 `/tmp/khor-allocator-latency.DktoxssY`，原始记录在 `allocator-latency/`。默认每轮请求中位耗时为 85.87–90.06 ms，128 KiB 固定阈值为 96.87–99.06 ms；对应 CPU 为 53–56 / 63–66 ticks。因此暂不采用该固定阈值作为生产默认值。
- 后续三轮交错对照只改变 arena 数量，远端 `/tmp/khor-allocator-arena.Awl8ToFC`，原始数据在 `allocator-arena/`。默认恢复期匿名 PSS 为 173.54–197.59 MiB，arena=2 为 55.17–67.07 MiB，arena=4 为 68.46–80.54 MiB；每轮读取中位耗时分别为 86.08–93.03、78.31–79.71、70.89–79.67 ms。该结果支持继续验证 arena 限制，尚须停读、并发及最终容量预算对照。当前没有修改生产分配器策略，原现场 12.5 GiB 的成因仍未确认。先前未启动回环的失败夹具仍保存在 `/tmp/khor-allocator-control.ep7oSwQX`。
- 三组既有长稳控制器仍存活，原数据继续保留。100 小时控制 PID `3366967`，启动时钟 `11836785573`，本次采样约 3.65 小时。两组 72 小时 PID `2884950`、`3003703`，约 10.91 / 9.06 小时，实际进程仍运行原路径的 `runtime-soak.py`。最新进程身份和样本在 `soak-process-current.log`、`soak-status-current.json`。完成后按原窗口验收，最终候选的同口径窗口仍须补齐。
- 桌面剩余入口已开始按真实源码清点，见 [桌面客户端迁移核对](runtime-client-audit.md)。设备修改、账户、网络设置、诊断及任务控制还有构造节点的入口，不能把已迁移的会话写入与完整组件包启动路径当成整个阶段 3 完成。

本批原始收据位于证据目录 `full-plan-20261129/`。`native-hosted-bun-submit.log`、`native-hosted-control.yml` 保存当前官方调度和控制源。只读的 `watch-hosted-native.py` 每 45 秒检查该运行，结束后保存完整日志和 `dev-evidence`，控制收据为 `native-hosted-watch-controller.json`。`fair-visit-*-source.sha`、`fair-visit-*.path` 保存 Linux 精确来源与远端位置。本机继续只做源码操作，合并与发布仍单独决定。


### 本批复现入口

官方原生任务从源码工作树调度，保留独立控制分支。实际来源、快照和运行号由命令生成，不能手填缩写哈希。

```sh
TMPDIR=/Volumes/disk0/Khor/tmp/runtime-architecture \
  python3 -B scripts/dev.py check --task native \
  --builder-ref verify/runtime-architecture-20261129
```

Linux 跨轮回归的测试名是 `link::documents::flow_tests::a_timed_out_document_visit_gives_the_next_document_the_next_turn`。证据目录的 `run-fair-visit-check-py38.sh` 与 `run-fair-visit-suite-build-py38.sh` 分别用于单项和全套隔离测试。输入是新建的 Lecun 临时目录、其中的完整 `source.tar.gz` 与 `archive.sha256`，以及由 `git rev-parse` 取得的完整归档提交号。构建使用同一个显式串行锁和一个 Cargo job。每项测试在新的用户、PID 和网络命名空间运行，回环网卡必须先启动，HOME、运行和临时目录均属于夹具。

Turing 的候选传输与短测脚本为 `transfer-fair-visit.sh`，控制状态为 `fair-visit-storage-transfer.state`。全套通过门禁传输已按实际失败结果退出。独立诊断传输 `transfer-fair-diagnostic.sh` 等待诊断产物封存，核验三件产物摘要后再串行运行 NFSv4 与 ext4 的 180 秒标题夹具，结果仍按诊断记录，不能替代全套门禁。复跑应创建新目录并保留旧目录。原 `288ea5f9d` 的冷路径崩溃及显式 `khor sync` 命令继续使用下文已验收的独立同步入口。

## 最近已经验收的结果

| 项目 | 已验证结果 | 证据目录内的记录 |
| --- | --- | --- |
| Web 查询远端机器崩溃 | `20bbbfb0a` 将远端机器详情移出通用 Web 分发帧。Turing 在相同 NFS 数据、默认线程栈下查询三台对端成功，原节点 PID 和启动时钟保持一致。旧分发帧约 1.10 MiB，GDB 捕获到旧版在冷路径拨号时的栈探测故障。 | `turing-field-web-crash-gdb`、`turing-field-web-stack-nfs` |
| 设备表锁与列表 Busy | `15127b9cc`、`288ea5f9d` 让设备和会话列表复用发布快照。持有设备 `.pile` 时，旧版两项都报忙。候选读取最新别名和标题，ext4 为 16.74 / 39.69 ms，NFSv4 为 34.05 / 91.88 ms。14 项现有 Web 回归通过，包含标题锁下的等待边界。 | `turing-device-pile-before`、`turing-device-pile-transfer.H4KnH4FB/receipts`、`lecun-device-quit-joint/web-full-reaped.log` |
| 初始化锁与 CLI 退出 | `0d52aaf89` 让 `khor quit` 校验存储归属后通过进程收据停止实例。初始化锁持续持有时，实际 CLI 完成退出，keeper、节点和宿主都结束，存量文件得到保留。`b91aa7e2e` 修正了测试启动竞态，测试依赖可以回收孤儿的 PID 1。 | `lecun-device-quit-joint/quit-reaped-retry.log` |
| 本机与跨端打开文件 Busy | 已复现重复构造节点争用存储初始化锁。候选的目录、状态、正文及预览由现有常驻节点处理，真实 Web 和 CLI 回归覆盖本机、ext4 配对和 NFSv4 配对。真实用户安装版与 macOS 原生界面仍待复测。 | `lecun-direct-web-file-reads-before.log`、`lecun-direct-web-file-reads-verified.log`，完整索引见 [迁移规划](runtime.md) |
| 轻量 keeper 容量 | 签名旧版 `v0.2.0-rc.35` 与优化开发版 `227223fd5` 三轮对照。1、10、50 路 PTY 的进程组 PSS 中位数从 70.48、99.86、216.16 MiB 变为 72.18、86.50、134.00 MiB。50 路创建耗时 p95 从 2323 降至 268 ms，三档均达到计划预算。 | `lecun-keeper-capacity-227/comparison.json` |
| 大文档文本读取 | 在同一优化基线 `2931a8a8a` 上单独替换 `51a222f01` 的文本读取实现，八次 12 MiB 读取后的匿名 PSS 增量，读完组从 285.97 降至 179.14 MiB，停读组从 303.17 降至 178.51 MiB。堆与映射对照显示大量空间由 glibc arena 持有，手动 trim 只回收约 3 MiB。原现场 12.5 GiB 的成因仍未确认。 | `lecun-soak-text-buffer-results/comparison.json`、`lecun-doc-read-malloc-report`、`lecun-doc-read-mapping/comparison.json` |

## 本轮显式同步与存储诊断

本轮证据集中在证据目录的 `sync-independent-round/`。Turing 远端同步夹具位于 `/tmp/khor-independent-sync.1uz6M0J5`，存储诊断位于 `/tmp/khor-storage-diagnostic.dwaDbeq2`。每个用例复用封存的 NFSv4 种子、三个活对端和五个离线条目，保留三个发布链接，使用私有 HOME、运行目录与用户、PID、网络命名空间。Turing 控制器使用 `nice -n 12 ionice -c3`，线程栈保持默认值。

### 显式同步已经走过同一冷路径

新夹具在三台对端机器查询通过后等待 65 秒，直接发出真实 `khor sync`。PTY 创建已移到独立的存储用例。GDB 仅在同步的调用栈经过冷拨号时保存路径，之后禁用该断点，继续捕获崩溃。

| 节点构建 | 请求结果 | 进程身份与后续查询 |
| --- | --- | --- |
| `288ea5f9d` 非优化 | 9.562 秒后 CLI 返回读取回包失败。GDB 从 `run_handoff` 经同步轮次、中间节点选路进入 `line_to_inner`，在原 `+28` 栈探测指令收到 SIGSEGV。 | 原 PID `150`、启动时钟 `344470831` 变为僵尸，keeper 拉起 PID `1083`。随后三台对端查询成功。 |
| `47aaeddd4` 非优化 | 98.945 秒完成，CLI 退出码 0。GDB 保存了经过独立 `handoff_operation` 的相同冷选路路径。三台在线节点报告部分同步，五条离线记录返回连接超时。 | 原 PID `150`、启动时钟 `344532895` 保持，端点 PID 仍为 `150`。三台对端查询分别为 153.61、406.56、150.55 ms。 |

候选的三台在线结果仍包含 `devices`、`roster`、`receipts` 待处理项。上述结果验收了原崩溃路径的进程稳定性和显式请求回包，后续继续验收积压清空。完整请求输出、构建摘要、进程身份和对端查询在 `comparison.json`，原始栈和日志分别在 `baseline/` 与 `candidate-dev-ready/`。夹具旧的 `first_rename_passed` 状态名只表示记录流程结束，判定使用 `explicit-sync.json` 和调用栈。

一次早期候选运行在 GDB 附加、断点尚未就绪时发出 CLI，得到存储忙，节点当时被调试器暂停。这组保存在 `candidate-dev-rejected/`，验收排除。夹具随后增加 `ROUTE_PROBE_READY` 等待，并在清理时恢复同一启动时钟的残留暂停进程，正式重跑取得上表结果。

上轮的两组归档仍保留。`field-sync-handoff-dev` 在 `open_shell` 的只读快照错误处退出，尚未发出同步。`field-sync-handoff-optimized` 发出了同步，原 PID 和启动时钟保持，但夹具 60 秒终止了 CLI。源码的 `SyncNow` 预算为 300 秒，本轮给 CLI 315 秒外层期限，记录其真实结束结果。上轮优化版的冷路径证据仍以该轮实际记录为准。

以下命令在 Turing 创建新的非优化候选复测副本。旧版对照将产物目录换为 `/tmp/khor-device-quit-artifact.GZ98S1y8`，构建信息换为同步夹具的 `baseline/build-info.json`，预期节点来源换为完整的 `288ea5f9dec989e03491f3b74aebb706c2a6ff73`。

```sh
root=/tmp/khor-independent-sync.1uz6M0J5
d=$(mktemp -d /tmp/khor-independent-sync-rerun.XXXXXXXX)
cp "$root/candidate-dev-ready/"*.py "$root/candidate-dev-ready/run-field-active-peer-preflight.sh" "$d/"
KHOR_FIELD_ARTIFACTS=/tmp/khor-field-sync-handoff.Ab8QxvHv/bin \
KHOR_FIELD_BUILD_INFO=/tmp/khor-field-sync-handoff.Ab8QxvHv/field-build-info.json \
KHOR_FIELD_CLI_SOURCE=f6b5e64b2e211ee1244565a691265abb4fbd33c5 \
nice -n 12 ionice -c3 bash "$d/run-field-active-peer-preflight.sh" "$d" \
  "$root/candidate-dev-ready" nfs4 \
  --expected-server-source 47aaeddd42c79b93095e285473c771155699f925 \
  --first-rename-only --observe-storage-waits --explicit-sync-only
```

复跑前按脚本检查资源余量，并确认前一夹具已经结束。源码版本的脚本分别在证据目录的 `sync-independent-round/field-active-peer-preflight.py`、`field-memory-replay.py`、`field-process-density.py` 和 `run-field-active-peer-preflight.sh`。后三个文件位于证据目录顶层。

### 设备快照与标题传播

`0a7a5d28b` 为严格只读快照补充具体失败原因，区分块消失、导入失败、名称集合变化、未解决依赖、发布指纹变化和代次变化。各分支继续按原条件拒绝不完整读取。完整 Git 归档在 Lecun `/tmp/khor-snapshot-diagnostic-exact.vdzUi1kv` 构建，单个 Cargo job 完成。构建身份与三件产物摘要通过校验，现有 `store::tests::an_old_pile_is_reseeded_under_one_name` 通过。本机完成源码格式检查，`link.rs` 的八处差异与交接提交 `bbc4580af` 的差异完全相同，记录为 `source-format-check.log` 与 `baseline-format-check.log`。Lecun 缺少 `rustfmt`。一次来源标记不完整的初始构建未通过产物封存检查，后续使用完整提交号重新构建。

同一诊断构建的两端隔离发布对照沿用现有等待采样，另为主节点和属主记录文件系统调用耗时。

| 文件系统 | 首次 `open_shell` | 改名传播 | 会话列表 Busy |
| --- | --- | --- | --- |
| ext4 | 3817.42 ms，首次成功 | 37177.58 ms | 本轮未出现 |
| NFSv4 | 10552.77 ms，首次成功 | 149501.16 ms | 两次，5051.01 与 5108.80 ms |

原始日志在 `ext4/` 与 `nfs4/`，计算结果在 `title-comparison.json`、`ext4-syscalls.json` 与 `nfs4-syscalls.json`。NFSv4 主节点和属主分别记录 123 与 168 次 `rename`，中位耗时为 104.11 与 108.68 ms，ext4 为 0.13 与 0.09 ms。NFSv4 两端全部 `openat` 累计耗时分别为 60.08 与 64.52 秒，`fsync` 为 0.66 与 1.90 秒，单次 `fsync` 最长约 0.91 秒。线程间耗时可以重叠，采样还包含本机进程表读取。以上测量把后续调查收窄到反复打开存储、传输登记和发布操作，仍需将标题请求的等待直接关联到持锁调用与具体文档。

90 秒同令牌重复创建专项共 19 次请求，3 次失败均为读取期间发布块指纹变化，成功请求均指向同一会话。完整记录已收集到 `snapshot-before/`。`de040a002` 将 `recovery_peer` 改为使用已有的 `device_reader`，沿用发布指纹、代次与完整性检查，减少重复全量导入设备表的窗口。修复后的同一 90 秒夹具共完成 38 次请求，快照错误为零，成功请求均指向同一会话。请求中位耗时从 4369.80 降至 1347.94 ms。数据与构建身份在 `snapshot-before/`、`snapshot-after/` 和 `snapshot-comparison.json`。

修复的封存节点来自 Lecun `/tmp/khor-recovery-snapshot.LN8jSZEa` 的完整 `de040a002` 归档，三件产物摘要通过校验。随后在该归档源码上应用 `a9877bc6e` 的测试补丁，现有节点测试入口运行 `link::recovery_peer_reuses_a_validated_snapshot_and_refreshes_published_changes` 通过，覆盖重复读取复用和另一写者发布后的别名刷新。原始补丁和日志保存在 `recovery-build-results/`。Turing 修复后用例为 `/tmp/khor-snapshot-fixed.QZuYpbw9`，从同一封存种子恢复，仍使用默认线程栈和相同的三台对端。

以下命令在 Turing 复跑修复后的 90 秒同令牌专项，输出进入新目录。修复前用例沿用存储诊断目录的 `snapshot-stress` 脚本及其 `bin`、`build-info.json`，预期来源为 `0a7a5d28b5f6d0685e8256f7d7878571e3f6a431`。

```sh
root=/tmp/khor-snapshot-fixed.QZuYpbw9
d=$(mktemp -d /tmp/khor-snapshot-fixed-rerun.XXXXXXXX)
cp "$root/"*.py "$root/run-field-active-peer-preflight.sh" "$d/"
KHOR_FIELD_ARTIFACTS="$root/bin" \
KHOR_FIELD_BUILD_INFO="$root/build-info.json" \
KHOR_FIELD_CLI_SOURCE=f6b5e64b2e211ee1244565a691265abb4fbd33c5 \
nice -n 12 ionice -c3 bash "$d/run-field-active-peer-preflight.sh" "$d" "$root" nfs4 \
  --expected-server-source de040a002d7e5727fe4c3f871a7636de40e2100a \
  --first-rename-only --observe-storage-waits
```

独立小文件对照在 Khor 夹具结束后运行，每组 8 次新文件写盘并替换已有目标。ext4 的重命名中位耗时为 0.04 ms，NFSv4 为 89.59 ms。保持旧目标文件打开时，两者为 0.02 与 215.56 ms。原始数据为 `rename-control.json`，复现脚本为 `rename-control.py`。该结果确认受测 NFS 本身存在显著发布延迟，后续继续检查应用内传输登记和发布临界区的调用放大、存量设备文档积压及轮次调度，再据证据修改。写入确认、持久性和恢复约定继续作为回归判据。实际安装版文件打开 Busy 复测列在 `runtime.md` 原有阶段。

## 构建与长稳任务

本轮起止的长稳原始样本位于 `sync-independent-round/soak-status-initial.json` 与 `soak-status-close.json`。三组仍在运行，按原计划跟踪完成后的首尾稳定窗口。

| 任务 | 截至交接的状态与查看位置 |
| --- | --- |
| Lecun 完整源码优化 `47aaeddd4` | 已完成。目录为 `/tmp/khor-sync-handoff-release.QgmzoGCg`，`artifacts/` 下保留 `artifact.sha256` 和 `server-info.json`。较早的 `/tmp/khor-device-snapshot-optimized.QmByGfk9` 用不完整源码覆盖构建失败，本次使用完整 Git 归档。 |
| 优化版 Turing 自动复测 | 已收集。证据目录的 `field-sync-handoff-optimized/state` 为 `collected`，`fixture-final-state` 记录夹具退出码 1，日志将退出定位到标题传播超时。 |
| Lecun 100 小时空库 | `/tmp/khor-keeper-empty-100h.Sw5x6w69`，精确优化构建 `227223fd5`，控制 PID `3366967`，启动时钟 `11836785573`。收尾时运行约 3.00 h，最近进程组 PSS 67.29 MiB，控制 PID 和启动时钟保持。完成后比较首尾各两小时。 |
| Lecun 两组 72 小时活跃负载 | `/tmp/khor-runtime-soak.2vSdzT83/first-72h` 和 `/tmp/khor-runtime-soak.2vSdzT83/optimized-2931a8a8ac35/first-72h`。`status.json` 均为 `running`。收尾采样分别为 10.24 h / 1078.82 MiB、8.39 h / 1079.56 MiB，最近样本均在 60 秒内更新，样本运行时长不同。完整对照按相同时间窗口比较。 |

```sh
evidence=/Volumes/disk0/Khor/evidence/runtime-architecture/20261129-node-server
cat "$evidence/field-sync-handoff-optimized/state"
cat "$evidence/field-sync-handoff-optimized/fixture-final-state"
ssh -o BatchMode=yes -o ConnectTimeout=8 lecun 'd=/tmp/khor-sync-handoff-release.QgmzoGCg; cat "$d/state"; tail -n 12 "$d/khor-server.log"'
ssh -o BatchMode=yes -o ConnectTimeout=8 lecun 'd=/tmp/khor-keeper-empty-100h.Sw5x6w69; cat "$d/state"; tail -n 1 "$d/baseline/samples.jsonl"'
ssh -o BatchMode=yes -o ConnectTimeout=8 lecun 'd=/tmp/khor-runtime-soak.2vSdzT83; for f in "$d/first-72h/status.json" "$d/optimized-2931a8a8ac35/first-72h/status.json"; do cat "$f"; done'
```

Turing 与 Lecun 的墙钟相差约 9 分 40 秒，跨机器结合各自单调计时和进程启动时钟。

## 迁移完成前的验收

- 跑完本报告的 Linux 复测与长稳试验，核对实际安装版的文件 Busy 和数 GiB 匿名内存增长，以及最终候选的容量。100 小时空库与 72 小时活跃负载覆盖不同条件，需要分别验收。
- 用最终候选的正式签名安装包验证首次安装、真实 LAN 浏览器、活 PTY 与 ACP 升级回退。现有签名旧版与一次性测试信任根的试验保留作基线。
- 完成 macOS 桌面与 CLI 的实际安装包并发、关 GUI 后 Web 和 PTY 续用，以及 Windows 原生和 iOS / Android 接续。`macserver` 最近仍在 SSH banner 阶段超时。先检查可达性和原生构建队列。继续依据 [迁移规划](runtime.md) 第 5、6 节收口。
