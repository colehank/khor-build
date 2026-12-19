# 同 WebView 低开销归因

`renderer-cost.mjs` 是独立诊断模块，不改安装版、根的 windows/scroll-control 驱动或原帧门。不启用 Trace/Network，不读业务正文、URL、token、路径或其他进程信息。只接受所属已核实的 CDP session、原有 native verifier 和隔离 home 身份；不能传普通 Chromium page 冒充安装版。

```js
import {writeFile} from 'node:fs/promises';
import {sampleRendererCost,rendererReadingExercise} from './renderer-cost.mjs';

await sampleRendererCost(page,{
  session,                              // 当前 WebView 的既有 CDP session
  verifyNativeTarget: verifier.verify,   // 现有 OS/进程/target 证明，保持绑定
  build, isolatedHomeId,
  seconds:5,
  checkpoint:true,                      // 可选；须先打开独占合成历史
  exercise:rendererReadingExercise,      // 可省略，只测 idle
  resources,                            // 可选；仅本次自有进程的匿名计数
  onRecord:value=>writeFile(out+'/renderer-cost.json',JSON.stringify(value)),
});
```

先用根原来的打开/定位流程，将足够长、已加载的合成会话定位到两侧至少180px余量的中间位置；不要额外注入成功标志或改内容/样式。`rendererReadingExercise` 送同一 page 的真实 wheel，六次±50px，验证向下至少100px及回原锚≤1px。这里仍须保留根原生输入证明；CDP input完成本身不是HID证明。也可传根自己的真实导航/阅读 exercise，必须遵守 AbortSignal；每个 active 段最多30秒。它不代替≥30轮的安装验收。

原采样和 reading checkpoint 必须先停止。默认6×5秒idle；加 checkpoint 为7×5秒。每个 mode 后若传 exercise，则另测该真实动作段。每段仅边界读取 CDP 计数、页面时钟与可选自有CPU；只有 mode4/5 按原 sampler 的1Hz频率导出。无跨页跳转，前后 native proof 及 timeOrigin 必须一致。mode间不停产品轮询、不改动画/玻璃、不拦网络。完整观察与正文checkpoint观察可单独归因。

phaseCode：1完全off-before，2只装最小RAF-before，3生产完整observe（仅边界导出），4生产observe+原1Hz export，5可选mode4+真实readingCheckpoint，6最小RAF-after，7完全off-after。segmentCode：1idle，2真实exercise。off无RAF，`framesObserved:false` 与n0明确表示未测帧，不能当0卡顿。mode2/6只有RAF和有界数字数组，未装Mutation/Resize/输入观察。mode3/4/5保持当前生产采样全部观察。默认5秒是归因窗口，原1.5T/3T/2T与30轮门完全不变。

导出仅 `renderer-cost.json`：schema/diagnosticOnly/completed/nativeVerified/failure/records。固定字段：

- failure：stageCode/phaseCode/segmentCode/kindCode；stage1初始化，2目标证明，3窗口前计数，4真实等待/输入，5窗口后计数/数字汇总，6重验/写证据，7停止，8结束重验；kind1断言、2其他拒绝、3真实超时。不输出错误文本/堆栈或原生proof内容，原始异常仍抛给根驱动，不把失败变成通过。
- records：phaseCode/segmentCode/durationMs/rendererElapsedMs/framesObserved/frames/stages/counters/resourceBefore/resourceAfter/cpuPercentOfCore/collections。frames固定n/p50/p95/max；stages固定stageCode/count/durationMs/maxMs。
- stageCode：0其他，1frame，2longtask，3history.viewport，4history.project，5page.parse，6page.merge，7page.transport，8sessions.read，9sessions.commit，10control.resize，11control.mount，12control.unmount，13lens.position，14reading.scroll，15reading.wheel。不会输出未知stage原文。
- counters固定before/after/delta/readMs；只保留 Timestamp、TaskDuration、ScriptDuration、LayoutDuration、RecalcStyleDuration、DevToolsCommandDuration、TaskOtherDuration、V8CompileDuration、ThreadTime、ProcessTime、LayoutCount、RecalcStyleCount、JSHeapUsedSize、JSHeapTotalSize、Nodes、Documents、Frames、JSEventListeners。CDP duration单位**秒**，renderer/readMs是毫秒。缺字段就是不支持，不填0。heap/节点等gauge允许下降，累计计数倒退则拒绝。
- resource仅允许 guiCpuSeconds/treeCpuSeconds/rssBytes/treeRssBytes/workingSetBytes/privateBytes。缺hook为null，不伪造CPU/RSS。CPU百分比为增量CPU秒/实际Node窗口秒×100；同一核100%。CDP TaskDuration不是机器CPU，不得等同tree CPU。

判读时先比较两侧off/RAF，识别预热/后台变化；若不稳定就不作观察开销定论。RAF→observe比较监听/前端各阶段成本；observe→export比较CDP每秒搬运；export→checkpoint比较正文观察。ScriptDuration不能等同全部TaskDuration，合成/raster不在这些CDP duration中；这些计数只能定位已暴露的脚本/样式/布局成本。帧仍来自真实RAF，实际合成视频保持另一份证据。任何一段缺证明、超时、溢出或原锚失败都会失败，无性能通过字段。

轻量回归：`node scripts/check-renderer-cost.mjs`（在apps/gui目录）。它只检数字allowlist、累计/gauge、完整窗口过滤、固定stage、真实短deadline，不是假原生成功测试。需根在同一MSI安装会话调用上述模块，才能取得实际归因。
