# 运行架构内存调查

2026-11-30。完整预算与完成条件仍以 [运行架构计划](runtime.md) 为准；当前提交和原运行状态见 [交接](runtime-handoff.md)。这是一条已复现的滞留路径，尚未完成最终候选的同负载长稳验收。

## 原长稳只读采样

两组原 72 小时负载的主节点匿名页约 706.2 / 712.3 MiB，主 heap 各约 1.59 MiB，其余主要分散在多个匿名映射。单个大映射约 48 MiB 虚拟 / 24–26 MiB 匿名驻留。优化组的事件登记、会话等待者、目录及终端 / 聊天租约均已归零；这只能排除相应活计数持续增长，不能据此证明全部内存已释放。没有暂停、注入或修改这两组原任务。

证据目录统一为 `/Volumes/disk0/Khor/evidence/runtime-architecture/20261129-node-server/full-plan-20261129`。`collect-live-soak-memory.py` 用实际 startTicks、可执行文件及 namespace PID 对应八个自有节点，封存原始 smaps / status / stat。`live-soak-memory-20261130.tar.gz` SHA-256 `b574ffa34772c952abca896d05af4c1f0e4be18227871244e53ebc3f5eda9e0b`。Lecun 墙钟有约九分四十秒偏差，原时间戳保持不改，比较使用 monotonic / startTicks。

## 实际 HTTP 文本读取复现

沿用原优化 CLI `2931a8a8ac35b8273a60f6a8ec23f11eb3b13f08`，逐字节核对原三件产物和原长稳 CLI 摘要。在各自新的 HOME / runtime、PID 与纯回环网络命名空间，真实节点完成 80 次 `/api/read_text`，每次读取 12 MiB 文本并校验实际回复；等待结束后记录进程和 glibc 2.31 allocator XML。相同的小型采样库仅在这两份新夹具内为实际 khor-server 加一条 256 KiB 栈的观察线程。原长稳和产品默认值均未改。

| 临时控制 | 结束 PSS / 匿名页 | 80 次读取中位数 / p95 | allocator 观察 |
| --- | --- | --- | --- |
| 默认分配器 | 355.83 / 320.40 MiB | 75.25 / 96.00 ms | 94 个 heap，arena system current 640704512 B，fast + rest 空闲约 638456479 B |
| 仅设 `MALLOC_MMAP_THRESHOLD_=8388608` | 60.03 / 24.56 MiB | 107.93 / 117.56 ms | 同为 94 个 heap，arena system current 19443712 B；大块滞留明显降低，但有延迟代价 |

初次只因 manifest 的相对目录用错而在编译之前退出，未执行任何控制，原 `/tmp/khor-allocator-read-text.cx6G2CO0` 保留。修正后的 `/tmp/khor-allocator-read-text-v2.ZVEFzbY6` 完成。`allocator-read-text-controls-terminal.tar.gz` 共 54 文件，SHA-256 `747308491506e65d09c2f31187d89ed1778f0887a0bfa086462cb98efff39395`，逐请求和 XML 摘要在 `allocator-read-text-controls-summary.json`。它证明这条请求路径可以留下大量已空闲的 arena 空间，不等于所有现场 GiB 增长都已归因。

## 空闲回收负控制

另一份新夹具 `/tmp/khor-allocator-idle-trim.dmeqMvnY` 使用同一实际旧优化节点。两轮各 80 次实际读取全部完成后，父进程通过自有私有 marker 请求采样线程调用一次 `malloc_trim(0)`，等待实际确认，核对仍是同一 PID / birth，再执行下一轮。调用分别耗时 438 / 338 微秒，均返回 1，PSS 只减少 1028 / 84 KiB；没有回收主要数百 MiB 驻留。因此不能按返回值成功增加一个定期 trim 循环并称问题已解决。

