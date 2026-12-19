# Android / HarmonyOS 下一阶段开发路线（2026-12-15）

> 实机已经到位：HUAWEI EBG-AN00，HarmonyOS 4.2.0，Android 12 / API 31，
> Kirin 990，arm64-v8a，4 KB 页，华为系统 WebView 114.0.5.302。
> 当前 debug arm64 已安装、冷启动并渲染中文界面，已与宿主机的
> `host-lab` 节点配对；**功能验收和 release 真机验证尚未开始**。
> 本文是掌握实机后的执行顺序和每个阶段的出口标准。

## 基线事实

- `host-lab` 是**本机 Windows 上的隔离 Khor 节点**
  （`KHOR_HOME=F:\khor-host\home`，`KHOR_NAME=host-lab`），不是另一台
  物理电脑；它的 `khor serve` 在本机运行，手机配对的是这个节点。
- 本机没有安装 Khor 桌面 GUI（`khor gui` 返回未安装），当前可见的本地
  界面是 `host-lab` 的 Web face：`http://127.0.0.1:5467`（带一次性 key
  的链接由 `khor web` 生成）。Edge 中已打开该页面，机器列表可见
  `EBG-AN00 直连 19 ms`、`host-lab 本机`。
- **2026-12-15 进展**：真机第一轮验收完成（debug + release arm64 的同步、
  终端、SAF、分享/FileProvider、通知、相机权限/预览、中文 IME 等；详见
  `ANDROID-REAL-DEVICE.md`）；发现并修复 Windows 路径导致分享文件名
  错误的问题（`3a107f8a2`）；第二轮又发现并修复了 R8 release 打开扫码
  崩溃（AGP 9 strict full mode 与 ML Kit 条码扫描不兼容，`4f8902407`），
  修复后 release 扫码页稳定且从相册 QR 图片解码成功。全部 APK/AAB 已
  统一重建自 `4f8902407`。
  为绕过华为 ADB 安装账号确认，测试期间临时关闭了开发者选项「监控 ADB
  安装应用」，结束后恢复；未输入/修改华为账号密码。第三轮已实测
  5m15s 亮屏充电后台存活，以及 Wi-Fi 关闭→真实离线（UI 不通）→恢复后
  终端执行成功。阶段 A 仍未完成的是实体摄像头实时对二维码扫描、锁屏/
  30 分钟后台/进程被杀恢复、长断网或网络漫游、横屏行为确认。

- **阶段 C1a/C1b（第 15–16 轮，已完成核心与 landing-only 接线）**：`src/lib/page-exit.ts` 的
  `PageExitBroker`（单出口、串行切换、epoch 失效、失败阻断）与
  `held.ts` 的 `closeAllPages`/`dropAllBorrows`/`livePages` 已实现，新增
  `npm run page-exit` 6 组回归；C1b 把 browser landing 的 machine 选择、
  PageField、BrowserPane、PagesKind 接到 `page-exit-wiring.ts`，且用
  `singleExitPages`（Android app + `VITE_KHOR_ANDROID_PAGES=1`）默认关闭；
  C1c 把 App 的 `openUrlMain`/`openUrlRef`/`openContent("page")` 外部入口、
  SessionContent 已有 page tab 的 BrowserPane 接到共享 exit，并隐藏
  MachineCard 的借网 verb；仅剩无实机/运行时测试和 C2 插件，`pagesHere`
  仍 false，产物未重建。
- **阶段 C2a（第 18 轮，已落地骨架 + debug 真机 smoke）**：新增
  `apps/gui/native-pages` 插件（Kotlin `KhorPagesPlugin` + Rust wrapper），
  Android `open_page/move/hide/show/close_page` 已接；独立 WebView 覆盖层
  真机打开 example.com、移动、隐藏、显示、关闭均通过，冷启动 560ms 无
  FATAL。仅 debug arm64、direct exit 测试；borrow/proxy 路径、导航/历史/
  back/IME/事件尚未验证或未实现，`pagesHere` 仍 false，最终产物未重建。
