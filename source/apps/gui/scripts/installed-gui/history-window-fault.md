# Windows H2：真实缺页请求故障

新增独立 `history-window-fault.mjs`，不接windows.mjs或Quality。源码已核对：Windows `src-tauri/src/window_transport.rs` 注入冻结的认证loopback HTTP transport，`src/api.ts` 优先用它发实际 fetch。专用CDP session只在该端口的精确 `/history_page` request-stage暂停；不使用 page.route（不改全局HTTP cache），不fulfill响应、不改fetch/IPC/时钟/产品回调。成功体始终来自原backend。

运行前须已有根的native target证明、真实窗口、独立manifest及>16MiB已迁移合成长源。安装函数正式核对隔离homeId，只取manifest中long/codex/legacy source。无window HTTP返回blocked code1、无CDP返回blocked code2；不能用普通浏览器或Tauri mock冒充Windows通过。实机HTTP/CDP拦截能力尚待根第一次运行确认；若实际不支持，应另走自有隔离HTTP bridge浏览器对照，不能把这里的受控协议测试当安装证据。

```js
import {openRow} from './reading-matrix.mjs';
import {checkInstalledMissingOlder,checkInstalledMissingCancellation} from './history-window-fault.mjs';
const source=manifest.sources.find(s=>s.shape==='long');
const settle=async page=>page.evaluate(()=>new Promise(resolve=>
  requestAnimationFrame(()=>requestAnimationFrame(resolve))));
for(const kind of ['weak-network','single-read-failure','persistent-read-failure']){
  const result=await checkInstalledMissingOlder(page,{
    build,manifest,out,verifyNativeTarget:verifier.verify,kind,
    open:async(page,{iteration})=>{if(iteration===0)await openRow(page,source,source.legacyId);},
    settle,diagnostics,delayMs:750,
  });
  // blocked必须记未测，不得作为pass。
}
```

每种保持既有checkInstalledReadingPath：30轮、10秒真实baseline、原帧/内存/重置/锚点/选区/局部边界门。原1.5T/3T/2T门不变。每轮用户真实向上wheel，到**实际缺页HTTP请求**出现才停止；只锁首个非空cursor+binding及其重试，尾部live/其它cursor/其它fixture/auth不匹配请求直接原样继续。先暂停首请求，让真实输入结束后选中文字并重取固定锚，再注入故障：因此≤1px指等待/补页期间的锚，不是把用户有意滚动误判为漂移。

- weak-network：在浏览器到自有loopback的HTTP请求边界真实延迟≥750ms，再continue原请求，记录实际wall delay及真实200加载完成。condition兼容既有`layer:'link-throttle'`，`gateCode:1`明确是**CDP HTTP请求延迟门**；不声称带宽、TCP丢包、QUIC/物理远网已经验收。
- single：恰一次 `ConnectionReset`，且必须观察Network.loadingFailed；之后同cursor自动重读须真实200完成。单有failRequest ACK不算失败证据。
- persistent：同一cursor真实失败≥3次；loaded正文/选区/锚仍保持，须出现局部missing-side错误，关闭故障后自动恢复，不点击retry。不通过泛化重试隐藏首错。
- 任一故障从未命中、没有失败事件/真实恢复、前端不自动重读、正文丢失、选区/锚错、超时都失败。baseline已包含CDP门的正常pass-through成本；不降低帧门抵消探针负载。

取消入口：

```js
await checkInstalledMissingCancellation(page,{
  build,manifest,out,verifyNativeTarget:verifier.verify,diagnostics,
  open:page=>openRow(page,source,source.legacyId),
  depart,                // 真实UI切到另一个manifest合成会话
  verifyDestination,     // 严格验新会话/正文，不得只验导航高亮
  settle,
});
```

它也是30轮。旧缺页请求保持暂停，真实切换后，必须观察同id/binding/**确切旧requestKey**的history_cancel，或该HTTP真正取消；此后才continue旧请求，让真实backend拒绝/完成。旧结果到达后再验新正文，选择清空，正文替换与方向移动明确声明；禁止旧源内容污染目的会话。`verifyDestination`由根复用现成真实正文/路由断言，须在首次切换与旧请求完成后均验证。这里不新增目的会话或内部存储，不向活动vendor写数据。

所有窗口固定为older方向，实际wheel向上。低阶install API可指定newer，但必须提供来自真实读取的精确cursor，防止误伤live poll；**未交付newer缺页的具体UI驱动，不宣称双向缺页全覆盖**。每次跑完整长源到头而无法再命中时应失败/重备新fixture，不刷新伪造缺页或清产品缓存绕过。

证据沿用原 `h2-<kind>-{result,trace}.json` 私有目录，root仍按既有数值白名单导出，不整目录上传。condition只增加固定数字：observedRequests/failedRequests/delayedRequests/minDelayMs/successfulResponses/cancelledRequests/cancelCommands/pendingRequests/latched/failureCode/gateCode，以及固定layer枚举。无token/id/binding/cursor/lease/URL/正文/私有错误导出。gate/controller含必要私有匹配材料，**不得JSON.stringify gate、manifest或transport**。数字condition的failureCode2=CDP边界错误，3=缺networkID/超过128在途，4=首请求15秒无人接管；每个CDP命令也限15秒，关闭总会尝试继续自有暂停请求、关Fetch并detach自身session，主失败不被清理错误覆盖。

轻量红绿：`node scripts/check-history-window-fault.mjs`（apps/gui cwd）；覆盖不同fixture/auth/cursor/direction透传、锁窗、观察真实失败事件才计数、真实短timer延迟、lease取消、原样成功继续、无fulfill/cache/network-emulation、释放与清理。去掉fixture guard的变异版本已先红，恢复后绿。这些是受控协议回归，不是安装/弱网通过。根仍需同一MSI真实调度四场景并保存每场结果。
