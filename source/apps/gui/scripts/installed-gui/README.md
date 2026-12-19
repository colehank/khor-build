# rc.44 安装版真实交互验收

本模块不启动应用、不注入假页面、不改写 fetch、不种 Khor 内部存储。CI/原生入口先在隔离配置启动已经安装的候选并连接 WebView2/WKWebView，再把其 Playwright page 传入。禁止对日常应用实例调用。

    import {checkInstalledControl,checkInstalledTurnRail} from './installed-gui/performance.mjs';
    const build={sha:candidateSha,version:installedVersion,installer:artifactSha256,
      platform:'windows',width:1200,refreshHz:60};
    await checkInstalledControl(page,{out:evidence,build,name:'wide-main',
      selector:'[data-landing-strip]'});
    // 窄屏使用实际原生窗口调整入口后再执行，不把viewport仿真当安装版。
    await checkInstalledControl(page,{out:evidence,build:{...build,width:390},name:'narrow-main',
      selector:'[data-float-nav]'});
    await checkInstalledControl(page,{out:evidence,build,name:'import-arrange',
      prepare:openImportViaUi,selector:'[data-import-header] [data-segmented]'});

每条路径默认30次常规真实点击、8次连续点按及拖离取消，先空载10秒取得T。额外 guard(page,{control,buttons,selected}) 回调在当前真实设置编辑器制造未保存项，点另页、拒绝、确认、返回，必须断言拒绝后选中未变和最后路由正确。不提供guard时结果明确guard=false，不能计为拦截通过。其他分段入口（工作区文件/历史、新建类型、终端键盘等）同函数逐项调用，prepare只允许操作真实UI。

输出每路径匿名trace与metrics。门：动画帧P95≤1.5T、无>3T空档、反馈回调P95≤2T。RAF/SDK inline位置仅是回调/写入证据，另录探针关闭的视频判断真正合成、玻璃外观与可见回弹，不能由这些数值单独放行。

    await checkInstalledTurnRail(page,{
      out:evidence,build,name:'dsh-legacy-readonly',
      open:openIsolatedLegacyDshRowViaUi,
      switchAwayAndBack:roundtripRealSessionTabs,
      append:appendSyntheticDshFrameAndVerifyExactlyOnceWithoutMidpointJump,
      replace:replaceSameLengthSyntheticRecordAndVerifyRealReset,
      truncate:truncateSyntheticHistoryAndVerifyReset,
    });

S4每个case在末尾/中段各静置2分钟。中段通过正式全历史滚动条跳转35–65%再真实滚轮阅读，数据需至少超过两倍缓存预算。每5秒采集匿名环与正文锚点/回合条状态；未变时要求零reset、同一rail根、无刻度重建/高亮漂移、锚点≤1px。之后真实悬停、收藏、跳转和切标签。append/replace/truncate回调只可触碰调用者预建的隔离原生/ACP来源，并返回 passed:true 及数值证据；缺任何回调直接拒绝执行，不把未测伪装通过。

Windows安装矩阵：DSH、Codex、Claude Code、独立ACP × 旧只读导入、临时预览、可写三种表面。不能保存只读的新接口应用rc.43隔离升级数据做旧记录场景。各case记录源数据来源、传输（Tauri直调/HTTP桥/跨设备）、候选SHA与安装包散列、原生窗口尺寸/刷新率。iPhone真机待TestFlight，不以该模块的桌面结果替代。

前置：生产 window.__khorPerformance（f08cd5417+9cf073327），保存的匿名数值trace也可用 node scripts/report-read-performance.mjs TRACE.json 复查。4096环由runner每≤10次点击或5秒分批收取，产品内存预算保持不变。

`reading-matrix.mjs` 提供可重复的两步入口（路径均为绝对路径）：

```js
import {prepareInstalledReading,checkInstalledReadingMatrix} from './installed-gui/reading-matrix.mjs';
const {env,manifest}=await prepareInstalledReading({
  isolation:{root:emptyRoot,home:isolatedHome,store:isolatedStore,workspace:isolatedWorkspace},
  cli:candidateCli,legacyCli:rc43Cli,legacyBridge:rc43Bridge,
  node:absoluteNode,python:absolutePython,out:evidence,
});
// 此时旧bridge已关闭。原生runner以env启动安装的候选，并连接其真实WebView。
const result=await checkInstalledReadingMatrix(page,{isolation:manifest.isolation,manifest,out:evidence,build});
if(!result.passed)throw Error('reading matrix has failed or blocked cells');
```