- **阶段 C2b（第 19 轮，borrow→loopback→proxy 真机 smoke）**：修
  `a5b0f2174`（Kotlin 接受 `host:port` 形式的 `borrow.addr`）；新 debug
  arm64 `316B662D…8D17` 在真机经 CDP 调 `open_page(machine=host-lab,
  url=http://127.0.0.1:8765/)` 返回 `borrow/2adc65f38aa823b3` /
  `127.0.0.1:34937`，独立 WebView 真实显示 host 本地页面 `KHOR C2 LOOPBACK OK`；
  close 后覆盖层消失、进程存活、无 FATAL。仍仅 debug/直接 native 命令；
  前端 flag 未启用，导航/历史/back/IME/事件/生命周期/cookie 隔离仍未完成，
  最终 release artifacts 未重建。
- **阶段 C2c（第 20 轮，实验 flag 下完整 UI 单出口流程通过）**：`here.ts`
  在 Android 实验构建（`VITE_KHOR_ANDROID_PAGES=1`）下使 `pagesHere=true`；
  真机从 Khor 浏览器 landing 新建 tab、输入 `http://127.0.0.1:8765/`，再经
  机器 chooser 在 EBG-AN00 本机与 host-lab 之间切换两次：host-lab 时 WebView
  显示 PC marker 页，本机时显示 localhost 拒绝，切回 host-lab marker 再次
  出现；验证 broker close→drop→retarget 与 clear/set proxy + borrow/loopback
  重装循环，全程无 FATAL。仍缺页面 title/导航/历史/返回键/IME/错误反馈等，
  最终产物未重建。
- **阶段 C2d（第 21 轮，页面事件与历史前进后退通过）**：Kotlin→JNI→Rust→
  `emit_to("main")` 发出 `page:title`/`page:went`/`page:steps`；Android
  `page_steps`/`page_step`（back/forward/reload/retry/stop/pass）接通；
  修复 title/went 同帧乱序导致 URL 被旧 path 覆盖（`996d2245a`）。真机
  real UI 两页 marker：点链接后 tabs url/title 同步；点后退/前进后 URL、
  title、steps 和按钮 disabled 状态均正确；冷启动 566ms、pid 16304、无
  FATAL。仍缺 `page:navigation`/`page_state` loading/error/retry 事件、系统
  返回键、IME、cookie 隔离等；最终产物未重建。
- **阶段 C2e（第 22 轮，loading/failed/retry/recovery 状态通过）**：
  Kotlin begin/commit/finish/fail/cancel → Rust per-tab `PageNavigationState`
  → `page:navigation` 事件 + Android `page_state`；修复 close/reopen 后
  revision 重置导致前端忽略状态的 bug（`921f40622`，全局单调 ID + 失败时
  屏蔽错误文档词条）。真机实验 debug（`DDCFD87C…254C`，pid 11754）：打开
  本地拒绝的 `/slow` 显示失败 deck `net::ERR_CONNECTION_REFUSED`+重试；
  点击重试发出 started→failed；切到 host-lab 后 opening→started→finished、
  DOM failed 消失、tabs title/url/device 与原生 SLOW LOAD OK 一致；reload
  后新 navigation/revision finished。错误文案仍英文，Chromium 原生错误页
  仍在 DOM deck 后面；非 loopback 外部站点、stop 视觉、系统返回/IME/cookie
  隔离等仍缺；最终产物未重建。
- **阶段 C2f（第 23 轮，非 loopback 代理/HTTPS + 系统返回键通过）**：
  实验 debug 在真机 UI 经 host-lab 打开 LAN 非 loopback URL
  `http://192.168.3.7:8765/ext`，server 记录的请求源为 host LAN 地址
  192.168.3.7（非手机 192.168.1.106），证明 host 侧 proxy 发起；随后
  `https://example.com/` 真实加载，title `Example Domain`、device host-lab、
  failed=null。提交 `235e7503a` 加系统返回接线：原生页可见且有历史时
  `handleSystemBack` 消费 BACK 调 `goBack()`（tabs/steps 同步到 `/ext`）；
  历史到头的 BACK 回落到应用 DOM 返回并显示 tab 列表，同 pid 不退出。
  仍仅实验 debug；IME/焦点、错误本地化、cookie 隔离、弹窗/下载/上传/权限、
  WS/WebRTC/QUIC、Activity 重建未做；最终产物未重建。