原始 35 文件 `allocator-idle-trim-terminal.tar.gz` SHA-256 `9ac25e02cacde8af665439e5387b065dc3b480ff58faeabe8cf1e3e2bb7eda45`，摘要 `allocator-idle-trim-summary.json`。glibc 2.31 的 [malloc 实现](https://github.com/bminor/glibc/blob/glibc-2.31/malloc/malloc.c#L4351) 会在 trim 时遍历空闲 bin，而结尾的 systrim 仅用于主 arena；[动态阈值更新](https://github.com/bminor/glibc/blob/glibc-2.31/malloc/malloc.c#L2821) 也会改变自动 trim 的条件。与当前结果一致的解释是工作线程 arena 的大块保留；具体 arena / top 分布仍是推断，不能把 XML 的空闲量直接当成该调用可归还的驻留量。

## 最小源码候选与真实门

当前 Web 四类配额为终端 4、交互 4、文档 1、上传 2，但共享同一组 11 个实际工作线程。文档只有一个席位仍能在不同工作线程中反复分配大型回复。`96dcce854f196019b918a2bf2f94ac27f5f984d9` 将实际工作队列随各类配额分别持有，保持总线程数 11、原等待 / 超时、JSON / HTTP 回复和许可随实际回包持有的规则，回收视图仍使用交互配额。不改全局分配器，也不改持久性约定。该候选尚未通过本轮实际控制。

测试先于实现冻结：`692c8f6e1` 增加手工门，`bd38a83e70bef64d2a747db52f11f4955aed7448` 固定为同一个 Arc<Node>。其原设计为独立自有子进程服务 HTTP、父进程发请求和采样，避免把客户端解码内存算进节点；全部内容核对、一次预热 + 80 次读取、32 MiB 阈值及 owner 核对均保持。但初版网络检查与服务准备确有错误，未完成任何成功的大文本回复，实际修正和首次有效对照见下一节。helper 单独忽略，不作为父门。

原 Lecun 控制器 `/tmp/khor-memory-lane-controls.TQSJagJR` 等既有优化控制释放全局锁，核对默认源码槽的完整 171 归档；原定红 bd38 / 绿 96。单 Cargo job、完整归档与 catalog 六项符号校验及独立测试镜像均保留。该初版实际只到网络准备检查就失败；红灯仍必须命中原内存断言且 HTTP 子进程正常退出，编译或准备失败不算复现，只有绿门过后才执行 Web lib / face 回归。`run-memory-lane-controls.sh`、`memory-lane-*-source.tar.gz`、两份 slot patch、`memory-lane-source-identities.json` 和 inputs 摘要保留精确复现入口。

待此门结束，再用最终开发组件和相同 12 MiB 实际常驻入口复测峰值、回落、延迟及慢读 / 取消，随后执行计划要求的完整候选容量、72 / 100 小时和现场四天窗口。原长稳继续运行；本轮控制不替代这些窗口。

## 2026-11-30 09:35 接续：夹具纠正后的实际失败

原 `/tmp/khor-memory-lane-controls.TQSJagJR` 在任何 HTTP 请求之前失败：私有网络确实只有 lo，但继承的 `/sys/class/net` 仍列宿主接口。`803b8e353` 以 `/proc/net/dev` 检查实际命名空间，候选和对照相同。后继 `/tmp/khor-memory-lane-controls-procfs.jwq3ZC8L` 的第一读又得到 HTTP 400。独立同一冻结 helper 返回“连接其他机器的终端需要 serve 正在运行”，确认创建 Node 和 Web 监听不足以建立文件读取依赖的 resident endpoint。`b79d58e58` 补齐真实 `serve_with`、启动回调及 EOF 后 shutdown / join。两次准备失败及其前置失败的下游原目录和证据保留；均不能算作原内存问题的红灯。

修正夹具的独立红为 `73e0477e6a4919075083d7d5456bb93a920ac14b`，绿为 `e731860b390197d85f77f90ec5319a73c7ab4a22`。它们只有 Web 分车道生产差异，未混入库存快照改动。`/tmp/khor-memory-real-serving.wCEuBrbV` 两侧各完成 81 次全部内容核对、PID / birth / inode 证明及正常服务关闭和子进程回收。原即时采样下：

| 相同门 | 预热后 / 最后请求后 PSS KiB | 增长 KiB | 80 次中位数 / p95 ms | 原 32 MiB |
| --- | --- | --- | --- | --- |
| 原共享 11 工作线程 | 139236 / 342456 | 203220 | 1096.5 / 1143 | 失败 |
| 原数量的分车道工作线程 | 138575 / 181609 | 43034 | 1071 / 1124 | 失败 |

两侧都实际命中同一内存断言，后继默认线程完整节点控制 exit 78、没有执行负载；全 Web lib / face 也因前置未过未执行。候选显著减少这一路径的驻留，但还不是通过。29 文件 `memory-real-serving-terminal.tar.gz` SHA-256 `63985d8abc2b337971a1f68b8ad4bd88de0f7e41b699aee0c57147cd545f751b`；`memory-real-serving-observed-proof.json` 保存全样本，所有输入为 `memory-real-serving-input-*`。`memory-http-fixture-diagnosis.json` 另记准备错误和独立探针。

新 `/tmp/khor-memory-response-quiescence.HoDmYCa2` 只诊断取样时机：相同冻结红 / 绿 helper、新 HOME 与命名空间、默认 allocator / 栈，在同样预热一次和 80 次实际读取前后各采 10 s 静默窗口，全部内容和正常退出仍检查。`run-memory-response-quiescence.{py,sh}` 保存入口。该任务不覆盖原门、不会把预算改大，也不能代替完整默认线程节点、优化包及最终长稳。需以实际静默数据判断剩余驻留，再做最小产品修复。

独立实际完整节点诊断已排队 `/tmp/khor-memory-full-resident-diagnostic.CGpNdUV6`（PID 243950 / startTicks 11842185569），与优化编译共用串行锁和单 Cargo job。它明确允许前述两侧真实内存门以失败终止，但必须先核对两侧全部请求、normalChildExit、相同 PID / birth 和完整源码；未把失败改成通过。来源仍为 e731 的 Web 分车道候选，默认线程完整 Node 与冻结 171 对照、相同 f6 CLI / 宿主载体，核验 `/proc/PID/exe` 摘要并保持 32 MiB；脚本 `memory-full-resident-diagnostic-input-run.sh` 及 `-input-*` 保存精确入口。其 source slot 与 f8 优化编译分开，不能并发改写。

### 静默诊断已结束

同一冻结 helper 的独立诊断最终完成，红 / 绿各 81 次完整请求，均正常关闭。采用两侧相同的预热后 10 s 样本与最后回复后 10 s 样本，PSS 增长分别 174972 / 41859 KiB；绿仍超过 32 MiB。最后回复的立即样本到 10 s 静默样本，红 / 绿 PSS 为 +4 / +3 KiB，未观察到延迟回收。不能将剩余驻留只解释为响应还没结束就取样，也不据此调整原门。

12 文件 `memory-response-quiescence-terminal.tar.gz` SHA-256 `7307604d0f647ec507a872856ae57ceb09e84eb217ce8a42c70f71c2f3bf0f7a`，`memory-response-quiescence-summary.json` 关联冻结镜像、PID / birth、全部样本及两个基线。Python 父端还执行全字符检查，延迟不能和原 Rust 父门拼成产品性能比较。

单独启动原未执行的既有 Web 回归 `/tmp/khor-memory-web-regressions.MW6IYeki`（PID 245253 / startTicks 11842194692），核对同一 e731 的冻结 `khor_web` / `face` SHA 后在独立命名空间执行，无新编译。`run-memory-web-regressions.sh` 保存命令；目前仍在执行，不声称通过，也不改变原内存失败。后续先收取同一任务与完整默认线程 Node 的诊断，再沿实际剩余分配 / 保留路径做最小修复。不能通过增加预热次数、调大阈值或默认 allocator 参数来消掉当前失败。