prepare 要求新建的空 root，home/store/workspace 均在其内，不覆盖已有fixture。先准备12条纯合成来源（四家×legacy/preview/write），默认每条256轮、正文约18 MiB，超两倍共享页缓存预算；DSH为标准zstd原始块多帧，压缩比不代表真实上游压缩性能。独立ACP有真实stdio读协议、持久原始记录和cursor代际，不执行会话。Codex为持真实flock/LockFileEx的自建App Server，虚构账户且无凭据/网络模型；仅该矩阵显式允许受控聊天响应。CLI注册自建ACP，rc43 bridge通过旧Observe接口准备四条历史只读记录；没有直接种Khor内部数据。旧版/当前使用同一固定 `KHOR_NAME=rc44-reading-isolated` 和同一隔离store，不能为升级分配新machine名。不同物理fixture host使用独立root/name。

完整UI矩阵需要同时传rc43 CLI与bridge；准备后manifest记录隔离home ID，check先比对实际App身份，身份不匹配即拒绝刷新/接管。不得把env合并进日常应用环境，也不得对日常实例调用。Windows CLI/bridge必须是真正exe，node/python为绝对可执行路径；runner负责安装、启动和原生窗口尺寸。prepare不自动下载包、不触发CI。

每格通过原生UI打开旧记录/临时预览/可写导入，使用真实tab往返。legacy/preview与拒绝接管的write格会修改各自独占的合成vendor文件：增量追加、等长替换、截断，检查正文尾部恰一次、阅读中段锚点与真实history.reset。非eligible格同时要求UI不可选、Apply有明确业务拒绝、catalog仍无existing_id且会话列表不变，网络失败不计拒绝通过。

Codex成功接管后数据源是Khor Journal：追加经实际聊天UI → chat_say → 隔离native owner响应，再验Journal呈现；原生文件的替换/截断记 `not-applicable`，格状态为 `passed-with-exclusions`，不会改有活动写者的vendor或Khor内部存储来造reset。Claude与独立ACP目前缺可证明排他，按只读及拒绝接管验。DSH若候选实际证明可写但本fixture未实现安全运行，则该格失败，不能自动放行。

每格输出Turn Rail末尾/中段匿名trace、稳定性与源变化结果，失败另存截图；总表 `reading-matrix-results.json` 保留passed/failed/blocked及排除项。12格约48分钟静置，加真实交互与准备时间；请为远程安装作业留足时间。轻量来源/协议检查：`node scripts/check-installed-reading-fixture.mjs`（macOS/Linux不启动Khor；Windows仅做参数契约，其余在真实exe准备阶段验），另运行 `node scripts/check-import-writable-fixture.mjs` 验原生锁冲突/释放。它们不能替代安装验收。

H1–H4 的30轮入口是 `reading-performance.mjs`：

```js
import {checkInstalledReadingPath,scrollLoadedRoundtrip} from './installed-gui/reading-performance.mjs';
await checkInstalledReadingPath(page,{
  out,build,isolatedHomeId:manifest.homeId,name:'long-revisit',kind:'tab-return',
  repetitions:30,open:openKnownHistoryViaRealUi,settle:waitForActualReadingReady,
  exercise:async(page,context)=>{await roundtripRealTabs(page);await scrollLoadedRoundtrip(page);},
  expectCacheHits:true,memory:readActualNativeProcessMemory,
  diagnostics:readActualAnonymousBackendSummary,
});
```

open/exercise/settle由原生runner提供真实UI触发，不置换fetch/IPC。入口先核对真实/devices身份，错误profile拒绝运行；每轮记录首屏就绪、真实wheel/key/pointer后的帧、锚点、选区、缺页侧控件、缓存命中/逐出/当前占用、transport/parse/merge/project阶段及内存。使用固定尺寸的已测量正文时默认锚点≤1px；明确滚动/换身份的场景传anchorPolicy:'movement'，合法更换正文传bodyPolicy:'replace'及selectionPolicy:'clear'，不能把新会话当原锚点通过。requireSelection:true会实际双击可见文本；未选择时不能声称选区保留。