- **阶段 C2g（第 24 轮，原生页面 IME/焦点真机验证通过）**：实验 debug
  经 host-lab 打开 LAN 表单页；真实触摸 input 调起 Huawei/Baidu T9 键盘
  （mInputShown=true），adb 输入 `KhorIME123` 并在页面点按钮显示
  `VALUE:KhorIME123`；键盘打开时按系统 BACK 只收键盘，页面仍 `/form`、
  同 pid 前台。主 WebView innerHeight 仍 918 未随 IME 缩小；底部字段
  adjustResize/滚动避让、中文组合输入、密码/自动填充、隐藏页焦点恢复
  未单独验证；错误本地化/隐藏原生错误页仍未做；最终产物未重建。
- **阶段 C2h（第 25 轮，失败 UI 清理与本地化通过）**：提交 `09fd8e38b`：
  main-frame 错误时隐藏 Chromium 错误页（WebView INVISIBLE，DOM 失败 deck
  保留），onPageStarted 清 failed 并恢复；`page-fail.ts` 映射 Android
  WebViewClient 错误码到现有中文文案（-6/-7→无法连接到服务器等，原文留
  detail）。真机实验 debug `FDE092BC…F158`（pid 10180、冷启动 537ms）：
  本机拒绝 `http://127.0.0.1:59999/` 显示干净失败 deck
  `无法连接到服务器`+`重试`、无 Chromium 错误页/原始 ERR；启动 host 59999
  marker 后经 chooser 切 host-lab，借网重开成功显示 `KHOR RECOVER OK`，
  tabs title URL/device 与 failed=null 一致。仅实测 -6 映射；其他错误码
  未逐一注入；cookie 隔离、弹窗/下载/上传/权限、Activity 重建等仍缺；
  最终产物未重建。
- **阶段 C3a（第 26 轮，跨出口存储泄漏实测 + 清库隔离）**：真机先证实
  host-lab 借网写入 example.com 的 cookie/localStorage 在切到 direct
  EBG-AN00 后仍存在；`deleteOrigin` 在 Huawei WebView 114 上清不掉
  localStorage（cookie 可清），改为 `WebStorage.deleteAllData()` + 清
  cookies/form/auth，并在清库前快照主应用 tauri.localhost 的 localStorage，
  于 delete 后立即+250ms+600ms 三次恢复（等最后一次后才打开新页）；
  `clearCache(true)` 下次新 WebView load 前执行。最终 `63b39d3ce` /
  实验 debug `11F670D3…3D18`（pid 28754、冷启动562ms）：双向切换
  host-lab↔direct 后外部 cookie/localStorage 均清空，主应用
  khor.test.pref/khor.page-machine 保持/恢复（日志 7/7、9/9、9/9）。
  仍仅实验 debug；主 prefs 恢复非事务、有 850ms 窗口；同一出口关最后一页
  再开也清（保守登出）；IndexedDB/SW/cache 未独立验证；Activity 重建/
  进程死亡清理、弹窗/下载/上传/权限、WS/WebRTC/QUIC 仍未做；最终产物未重建。
- **阶段 C3b（第 27 轮，Activity 销毁清理与重建重绑通过）**：font_scale
  触发真实 Activity 重建时发现 Tauri 不会再次 load 已 loaded 的插件，
  旧实例持有已销毁 Activity 的 WebView，重建后打开页面卡住。`4b591a55b`
  + `25d053a77` + `d02aad2c6` + `680c3c975` + 最终 `aa2f11f72`：
  onDestroy 清原生页并 clearProxyOverride；onResume/attach 在新 Activity
  decorView 查找 WebView 重绑（activity 改 var、清 destroyed）。实验 debug
  `380DE107…C3CD`（pid 22581、冷启动531ms）真机：重建日志
  `onResume with new Activity but no WebView` → `plugin rebound...
  wasDestroyed=true`；旧外部页目标消失；重建后 direct EBG 打
  `http://127.0.0.1:8765/afterrecreate` 失败（旧 proxy 未泄漏，PC server
  未收到请求），切 host-lab 后成功显示 `KHOR_AFTER_RECREATE`（截图 50），
  server 才收到请求。边界：仅 fontScale
  重建；Tauri 留下旧隐藏主 WebView 目标（2→3，框架级泄漏）；进程死亡/
  其他配置变化/DontKeepActivities、C3a 存储取舍、弹窗/下载/上传/权限、
  WS/WebRTC/QUIC、生产签名/CI 仍缺；最终产物未重建。
