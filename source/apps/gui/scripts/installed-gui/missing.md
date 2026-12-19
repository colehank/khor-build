# Windows 安装 H2 suite

实际入口，与既有安装/卸载、候选hash及隔离runner约束一致：

```sh
python scripts/check-installed-readings.py --suite missing \
  --package <绝对MSI路径> --source <40位候选SHA> \
  --legacy <包含rc43-khor.exe与bridge.exe的绝对目录> --output <独立证据目录>
```

legacy目录内文件名仍为`khor.exe`、`bridge.exe`，无需helper。只在GitHub-hosted Windows CI运行；根负责调度。windows.mjs生成独立`missing:true` fixture并启动真正安装窗口/CDP，随后调用`checkInstalledMissing`。没有普通浏览器或mock回退。原read/smoke/rail/reading/scroll-control/navigation/glisse分支及原门保留。

顺序为1请求级延迟、2恰一次ConnectionReset、3持续至少三次ConnectionReset、4切会话取消后放回旧请求。每场30轮，仍用原checkInstalledReadingPath的10秒真实baseline、1.5T P95、零>3T、内存/缓存/重置0/固定锚≤1px/选区/自动恢复门。某场帧门失败仍执行后续场，最终失败不变。取消场明确body替换、选区清空、方向移动；真实切到short会话后先验最后一条正文、无missing正文，再等旧lease取消、放回旧请求、完成后重复验目的正文。

每轮到实际older缺页HTTP请求出现才注入；停止真实wheel后选词/取固定锚，再释放故障。每个目标的id/binding/cursor/direction整组在**全四场**去重：重开后旧窗口原样继续，直到新实际缺页；不清产品缓存、不写内部记录或业务状态。每轮匿名盐化windowHashBytes可独立检查120个摘要均不同；盐只在内存，原cursor/id不导出。HTTP延迟门仅声称自有loopback请求级延迟，不声称物理丢包/带宽/QUIC远网。无HTTP/CDP记blocked，不通过。

missing1修正：首个HTTP可能仅为ahead prefetch，暂停它不等于普通reader已请求该页。门现在继续真实向上wheel，直到生产chat column的aria-busy=true，才固定锚与注入；不能强制调用older/替换回调。conditions.demandVerified及cases.demands保留实际busy/olderWaiting/scrollTop/loadedRows/neededInputs/iteration。持续失败另等真实older alert呈现再解除。失败case也保存cases.gate（同condition的数字计数），不会被后续场progress覆盖，便于判定失败事件/重试/恢复是否发生。只有成功的条件才有conditions，gate在失败时亦存在。

fixture与正常short/long/tools基线分离：missing专属两源为short目的会话和shape=missing的一份80MiB以上原生JSONL。生产`transcript_window::SCAN_BYTES=256KiB`、`INLINE_RECORD_BYTES=64KiB`、`EVENT_LIMIT=128`；20480个4KiB答复保证至少320个最大物理窗、每条内联，避免把巨记录恢复当固定行补页。预算为120新故障窗+初始8+预取120+取消暖读30=278窗，留42窗余量；实际到头或不能再命中仍失败，不重用旧窗凑数。约1MiB分批append，内存有界；不在本机生成大文件。manifest.missingPlan及missing.json.fixturePlan保留计算用数值。普通performance三形状仍16/384、256/72KiB、24/768；其它12格计划不变。prepare所需代码不预加载native测量适配，真实matrix检查时才导入同一performance模块，原测量函数/调用保持不变。

**可导出文件**只有根numeric白名单提取的下列数值，不得整目录上传私有result/trace/manifest/home：

- `missing.json`：schema/plannedCases/repetitions/completedCases（已结束尝试）/passedCases/passed/nativeVerified/uniqueWindows/targetProofBytes/refreshHz/fixturePlan/cases/proofEvents/failure。
- `missing-progress.json`：schema/caseCode/stageCode/iteration/completedRounds/uniqueWindows/gate/failure；每阶段写这个小文件，完整表仅场景结束写，避免大量IO混入帧采样。
- 私有读取产物名称仍为 `h2-{weak-network,single-read-failure,persistent-read-failure,switch-cancellation}-{result,trace}.json`，本入口将允许的读指标复制进missing.json，不上传私有完整文件。
- 原`native-read-metrics.json`仍由windows finally写，沿原后端数值白名单导出。这里不把raw read_diagnostics记录误当summary，也不伪造后端分段。

cases固定：caseCode/statusCode/stageCode/iteration/completedRounds/uniqueWindows/knownWindowsPassed/conditions/metrics/failure/secondaryFailure/可选reasonCode。status1运行、2原完整门通过、3失败、4blocked；reason1非HTTP、2无CDP。**完成30轮但帧门失败时status仍3**，不能以completedRounds当通过。

stage：1准备、2native及HTTP准入、3真实打开、4arm、5真实wheel找缺页、6固定选区/锚、7注入/等真实失败、8解除、9真实恢复、10真实目的会话/取消、11condition验收、12正文/原metrics门、13清理。全局failure.stageCode：1fixture契约、2native、3执行case、4汇总原门失败、5最后detach失败。首个hook错误的阶段/位置在后续停止/清理前保存，secondaryFailure只保存第二个的数字位置。

failure固定kindCode/locations（fileCode/line/column）；kind1断言、2timeout、3abort、4其它。fileCode 1missing、2history-window-fault、3reading-performance、4reading-metrics、5reading-matrix、6glisse-windows-native；不保留路径、错误正文、URL、ID或stack原文。proofEvents将既有native固定stage/kind转ordinal，保留ok/exitCode/signalCode/timedOut/stdinFailed/stdoutBytes/stderrBytes/durationMs/categoryCode/hresult/checkCode，均数字/布尔/null；targetProofBytes来自真实OS/进程/target/profile证明，原强度保留。

conditions继承observedRequests/failedRequests/delayedRequests/minDelayMs/successfulResponses/cancelledRequests/cancelCommands/pendingRequests/latched/failureCode/gateCode，增加newWindow/uniqueWindowOrdinal/windowHashBytes/knownWindowsPassed（只增加固定layer枚举）。progress.gate同组计数，不含私有窗口。metrics固定baselineFrameMs/frames(n,p50,p95,max)/gapsOver3T/durationMs及rounds/facts；rounds含iteration/durationMs/gapsOver3T/readingInputs/scrollEvents/resets/transportFailures/httpHistoryContentLengthBytes/mergedEncodedBytes/jsonCodeUnits/frames/cache(hits,misses,evictions,observed,maxBytes,maxKeys)。facts含iteration/anchorPresent/anchorDelta/fixedDimensions/selectionPreserved/selectionCurrentEmpty/bodyClears/manualRetries/misplacedReadControls/loadedRows。字段缺失/未测保持缺失或null，不补0。

轻量回归已加入history-reader：check-history-window-fault + check-installed-missing。验证正常计划不变、H2字节/窗预算、真实生成记录内联、旧cursor不计新轮、匿名摘要去重、脱敏失败位置和数字指标；移除旧cursor跳过逻辑先红，恢复后绿。没有本机浏览器/编译/大资料准备/Windows安装运行声明，根需实际调度suite。