自动每秒排空生产4096环，长时间故障不会丢前段。先10s实际空载T；已加载阅读帧P95≤1.5T、无>3T空档，缺页等待/首次打开另列。cache.size记录实际共享预算，不超过8MiB/128键。`page.merge.bytes`是逻辑编码字节；HTTP `page.parse.history`仅区分静态history_*命令，bytes为可用Content-Length，count为UTF-16代码单元。Tauri IPC序列化字节不由此推算，不能把JSON.stringify测量开销混入产品或把代码单元冒充wire bytes。backend匿名summary仅保存stage与数值字段，dsh_prefix_scan bytes/耗时可关联。Chromium支持时记JS heap；WKWebView无该API时标unsupported，必须由memory hook提供RSS/workingSet/private字节以完成内存验收，不伪造零值。

readingCheckpoint/readingFacts以顶层VirtualRows的data-history-entry来源身份为锚，普通消息与大记录共用；不会因大记录没有内层data-history-key就误判正文消失。排除spacer、一像素未测占位及composer遮住的候选，坐标相对真实阅读viewport；原entry不见就明确anchorPresent=false，不改认另一行。观察器只遍历有界虚拟行直接子节点，不在每个内容mutation测量/扫描整份大记录。requireSelection仍用真实double click；定位改为浏览器caret采样可见点和单字符Range，避免遍历多MB记录的每一文本行。它验证来源行几何，段内特定文本语义仍由调用者已知合成marker/verify hook验，不导出正文或entry。轻量 `node scripts/check-installed-reading-anchor.mjs` 覆盖大记录、占位/composer排除、viewport坐标与missing anchor拒绝，不代表原生通过。

`kind`为weak-network/single-read-failure/persistent-read-failure/index-wait/tools-three-failures时，必须传condition.enter/leave/applied；缺失明确blocked。applied返回真实控制器计数：observedRequests、failedRequests或delayedRequests/minDelayMs/pendingResponses。弱网layer必须是http-proxy/quic-netem/link-throttle；provider自行延迟不能冒充网络节流。source替身只能控制独占合成来源，不能修改Khor内部存储。单次故障必须实际恰一失败，持续故障至少三次；持续错误还检查真实缺页侧控件。automaticRecovery:true要求未点击retry。root负责网络/安装编排，B只采事实与断言。

`message-facts.mjs` 提供 installedToolFacts(page,{knownToolIds,knownNames})、compareToolSurfaces(records)、verifyInstalledMessageSemantics(page,{answers,publicSummaries,quotedUser,forbiddenOutsideUser,genericActivitiesAtLeast})。只允许独立合成fixture的已知ID/标记；不导出任意消息文本。工具跨宿主/远端对照必须同fixtureDigest与同已加载range，比较count/partial/latest/status/order。消息助手真实展开公开摘要，确认partial/final仍可见、通用活动分类、用户引用保留、非用户区域无原始/内部标记、无空标题。将它们作为verify hook用于对应App Server/外部ACP/原生回放30轮，不能用一个来源的通过替代其他来源。

轻量数值约减测试：`node scripts/check-installed-reading-metrics.mjs`。它只验证统计、等待区分、预算门与脱敏字段，不是原生验收。

S5 三组对照由 `glisse-comparison.mjs` 提供。仅在指定构建机显式调用 `buildGlisseSurfaces({guiRoot,appCss,assetRoot,out,geometry:{tabWidth,segmentedWidth,itemCount,segmentCount},theme,coarse,refraction:'off'})`：读取已构建候选CSS，校验Glisse1.0.2锁版本，记录SDK源/锁/CSS散列，离线复制CSS引用资产，生成sdk.html、styled-empty.html和observer-sampler.js。out必须是新的空目录。只bundle独立fixture/观察器，不调用Cargo/Vite/npm安装；开发机不执行该函数。

原生runner负责先确认实际安装进程和其WebView target，再在同一个target依次加载SDK独立页、Khor样式空页、完整App。不得用Chromium/WebKit普通浏览器窗口冒充WebView2/WKWebView。`sampleGlisseSurface(page,{out,build,name,caseName,controlKind:'tab-bar'|'segmented',group:'sdk'|'styled-empty'|'application',selector,manifest,repetitions:30,exercise,verifyNativeTarget,observerScript})` 只负责采样，exercise由根已有导航/分段触发器实现真实点击/键盘，并断言选中、路由、取消/守卫/返回。verifyNativeTarget必须检查原生启动器的真实连接/进程，返回稳定runtime与targetProof；不能靠给DOM写一个native标记通过。SDK/空页由生成HTML自带精确源观察器；rc43完整App若没有生产探针，可加载散列校验过的observer-sampler.js，只观察实际输入/DOM属性/RAF/SDK位置，不修改旧控制逻辑或时钟。