- **阶段 C3c（第 28 轮，进程死亡恢复：stale borrow 清理 + 冷启动出口等待）**：
  旧实验包在 host-lab 打开页面后 HOME+`am kill`，重启首次打开遇
  `ERR_CONNECTION_CLOSED`（stale borrow），切 direct 可恢复；又发现冷启动
  host-lab `.hop===null` 时 BrowseLanding 提前回退本机并永久把 tab
  retarget 为 EBG。修复 `fd8ee61f2`（held.ts 将 open borrow sessions 持久
  到 `khor.page.borrows`；single-exit `dropAllBorrows` 读取并 drop 旧
  sessions 后清 key）+ `1e1cef426`（当前/last device 行 hop===null 时等待
  探测，quiet/paused 仍回退）。最终实验 debug `4DFAF552…C4DA`（冷启动
  547ms、pid 2104）：host-lab 首次 timeout（-8→`请求超时`）retry 成功；
  返回会话页后 HOME+am kill，冷重启 pid 6289（COLD 545ms），进浏览器后
  key 被消费为 null、tab device 仍 host-lab；打开 12s 后 page_state
  finished host-lab proxied true、外部 Example Domain 真实页面；新 borrow
  `f5d7…`（截图 51）。边界：仅实验 debug；最终 recovery 杀死于会话页
  （borrow 保留在 ledger）；持久 key 依赖 localStorage 落盘（等待
  8–10s）；空浏览器冷启动/删最后 tab 会留 orphan key（本轮手动
  close_web 清）；Tauri 隐藏 WebView、C3a 取舍、弹窗/下载/上传/权限、
  WS/WebRTC/QUIC、生产签名/CI 与最终产物重建仍缺。
- **阶段 C4b（第 29 轮，页面对话框/弹窗/Geolocation 基线）**：经 host-lab
  打开 LAN /features，真实点按：默认 WebView 对话框支持 alert（带 origin+
  确定，`#out=ALERT_CLICKED`，截图 52）与 confirm（确定→true，截图 53）；
  `<a target=_blank>` 与 `window.open(...,'_blank')` 均在**同一原生
  WebView/同一 tab** 导航（/blank、/popup，单 tab，无独立窗口；截图 55）；
  HTTP LAN geolocation 因非安全来源直接 `GEO_ERR:1`；HTTPS 权限/
  getUserMedia 未测。下载基线：点 `/download` 后 server 收到请求但无文件、
  无 toast/对话框（WebView 静默丢弃附件）。
- **阶段 C4a（第 29 轮，原生 WebView 下载 → Downloads）**：提交
  `f43685990`（Kotlin only）：setDownloadListener→worker 用 activeProxy 的
  HttpURLConnection（带 UA/Cookie，最多 5 重定向）→ MediaStore.Downloads
  (API29+) / app external Downloads (旧 API)；Toast 成功/失败；非 HTTP
  scheme 提示不支持。Gradle-only 7s；实验 APK `898FCDF0…7E38`
  （495,102,751 bytes，v2/zipalign，pid 19531、冷启动535ms）。真机经
  host-lab 点 `/download`：logcat requested proxied=true、MediaProvider
  pending→`/storage/emulated/0/Download/khor-download.txt`、saved
  Downloads/…；文件 17 bytes，内容 KHOR_DOWNLOAD_OK；server 收到两个
  GET（WebView 探测+worker 经 proxy）；截图 54 捕获 Toast
  `已下载：khor-download.txt`。边界：只实测 HTTP LAN 短 text/plain；
  HTTPS/重定向/大文件/并发/取消/通知/打开/非ASCII/API<29/blob URL 未测；
  toast 中文硬编码；其他 C3/发布缺口未变；最终产物未重建。
