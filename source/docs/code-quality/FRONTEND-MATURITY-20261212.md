# 前端成熟度审查：2026-12-12

## 范围与证据基线

用户要求全面审查前端稳定性、流畅性与架构，以成熟应用为目标。代码基线是 main `f074cb9b` 加未发布 PR46 的 `88ebb6b79`，本轮分支 `audit/frontend-maturity-20261212`。主仓四条用户未提交内容保持原样；对正在使用的 RC42 只做只读 doctor／采样，不重启、更新或改写真实 App、宿主或用户会话。静态审查和确定时序检查不能冒充实际 iPhone／AppKit／GPU 测量。

审查使用仓库图先定位，再对固定 worktree 源码核对；图对部分 TSX 嵌套闭包／动态回调没有完整关系，因此没有把“无影响路径”当作无风险结论。下列覆盖是边界和调用链审查，不声称逐行审核所有第三方源码。

| 边界 | 已核对的生产路径 | 结果 |
| --- | --- | --- |
| 启动与平台桥 | main、api 模块求值、native event、window/viewport 全局订阅 | 启动 storage 异常缺口；其余明确原生与浏览器边界 |
| 导航与草稿 | App、SettingsShell、快捷键编辑、通知、原生/搜索/文件入口 | 外部导航未询问草稿，收口到完整 transaction |
| 页面保留 | DetailPane、SessionImportSidebar、窄屏 underlay、列表/ScrollArea | 导入预览双实例；标题发现对正文突变重复测量 |
| 会话与终端 | TerminalPane、xterm 创建/轮询/resize/销毁、atlas、ChatView 历史与流式更新 | 同一 atlas 重复清理；精细锚点移出 scroll 事件；补齐虚拟布局就绪后的阅读恢复 |
| 异步数据 | transport、目录watch、history source/reader/find/cache、文件 handoff、composer transfer | 账户取消、发现整表乱序缺口；其余已有代际/预算/清理机制 |
| 内容与预览 | FileView、Markdown HTML清理、Mermaid清理、资源预览/下载、Office边界 | 未确认新增注入缺陷；Mermaid缓存／待渲染生命周期已有预算与旧红新绿计量 |
| 公共控件与窗口 | Dialog/Combobox焦点、BrowserPane原生遮挡、设置层级 | 当前Dialog有所有权保护；Browser仅响应宿主和浮层相关突变，保留同步安全遮挡 |
| 检查有效性 | Quality、Lab完整App、独立组件fixtures、历史红日志 | 区分源码/产物、Chromium/WebKit、确定调度与真实事件 |

## 确认问题与本批修复

| 问题 | 触发与影响 | 修复边界 |
| --- | --- | --- |
| 启动存储失败 | localStorage getter/read/write拒绝在 api 静态导入时抛错，React错误边界尚未挂载 | 链接凭据保留在窗口内存，URL清理继续，记忆失败不阻断启动 |
| 取消后继续账户操作 | poll或账户read在途取消，迟到成功继续 usage_configure/onDone | job入口与每个异步边界检查signal；保留真实已提交账户回执供能力失败重试 |
| 发现目录回退 | 两个刷新worker收到完整catalog，较旧回执覆盖新结果 | 初读、刷新、失败回读及更新事件共用新旧catalog接收规则 |
| 导航丢草稿 | 主导航、全局事件/快捷键/通知等绕过设置内部guard | SettingsShell声明当前guard，App批准整组副作用；通知批准前不消失 |
| 导入预览双活跃 | retained列表隐藏但手势底页再挂一个默认列表 | 原列表同时充当返回目的地，实例/过滤/选择/阅读状态只保留一份 |
| 正文更新同步探测 | SDK视口内每次childList都重新找owner、读header几何 | SDK已拥有的内部更新不重新发现；真实resize与替换仍走原所有者 |
| 共享atlas重复清理 | N个同配置terminal将同一atlas clear N次，每次通知所有sharer | 同一已成功清理atlas只clear一次，失败代表允许兄弟重试，每个terminal仍refresh |
| 松手标签拨盘残留（IMG_5891后续） | 结束事件落在控件外、触摸记录时序或捕获异常使selector／模糊背景仍保持steering | 共享接触所有者接收全局结束；异常不阻断收起；不确定接触取消、正常提交一次 |

目录的同毫秒时间戳不能证明先后，仍按既有到达语义接受，不虚构revision。取消不能回滚源端已经提交的账户写入，只阻止后续操作和失效回调。URL创建批准后立即进入浏览器；创建失败不自动回到旧编辑器。

## 架构判断

保留并沿用已有公共基础：pollQueue、受控请求代际、历史页与媒体预算、页级Fault、正式原生事件清理。不能以文件长或拆分文件本身作为质量成果。本批将数据版本接收、取消边界、导航批准和页面挂载所有权集中；不增加状态库、不平行维护第二套控件或滚动模型。

下一步结构工作应沿领域边界提取 Shell 导航命令、session运行状态和工作区资源生命周期，再缩小 App 的订阅范围。每次提取保持已有可操作的完整 App 断言；不进行一次性全仓格式或组件重写。