每组先10s真实空载T，再至少30轮，逐轮1200ms收完整spring。输出surface/trace JSON含实际尺寸/主题/coarse/reduced-motion/refraction、原生target证明、首次/重复动作、选中提交/DOM提交、帧/首次反馈、位置轨迹/回退、重挂载/resize。selection.dom是对实际aria-selected/data-selected/data-on变更的观测，不能与React layout hook的时点混称；原始trace保留两者。键盘与pointer均计入反馈。连续点按、拖离取消、拦截和返回仍用根的触发/断言，常规30轮与这些特殊操作分开记录。

`compareGlisseSurfaces([sdk,styledEmpty,application])` 要求三个组齐全、同candidate/installer/native target/窗口/DPR/主题/刷新率/SDK源与CSS；空采样拒绝数值通过。三组共享SDK独立组实测空载T，不能让完整App自身慢空载抬高门槛。passedNumeric只表示帧P95≤1.5T、无>3T空档和首次反馈P95≤2T，仍要看位置回退/resize/unmount轨迹并用探针关闭的原生录屏确认玻璃、真实合成和可见回弹。macOS若完整App实际走native-navigation，或某组走disabled RadioGroup，明确标不同实现，不冒充Glisse spring同实现通过。reduced-motion单列。rc43在同设备另跑完整三组，不能把rc43本身当成其中一组。

轻量验证 `node scripts/check-glisse-comparison-metrics.mjs` 只检验对照配对和统计拒绝规则，没有build fixture或运行原生页面。

Windows 安装作业可直接调用 `glisse-driver.mjs`，不用再提供 exercise/verifyNativeTarget：

```js
import {checkInstalledGlisseGroups} from './installed-gui/glisse-driver.mjs';
await checkInstalledGlisseGroups(page,{
  out,build,guiRoot:absoluteGuiCheckout,
  native:{endpoint:'http://127.0.0.1:'+debugPort,appPid:app.pid,
    application:absoluteInstalledExe,webviewProfile:appEnv.WEBVIEW2_USER_DATA_FOLDER,python:absolutePython},
  resize:resizeActualOwnedWindow,repetitions:30,
  // 可选开销对照；只读本次自有进程/子树的匿名累计量。
  observerCost:{seconds:20,resources:readOwnedProcessCounters},
});
```

此入口只接受根启动器已经连接的真实应用 page，不启动或安装应用、不连接备用浏览器、不修改 navigation/windows/YAML。必须是 Windows GitHub-hosted 作业，exe 与 `private-webview-*` profile 均位于本作业 RUNNER_TEMP；启动器使用全新隔离 KHOR_HOME、vendor home 和 WebView profile。resize(width,height) 应复用启动器基于自有 PID/exe 的原生 SetWindowPos 回调，不能传 setViewportSize。guiRoot 是依赖已装好的当前源码 apps/gui 绝对路径，独立 fixture bundling 仅在作业中显式发生。

原生证明由 `glisse-windows-native.mjs` 读取实际监听调试端口的 Windows 进程：须为 msedgewebview2.exe、父链指向自有应用 PID、exe 路径一致、user-data-dir 属于新 profile；同时记录两进程创建代际及实际 CDP target ID。每组前后重新核验同一 target/进程。刷新率由应用真实 HWND 的显示 DC/GetDeviceCaps 读取；无法证明窗口或刷新率即失败，不填写假60Hz。报告仅存路径散列和匿名证明，不导出命令行、路径或环境。SDK/样式空页只准导航到驱动自建回环静态服务，返回完整 App 时必须回到原始打包 URL。

驱动从实际打包页面读取唯一主 CSS 及其离线 assets/fonts/icons 引用，以同一已锁定 Glisse 1.0.2 构建两页。wide 1200 与 narrow 430 两个原生窗口，各跑 main/import/new 六个 case，三组每组先10秒空载、30次真实下一项点击并验证最终选中和 App 路由/分段状态；每组另录8次连续点按、在另一项目按下后拖离取消、ArrowRight/Home。SDK SegmentedControl 的 radiogroup 语义仍属于 spring；只有实际 lg-radio-group/.lg-radio 才记为 disabled RadioGroup 回退。特殊操作不会混入常规30轮数字门。