- **阶段 C4c（第 30 轮，External WebView 文件选择器 → 页面上传 input）**：
  提交 `96e8accd8`（Kotlin only）：onShowFileChooser 启动
  ACTION_OPEN_DOCUMENT（按 accept 设 MIME/EXTRA_MIME_TYPES、支持
  MODE_OPEN_MULTIPLE），保存 callback/tab；MainActivity.onActivityResult
  转发给静态 onFileChooserResult，返回 clipData/data.data/取消 null；
  destroy/close tab/再次 chooser 取消旧 callback。Gradle-only 7s；实验
  APK `C64A7C08…FA0E`（495,102,751 bytes，v2/zipalign，pid 27037、冷启动
  526ms）。真机：host-lab `/upload` 页 `<input type=file accept=text/plain>`；
  真实点 input → DocumentsUI→汉堡→下载内容→选 14B khor-upload.txt →
  页面输出 `FILE:khor-upload.txt:14:KHOR_UPLOAD_OK`、f.files 正确；按
  BACK 取消 → `NO_FILE`、页面可用；取消后再次选择成功（截图 56–58）。
  边界：仅单文件 text/plain 从 Downloads、FileReader 验证未实际 HTTP
  multipart 上传；多选/多 MIME/图库/云盘/相机 capture/后台 tab/picker 期间
  Activity 重建或销毁未测；无 persistable URI；其他 C3/C4/发布缺口与最终
  产物重建仍缺。
- **阶段 C4d（第 31 轮，真实 multipart 上传 + 修复 POST 被重开 GET 覆盖）**：
  在 C4c 构建上实测表单 multipart POST（14B text/plain，经 host-lab）：
  server 收到 POST len203 hasMarker true，但前端 `page:went` 更新 URL 后
  BrowserPane effect 重发 open_page；Kotlin record.url 仍是旧 `/upload`
  → loadUrl(`/submit`) 发 GET，覆盖 POST 响应。修复 `9fe159c69`：
  record.url 在 onPageStarted/doUpdateVisitedHistory/onPageFinished 跟踪
  实际 URL，使同一原生导航 URL 的 open_page 复用不 reload；同时下载
  cookie 改为每个重定向 hop 重新取（仅代码审查）。Gradle-only 5s；实验
  debug `93D1C456…7D01`（pid 10123、冷启动537ms）。重测：POST 一次
  len203 hasMarker true；7s 后目标 `/submit` title KHOR_UPLOAD_POST_OK
  body `LEN:203:HASMARKER:true`，tabs 同步，page_state finished host-lab
  proxied true error null（截图59）；POST 后 server GET `/submit` 来自
  page-icon fetch，非 WebView reload。仅 HTTP LAN 单文件/单字段；无
  cookie/auth、多文件、大文件/进度/取消、HTTPS、POST 后导航边界实测；
  其他 C3/C4/Tauri/生产签名 CI 与最终产物重建仍缺。
- **发布硬化（第 32 轮，当前 HEAD 最终产物重建 + 默认构建真机 smoke）**：
  旧 `4f8902407` 最终产物归档到 `artifacts/android/previous-4f8902407/`。
  从 main HEAD `218ae7137`（代码 `9fe159c69`，C1–C4）**默认 flag OFF**
  重新构建 6 个最终包：debug arm64 266,050,049 bytes `D75C137D…7ED4`、
  debug x86_64 303,454,725 `B3840736…4554`、release-test arm64
  186,008,764 `7F13CE0E…B17A`、release-test x86_64 203,277,488 `D4BE29A6…6C53`、
  universal release APK 371,000,819 `F7D0426D…3AC7`、universal AAB
  169,370,676 `276B2643…3A67`（debug keystore，release 仅冒烟签名）。
  全部 versionCode2000/0.2.0/minSdk24/targetSdk37；APK v2+16KB zipalign
  通过，AAB jarsigner verify exit0；universal APK/AAB 含两 ABI。真机：
  最终 debug arm64 安装冷启动 COLD545ms pid1787，无 FATAL，机器/会话/
  菜单正常且无浏览器入口（pagesHere=false，截图60）；最终 release-test
  arm64 覆盖安装冷启动 COLD227ms pid4827，flags 无 DEBUGGABLE，机器页
  正常（截图61/62）。第 33 轮在 API37/16KB 模拟器补验：最终 debug x64、
  release-test x64、universal release APK 均安装/启动成功并显示机器页
  （COLD 2574ms/pid2003、pid5315、COLD1242ms/pid7146，无 FATAL；
  `emulator/26–28`、`final-artifact-smoke.log`）；仅 AAB 未直接安装。
  无生产 keystore/Play/托管 CI；最终包不含 Android 浏览器
  入口，C1–C4 仅 flag 实验包验证；旧缺口仍在。详见
  `artifacts/android/final-rebuild.log`。
