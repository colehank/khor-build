# S4 静止/追加的实际就绪与匿名轨迹

Windows最小重验：原安装入口增加 `--suite rail-focus --legacy <绝对rc43目录>`，只验 codex-preview / dsh-legacy / acp-write。三格的tail和middle**仍各120秒**、原hover/bookmark/jump/tab-return/append/replace/truncate都不减；结果标diagnosticOnly=true/expectedCaseCount=3，不能当12格放行。原 `--suite rail` 仍强制12格。

matrix4三处失败的可证事实：codex-preview middle没有reset/project/page.merge，sampler开始后约327/766ms有两次scroll，首轮idle检查时原锚不可见；dsh-legacy middle也无reset/project/page.merge或scroll，锚delta=0但current改变；acp-write两段120秒静止全过，失败在之后midpoint→append。旧证据缺初始/逐步几何和current身份，**不能直接归为产品bug**。

旧静止门在既有10秒sampler预热前固定锚；旧追加门在seek/data-dragging结束后立即取锚。新观察在预热前安装，基线在预热后才固定；1500ms原稳定窗口与20秒原内容等待边界保留，改为共同核对scrollTop/scrollHeight/viewport、挂载源行几何、active turn、内容/rail busy、可见空占位、fonts与dragging。不是加固定sleep；事件确实发生就重算自然就绪，准备阶段结束后**不再重取锚或等漂移消失**。追加共用就绪，再保留原append后5秒和≤1px断言；诊断在显式跳到尾部前结束，避免混入有意输入。

新 `rail-layout-{provider}-{surface}-{phase}.json`，provider固定dsh/codex/claude/acp，surface固定legacy/preview/write，phase1tail/2middle/3append，共36个固定可选文件。root QA只导出白名单数字：schema/phaseCode/waitMs/durationMs/settled/dropped/observations。

observations固定键：at/reasonCode/fixed/scrollTop/scrollHeight/clientHeight/viewportWidth/viewportHeight/anchorOrdinal/anchorPresent/anchorVisible/anchorTop/anchorHeight/activeOrdinal/sourceRows/visibleRows/tickCount/pendingContent/pendingRail/pendingVisibleEmpty/dragging/fontsReady/scrollRevision/scrollEndRevision/layoutRevision/revision/ready。全部数字/布尔/null，缺锚不换其它行；entry/current身份只在JS私有Map映射为本阶段ordinal。signature/entry/文字/DOM/路径不保存。at为该真实renderer performance.now；waitMs含既有warmup直到固定baseline，durationMs到停止。fixed=false是自然准备，true是固定锚后，不能把两者混为漂移。

reason0安装、1就绪poll、2scroll、3scrollend、4resize、5DOM/aria-current、6固定baseline、7停止。准备按原250ms读取有界挂载行；固定后只按scroll/resize/相关DOM事件合并到一个RAF测量，不装持续RAF。不改样式、输入、回调、DOM或时钟。最多1024条，dropped>0表示诊断不完整，不能声称完整归因。样本记录的是锚仍挂载/可见分别两个布尔，可区分真的移除与自然滚出；行高/scrollHeight改变但锚不动与current单独改变也能区分。

原sameRoot/tickChanges0/sameCurrent/锚≤1px/history.reset0和源变化断言原样保留。若这些在新就绪后再失败，仍失败；新轨迹再据实际原因决定最小产品修复。没有本机浏览器/原生/长测通过声明。轻量 `check-rail-layout.mjs` 已入history-reader，受控DOM测试覆盖锚不动但current/其它行高变化、pending/空占位、自然scroll、固定锚丢失不换行、匿名数字及清理；去掉current参与就绪的变异先红，恢复后绿。它不是安装成功模拟。