每个尺寸还实际进入设置→会话→终端键盘行，添加纯合成但不保存的编辑项，验证切换被拦截时选中不变、拒绝保留编辑、嵌套返回被拦截、确认后到正确目的地且原设置未写入。报告 `glisse-three-groups.json` 保留每格状态、三组 trace/surface、特殊操作 trace 和两个真实守卫结果；六格/两守卫缺失或失败均使入口失败。约需20–30分钟，启动器应给足超时。rc43 可用同一设备另跑；该旧 App 的实际 DOM 若已不兼容会明确失败，不修改旧页面来制造通过。macOS 此具体驱动不适用；通用比较模块可接受由 macOS 原生启动器提供的 WKWebView 证明，native-navigation 与 Glisse 仍应单列。

轻量回归 `node scripts/check-glisse-native-driver.mjs` 验证原生进程所有权拒绝、固定阶段协议与受限Win32查询边界和 SDK 分段/RadioGroup 的真实分类边界。它不启动 Windows，也不替代探针关闭的原生录屏与安装验收。

原生进程证明失败会先写 `glisse-native-proof.json` 的固定协议：`{schema:1,events:[{ok,stage,kind,categoryCode,hresult,exitCode,signalCode,timedOut,stdinFailed,stdoutBytes,stderrBytes,durationMs,checkCode}]}`。stage 固定为 request/app-process/listen-port/browser-process/parent-chain/profile/display-type/window/display-rate/facts/ownership/spawn/stdin/process/protocol/complete，kind 固定为 ok/operation/permission/command-unavailable/missing-value/type-unavailable/compile/argument/not-found/resource/timeout/parse/exit/invalid-reply/ownership。categoryCode 为0未知、1权限、2未找到、3参数、4非法操作、5数据、6资源、7语法、8超时；checkCode 为0无、1应用存在、2路径一致、3祖先链、4profile、5窗口、6应用PID、7WebView进程名、8进程代际、9唯一端口owner。signalCode 为0无、1TERM、2KILL、3其他。HRESULT/exit为数值，不输出任意异常文字。Node等close排空管道再解析，保留真实helper失败阶段；stdin/EPIPE、spawn和超时另列，不能用它们覆盖已有helper失败帧。stdout/stderr只在内存分类并记字节数，不存原文、命令行、路径或凭据。文件在首次证明失败时也会生成，证据导出应保留上述固定字段；不存在有效事实时仍立即拒绝运行三组。

当前运行证明已完全移除PowerShell/CIM/Add-Type依赖，使用绝对python的标准库ctypes（-I -B隔离启动）调用Win32 API。输入仍只在子进程私有环境，读取后清除。只按本次loopback debug listen port匹配OS TCP owner表；归属判断先读必要父PID/创建代际，证明属于自有App子树后才读浏览器镜像与命令行。没有全进程枚举、无关程序命令行、ReadProcessMemory或PEB/VM读取。NtQueryInformationProcess只查询父关系与ProcessCommandLineInformation本地副本，不支持时严格拒绝，不能弱化profile门。父代际逆序/PID复用/死亡、重复端口owner、错误profile均拒绝；CommandLineToArgvW真实解析带空格路径，HWND/刷新率来自同一自有App，CDP target验证照常保留。GetExtendedTcpTable与进程信息ABI依据Microsoft文档审阅，原生运行仍需Windows实测。

小开销真实单次证明：root可直接 `probeWindowsNativeProcess({endpoint,appPid,application,webviewProfile,python},onDiagnostic)`，或设置KHOR_NATIVE_PROOF_OPTIONS为同一私有JSON、KHOR_NATIVE_PROOF_OUT为绝对glisse-native-proof.json后运行 `node scripts/check-glisse-native-proof.mjs`。它不加载SDK，只存固定诊断；成功也只代表进程归属，完整S5仍需同一CDP target与三组。native.python为现有runner传入的绝对解释器，不能依赖PATH找另一Python。轻量portable `python -B scripts/check-glisse-win32-proof.py`只验父链边界/PID复用/退出与数值拒绝协议，不调用Windows API。

旧PowerShell输入对照脚本只保留诊断历史：noop/environment/stdin三项在49392149633均约3秒、双流零字节超时，未证实ReadToEnd专有故障；它已不参与运行证明或放行。开发机没有启动PowerShell或Win32。

三组具体驱动统一安装同一散列的 observation-only 观察器，输出 instrumentation='common-observer'。先 stop 当前页面原观察器，再通过调试连接执行已核验的观察器；不改 CSP、SDK/React 回调、时钟或后端。旧候选生产时点 hook 保持关闭，因此三组都按真实 DOM 属性变化比较，不能混入 React commit hook 冒充相同测点。compareGlisseSurfaces拒绝三组instrumentation不一致；完整原帧/反馈/特殊交互门均保留。