- **通知点击前置复验（第 36 轮）**：API37/16KB 模拟器最终 debug
  x86_64（B384…）经 CDP 调 `notify_finished` 创建通知（dumpsys 确认
  title/body/importance3），HOME 后通知栏截图 29 可见 Khor 通知；真实点
  (500,760) 后同 pid2857 MainActivity 回前台，约 3s 后 CDP visible 且
  恢复原机器页（截图 30），无 FATAL。真机最终 debug arm64 的
  `notify_finished` 也确认创建记录，但 HarmonyOS 通知栏有大量既有低
  优先级通知，未定位/点击 Khor 卡片。故仅有“已有任务通知点击回前台原屏”
  的模拟器证据；HarmonyOS 通知栏可见/点击、deep-link 到特定会话、进程
  被杀后的通知冷启动仍缺。详见 `ANDROID-EMULATOR.md` 第 36 轮、
  `emulator/final-notification-click.log`。
- **AAB 安装路径补齐（第 37 轮）**：官方 bundletool 1.18.3 对最终
  universal AAB `276B2643…3A67` 执行 `build-apks --mode=universal`
  （debug keystore 冒烟签名）成功，生成 universal.apk 370,956,852 bytes
  SHA-256 `4866C063…3CCE`；v2 验签+16KB zipalign 通过；API37/16KB 模拟器
  `adb install -r` Success、COLD 972ms/pid2785、无 DEBUGGABLE、无 FATAL，
  约 40s 后截图 31 显示机器页（host-lab 6ms Direct）。关闭“AAB 未安装”
  边界；Play 分发、device-specific split APK 与生产签名仍未验证。证据
  `emulator/final-aab-bundletool-smoke.log`、`verification-aab-bundletool.txt`。
- **最终 release arm64 交互终端复验（第 38 轮）**：在最终
  `khor-android-release-test-arm64.apk`（`7F13CE0E…B17A`，R8，无
  DEBUGGABLE，pid9467）真实点现有 `powershell.exe (base)` 会话 → 点终端
  内容区 (450,1500) → 华为 IME 弹出（`mInputShown=true`）→ adb
  `input text 'echo%sKHOR_FINAL_INPUT_OK'` + Enter → 终端出现真实输出
  `KHOR_FINAL_INPUT_OK` 与新提示符（截图 64、`final-release-terminal-input.log`），
  无 FATAL；补齐最终 release 包“交互式输入→执行→输出”核心链路（第 35
  轮为只读附着）。输入经 adb 注入非人工软键盘/中文组字，仅一条 echo；
  其余迁移/发布缺口不变。
- **AAB split 安装路径补齐（第 39 轮）**：bundletool 1.18.3 对最终
  universal AAB 默认 split 模式 `build-apks` exit0（APKS 1,118,040,484
  bytes，debug cert），`install-apks --device-id=emulator-5556
  --adb=... --timeout-millis=180000` exit0；API37/16KB 模拟器 `pm path`
  显示 4 个已安装 split（base、split_config.en、split_config.x86_64、
  split_config.xxhdpi）；force-stop 冷启动 COLD 1171ms/pid3184、无 FATAL、
  约 40s 后截图 32 机器页 host-lab 6ms Direct。仍非 Play 分发/生产签名，
  真机 HarmonyOS split 安装未测；证据 `emulator/final-aab-split-smoke.log`、
  `verification-aab-splits.txt`。
  见 `ANDROID-NATIVE-PAGES-PLAN.md` 的“实施进展”。