## 性能与原生阻碍：本轮继续闭环

| 项目 | 确认原因与最终行为 | 已取得证据 |
| --- | --- | --- |
| BrowserPane测量耦合 | body观察器原先对无关正文／class变化也立即测量原生宿主。现仅接收宿主祖先、已知浮层及新增／移除浮层的相关变化；role等身份变化和原生内容立即遮挡仍保留 | Chromium／WebKit各24次无关变化，宿主读取96→0；包含role激活／移除的完整遮挡检查通过 [48971139654](https://github.com/colehank/khor/actions/runs/48971139654) |
| Mermaid内存与排队 | 原SVG Map无界、离开文档的排队任务仍执行。现按主题＋源码去重，LRU最多64项／8MiB UTF16键与SVG载荷；最后订阅者离开即删除排队任务，已运行任务完成后丢弃无人使用的结果 | 两引擎10项资源检查通过；真实Mermaid主题／闭合代码块／SVG清理通过 [48971598657](https://github.com/colehank/khor/actions/runs/48971598657)。载荷预算不冒充DOM／GPU／RSS上限 |
| 长消息滚动与恢复 | 精细caret／Range／TreeWalker采样移出scroll事件，120ms静止及卸载时保存；页提交前仍取精确锚点。额外修复重开长消息跳底：虚拟行实际尺寸和列表原点未稳定时不能应用文字位置；离屏目标保留并先粗定位，再以精确段落取代粗定位 | 旧实现两引擎24个scroll任务各96次同步文字遍历；新实现0次。布局就绪修复后，两引擎×宽窄×5场景20例通过 [48975825103](https://github.com/colehank/khor/actions/runs/48975825103)，恢复误差仍要求≤2px。离屏多记录补验和WebKit余项见后续记录 |
| iOS终端键盘门禁 | 原Appium Keyboard快照耗时75秒，WDA主线程快照60秒超时返回空列表；DOM焦点、视口及PTY行数已改变，不能据此判定UIKit未出现。原生Probe改收已完成的UIKit显示／隐藏／frame通知，带launch、序号、可见frame证据；未收到通知为未知，不冒充隐藏 | 专项 [48967745518](https://github.com/colehank/khor/actions/runs/48967745518) 和正常Quality [48973663731](https://github.com/colehank/khor/actions/runs/48973663731) 的iOS键盘均通过，保留附件替换／取消／发送、Tab边缘及两次真实剪贴板粘贴断言；不是物理iPhone验收 |
| 更新阻碍窗口诊断 | 原就绪检查丢弃窗口及具体原因，外部code:*编辑窗口没有App生命周期桥却仍等待其回复。现立即指出需关闭的编辑窗口；超时、发送失败、窗口集合变化和各阻碍原因保留具体label；失败后仍释放本轮准备状态，不自动关闭窗口 | 新增4项诊断用例，原生更新19项及WK路径通过；真实设置UI显示详细原因／重试清理通过。正常Quality48973663731的mac-updates已通过。旧RC没有记录的历史窗口无法追溯，不能假称已确定用户当时的唯一窗口 |
| Busy／导航原生复验 | PR46将GUI Node构造的同步文件系统阶段移出异步执行器。以真实AppKit／WK／Tauri、独立HOME与真实350ms文件锁复验，不用mock IPC，不提高锁等待预算 | [48975825103](https://github.com/colehank/khor/actions/runs/48975825103)：8个并发设备读取442ms完成，24次真实不同导航切换无Busy／无法连接。原生宿主来自d71ff2701，SHA／签名／原生源契约逐项核对；当前管理前端由诊断源ef3a3a4b2重新构建。导航计时p95为379ms、最差1001ms，尚不能称流畅，继续做前台与玻璃分层对照 |

正在运行的RC42只读doctor第一次确实出现document transfer state busy（1093ms），随后两次成功；额外三次带采样的doctor也成功。App主线程采样多数等待Mach消息，Rust发布符号不足以把其工作线程命名到具体函数；打开gate文件描述符不等于持锁证据。私有原生App通过不等于已替换RC42或已验收用户数据。

Atlas计量证明同一共享atlas的同步clear／refresh数量，不证明全部GPU帧成本。Chromium触摸与原生模拟器UIKit有各自明确边界，物理iPhone惯性／手势以及用户存储上的升级后验收不由它们代替。

## 验证状态

运行时修复源为 `fb96a948c27da0a596e70fac2b983c6863de0833`；`4c233e484`、`7d699aa7b` 只修正浏览器检查脚本。诊断分支只额外替换临时 workflow，不合入产品分支。每次诊断构建与其源提交对应；不把旧产物或测试构造失败算通过。

| 证据 | 旧代码 | 本轮修复代码 |
| --- | --- | --- |
| [专项旧红／新绿 48953751318](https://github.com/colehank/khor/actions/runs/48953751318)，诊断源 `a985ec003` 与运行时源一致 | 18项异步检查中14项失败，覆盖全部4组 | 18/18通过：storage5、取消4、账户4、目录5 |
| 同次真实 ScrollArea，Chromium/WebKit × 390/1280 | 每例24次正文更新均额外测量标题 | 4/4通过，每例额外标题测量0；真实resize、停驻、替换、位置/range仍正确 |
| 同次真实 xterm/WebGL，含CJK像素、迟到字体、context loss | 12终端同一atlas清理12次，总refresh156次 | 同一atlas清理1次，总refresh24次；首次清理失败则尝试2次且成功1次 |
| 同次完整App设置导航，Chromium宽窄与WebKit窄屏 | 确认外部导航丢草稿；导入预览存在2个发现所有者 | 三个布局共18条取消/批准道路通过，导入原列表位置64及安全区0/47几何通过 |
| [完整App补验 48955395405](https://github.com/colehank/khor/actions/runs/48955395405)，诊断源 `fb0c97982` | 不重复运行已证明且源码未变的专项 | 4/5通过：Chromium两组真实触摸、WebKit安全区47、WebKit宽屏8条导航道路；另一例机器名读取了SDK隐藏副本文字 |
| [补验 48955969420](https://github.com/colehank/khor/actions/runs/48955969420)，诊断源 `e9c330f44` | 运行时代码仍相同 | 5/5通过：两引擎×安全区0/47的半途／取消／完成手势，及WebKit宽屏8条取消／批准导航道路；合计四布局26条导航道路通过 |

第一轮 `48952516056` 揭示并修复停驻页50px底部留白和WebKit隐藏父级丢失164px头部重叠。其异步结果读取器错误以及TTC字体不能作为单面TTF载入，均作为测试问题保留原日志，未算有效atlas红／绿。第二轮剩余3个App失败是WebKit不提供Touch构造器与定位到SDK的inert排练副本；`4c233e484` 改为支持的输入路径及排除inert，不改变断言或运行时代码。补验显式比对全部运行时源码及已通过专项脚本与前轮相同。`7d699aa7b` 在取值时排除SDK的inert／aria-hidden副本，保持选择和位置断言。

Chromium补验通过CDP原生触摸输入；WebKit补验使用明确标注的handler事件阶段，不能代替物理iPhone手势。独立异步检查替换transport/hook；真实浏览器App检查负责导航与DOM行为，两者证据不混用。

完整Quality：基线88ebb6b79的[48947622084](https://github.com/colehank/khor/actions/runs/48947622084)通过；本轮e912342fe的[48973663731](https://github.com/colehank/khor/actions/runs/48973663731)最终全部通过，包含iOS终端键盘、完整GUI、App Lab、三平台原生会话契约、更新、双引擎历史与滚动生命周期。e912之后新增的测量就绪／离屏恢复源仍须其对应验证，不用旧绿色代替。诊断分支临时workflow不合入产品。

本轮未合并或发布，未覆盖正在使用的安装版。

## IMG_5891 后续：松手后标签拨盘残留

上一批返回手势检查覆盖页面返回的半途、取消和完成，没有覆盖 DeckBand 结束事件落在胶囊外、指针捕获异常及 touchstart 先于 React pointerdown 的时序。旧代码虽有 blur／pagehide／visibility／捕获丢失取消，但缺少全局 Pointer 结束接收；clearCapture 在清空 drag 后释放捕获，异常会让后续引擎退出未执行；touchstart 提前到达时所属 touch ID 未记录。

[旧实现复现 48964675833](https://github.com/colehank/khor/actions/runs/48964675833)，诊断源 df3000216：真实生产组件／门户、两引擎与顶部／底部共58项，28项失败。控件外结束、提前touchstart、未知接触消失及捕获取得／释放异常均复现；释放异常样例保留 selector=1、backdrop=1、phase=steering，与截图残留状态一致。受控故障复现证明代码缺口，不证明物理iPhone截图的唯一触发原因。

修复源10282cbda在共享DeckBand收口：全局捕获阶段接所属pointerup/cancel，兼容两种触摸顺序；所属接触不在活动列表但没有匹配结束时取消，不误提交另一手指；捕获异常不能阻断清理，新接触也释放原所有者。没有新增超时。新增独立门接入 session-navigation-ui／test:interaction，补验含主动切换／新建／全部只提交一次与重复结束。首轮修复验证[48965132801](https://github.com/colehank/khor/actions/runs/48965132801)类型通过，因诊断提交未包含测试登记文档而被登记门拦截，行为检查未运行；登记补齐后，[48965690971](https://github.com/colehank/khor/actions/runs/48965690971)（诊断源9849f8518，生产DeckBand／检查脚本／package与10282cbda一致）78/78通过，含两引擎×顶部／底部的释放、取消、异常与只提交一次检查，及Chromium两条CDP真实触摸；类型、登记门和原有deck-scrub状态机检查同时通过。物理iPhone仍需下一RC复验。

前一审查头74eab94d2的完整Quality48956468997最终仅ios-terminal-keyboard失败。后续确认该次False来自超时的Appium可访问性快照，不能描述为UIKit确定未出现；原日志保留。UIKit观察修复已在正常Quality48973663731通过，与标签拨盘缺口没有建立同源关系。