可选observerCost只在wide-main三组开始前执行一次，在同一已证明的真实target上依次off-before、observe、export、off-after各20秒（seconds允许10–600）。observe打开RAF/DOM观察但不定时导出；export加实际每秒增量导出；off阶段停用观察器。每阶段前后验证原生归属、同一document.timeOrigin，实际performance/UTC计时，没有注入时钟。另存glisse-observer-cost.json，固定字段schema/build/context/native/observerSha256/processCountersMeasured/phases/scope；phases项为mode/startedUtcMs/durationMs/rendererElapsedMs/resourceBefore/resourceAfter/cpuPercentOfCore/collections/events/stages/ringLimit/written/droppedEvents。stages是匿名stage计数，written/droppedEvents明确环保留范围；此对照本身没有S5通过结论。

resources是runner现有自有进程采样回调，只允许guiCpuSeconds/treeCpuSeconds累计CPU秒与rssBytes/treeRssBytes/workingSetBytes/privateBytes非负数值，不能返回PID、路径或任意文字。CPU百分比由实际两端累计量差除真实时长，进程换代/CPU倒退即拒绝；缺resources明确processCountersMeasured=false且资源为空，不伪造零CPU。runner应同时采外部off/on/off资源并另录探针关闭视频，不能将观察器打开后的CPU直接归为产品固有成本。独立调用入口sampleGlisseObserverCost(page,{out,build,verifyNativeTarget,observerScript,observerSha256,seconds,resources})也保留同一原生证明要求。

生产观察环仍为4096，满环O(1)覆盖。snapshot(after)的after只是匿名事件序号，非历史cursor；返回cursor/dropped，新runner每秒只取增量，兼容旧安装的完整快照。导出间环溢出或最终快照丢段直接失败，不能静默缺样。DOM结构观察只在控制器或lens新增/移除时重扫，正文token mutation不重挂所有selection/lens observer；RAF内没有样式计算/布局读取。轻量check-read-performance及check-installed-sampler覆盖边界，非实机开销结论。

`navigation.mjs` 与三组驱动共用真实click/route/特殊手势助手；main常规循环只走实际landing，More菜单不冒充可持久选中的目的地。`checkInstalledControl` 不再在finally用数值assert覆盖原始交互错误。每个 `*-metrics.json` 与 navigation失败row保留 `failure:{stageCode,kindCode,iteration,locations:[{source,line,column}]}`、`numeric:{passed,gates:{baseline,frames,frameP95,frameMax,feedbackCount,feedbackP95},failedCodes}`；捕获阶段另错时保留secondaryFailures，最初Error.stack仍原样抛给调用者。source只准固定installed-gui模块名，无任意路径或DOM文字。stageCode 1准备/2空载/3常规/4连续/5拖离/6守卫/7采样/8数值/9键盘/10返回清理；kindCode 1超时/2断言/3数值/4传输/0其他。failedCodes 1–6依次对应上述六个gate，不改1.5T/3T/2T上限。仅1e-6ms（一纳秒）浮点算术容差，避免同一个46.8ms与3×15.6ms因减法误差被判严格大于；实测42ms反馈、46.8ms帧P95等真实超限仍失败。轻量 `node scripts/check-installed-control-result.mjs` 验真实失败保留、二次采样失败、数值拒绝及脱敏来源位置，不算原生通过。

rapid 旧路由竞态单独回归：在指定GUI测试机 `NAV_PENDING_OUT=/绝对证据目录 node scripts/check-navigation-pending-ui.mjs`（apps/gui cwd），默认Chromium/WebKit ×1100/430 ×普通/守卫两情形。脚本直接提取生产App的goLanding和宽栏onGo回调，使用真实NavigationTabs/LandingStrip/FloatNav、ShellNavigation与React startTransition；只用显式内容Promise挂住B的提交，制造“已确认可见B、旧正文仍A”，再真实点击A、拒绝/确认守卫、释放迟到内容和旧审批。要求不误收起、不误回根、迟到B不夺回A；屏障控制本身先验证actual仍A且无fallback。没有替换时钟/SDK/回调，也不是原生性能证明。输出navigation-pending.json的固定engine/width/guarded/passed/stageCode和失败截图；stageCode1准备/2真实pending控制/3返回请求/4守卫拒绝/5确认/6返回状态/7释放内容/8迟到审批。源单元check-navigation-feedback还验证生产回调的先红后绿及真正同页再按功能保留。