## 阶段 A：真机验收与 P0 修复（立即，约 1–2 天）

**目标**：在真实 HarmonyOS 上把“能启动”推进到“核心流程可用”，建立
真机缺陷清单，不先开发新功能。

1. **Smoke 验收矩阵**（debug arm64）：
   - 冷/热启动、会话列表、与 `host-lab` 的 Direct/中继路径、同步、
     远程终端（PowerShell/CMD 回显）、会话断开恢复；
   - SAF 目录/单文件、复制进度通知/取消、低磁盘错误、文件导出与 `file://`
     链接、系统分享、外部浏览器；
   - 通知允许/拒绝、通知点击、权限弹窗生命周期（`scan_ui_begin/end`）、
     相机权限/真实扫码、Baidu 华为输入法的中文组字；
   - 系统返回键、软键盘、横竖屏/挖孔、后台 30 秒/5 分钟/锁屏、飞行模式
     与 Wi-Fi 切换、进程被杀后的持久化；
   - 记录 cold/warm 启动耗时、内存、ANR、崩溃、`_mcp_worker` 计数。
2. **真机专项排查**：
   - 手机机器列表显示“中继 ~1.2–3 s”、宿主机/Web face 显示“直连”
     的差异：确认是路径切换延迟、IPv6/局域网不可达还是单纯的测量差异；
     若同一 Wi-Fi 仍走中继，记录并分析 iroh/防火墙/AP 隔离。
   - 华为安装流程：风险提示 → AppGallery 风险页 → HMS“找回密码/设置新
     密码”界面（未改账号，按返回退出后安装成功）。把这条流程写进真机
     安装说明，避免后续误操作账号；不要保存/输入用户的华为账号密码。
3. **出口标准**：真机验收报告（截图 + logcat + 设备/APK 哈希）完成；
   P0（崩溃、无法启动、无法配对、数据损坏、通知/权限误挂起）清零；
   P1 缺陷有明确处置或挂账。

## 阶段 B：release 真机验证与分发硬化（与 A 后半并行，约 1–2 天）

1. 安装 `release-test-arm64.apk`（R8，Debug keystore），复验阶段 A
   的核心路径；重点验证 R8 后 `KhorFilesPlugin`、通知/分享/SAF、
   WebView 加载与 `_mcp_worker` 行为。
2. 验证 debug→release（同 debug 签名）升级是否保留身份/配对/设置。
3. 本轮真机为 4 KB 页；保留 16 KB 对齐，但不要把它说成 16 KB 真机验证。
4. 生产分发准备：由用户保管的生产 keystore、arm64+x86_64 的 AAB、
   Play/GitHub Release 渠道决策、版本号/变更记录/权限说明；托管 CI
   （GitHub hosted runner）实际跑通。
5. **出口标准**：release arm64 在真机通过核心验收；升级不丢数据；
   可复核的签名/AAB/CI 产物与记录。

## 阶段 C：内嵌网页/借网（最大产品缺口，约 3–5 天，分三段）

> 具体文件/函数级设计见
> [ANDROID-NATIVE-PAGES-PLAN.md](ANDROID-NATIVE-PAGES-PLAN.md)。

前置事实：三轮探针已确认 `ProxyController` 进程级代理、主界面 IPC 不受
影响、真实 borrow 的 HTTP/HTTPS/302/POST 可用；Chromium 对 `127.0.0.1`
默认绕过代理，需复用 `khor_gui_core::web::hold_loopback`。**`pagesHere`
仍为 false，不能直接把开关打开。**

### C1. 前端“一次一个出口”结构（先做，独立可回归）

- 把目前按标签的 borrow/exit 提升到落点级：一屏只有一个出口，所有标签
  共用；换出口时重载全部页面，禁止后台标签静默走错网。
- 出口选择器、页面重载、保留/释放租约的 UI 行为与 iOS/桌面规则对齐；
  在没有 native-pages 时保持 `pagesHere=false`。
- 出口标准：桌面/模拟器回归通过，不改变现有无页面路径的行为。

### C2. Android `native-pages` 插件 MVP

- 独立 Kotlin 插件（与 `native-files` 分工）：子 WebView 覆盖层、几何
  `move_page`、`hide/show/close`、`open_page` 的 borrow 生命周期、
  `ProxyController` 单出口、`hold_loopback`、页面加载失败态。
- 最小事件/状态：`page:went`、`page:title`、页面 steps/back-forward、
  系统返回键、IME/键盘几何。
- 安全边界：只接受必要页面消息，校验来源/main frame/tab 代次；外部页面
  不得注入 Tauri 通用 IPC；页面 shim 注入（`page_shim.js`）。
- 出口标准：可在 feature flag 后打开单页并关闭；`pagesHere` 仍默认 false。

### C3. 完整语义与真机验收

- deck/sheet/ground、下载/上传、弹窗、通知/分享与原生页面协调；
  Cookie/localStorage 不跨出口；WS/WSS、切换出口重载、关闭标签/Activity
  重建后的租约释放；两台机器同名域名/同端口测试；真机华为 WebView 114
  与 API 37 模拟器复验。
- 只有 C1–C3 全部通过后才恢复 Android `pagesHere=true`，并更新
  `docs/ANDROID-NEXT.md` 的出口结论。
- **出口标准**：借网页面在真机可用，切换出口不会静默走错网，无页面泄漏
  Tauri IPC；否则保留 `page-needs-desktop` 拒绝路径。

## 阶段 D：可靠性与旧系统矩阵（C 并行/之后，约 2–4 天）

1. SAF：in-app 进度 UI（通知权限被拒时的替代）、低磁盘失败路径实测、
   大目录在预算边界的行为；拖拽/复制进度更平滑。
2. 通知：点击回会话、拒绝后再次请求策略、渠道/声音/免打扰；与阶段 A
   的真机结果对齐。
3. 后台：评估 dataSync 前台服务/`push_grace` 等价宽限，覆盖后台传输；
   在华为省电策略下实测存活/恢复时长。
4. 相机：真实扫码（对 QR 视角/对焦/取消/拒绝），中文 IME 横竖屏/挖孔。
5. 旧系统/WebView 矩阵：API 24–29 或更新的 Android 10 + 可用 WebView；
   HarmonyOS 4.2/华为 WebView 114 作为真实基线记录。
6. 手机本地 Khor Agent/MCP worker：明确产品边界；若需要，改为进程内
   worker 或原生 helper，不再依赖 `current_exe()` 重入。

## 阶段 E：最终验收与发布（约 1 天）

- 统一重建全部产物（不能出现代码/产物哈希漂移）；真机 debug + release
  回归清单；审计 `tsc`、`mobile:static`、YAML、apksigner、zipalign、
  `artifacts/` 证据索引；清理测试设备上的临时测试数据。
- 更新 `docs/ANDROID-ACCEPTANCE.md` 与真机记录；明确仍未完成的阻塞，
  不把探针/模拟器结果写成真机通过。

## 优先级与并行建议

1. **A → B**：先利用现有真机把核心流程和 release 打通，尽早发现
   HarmonyOS/华为安装/WebView 114 的特有问题。
2. **C1 可立即安排**（不依赖真机），然后 C2/C3；C 是完整迁移的最大
   产品缺口，但不能绕过“一次一个出口”的前置改造。
3. **D** 中 SAF/通知/后台与 A/B 的真机结果强相关，按缺陷优先级插入。
4. **E** 在所有阶段结束后做一次统一重建与证据审计；任何新增 Android
   代码变化都要重跑相关真机/模拟器用例。

## 当前真机立即可做的 5 件事

1. 在 debug arm64 上走会话同步、远程终端、SAF、通知、返回/后台、键盘
   这几条核心路径并记录截图/logcat。
2. 核实手机“中继”和宿主/Web face“直连”的路径差异。
3. 安装 release arm64 并做同套 smoke；再验证同签名升级保留身份。
4. 把发现的 P0 修掉，形成真机缺陷清单；不要同时开始 native-pages 实现。
5. 进入 C1：先设计/实现前端“一屏一个出口”结构并做桌面回归。
