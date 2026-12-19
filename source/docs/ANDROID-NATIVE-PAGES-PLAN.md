# Android native pages / 借网：实现设计（2026-12-15，待实施）

> 范围：把 Android `pagesHere=false` 推进到真正的 `native-pages` 实现。
> 这是路线图阶段 C；**当前尚无 Android native pages 产品代码**。本文基于
> 724181514 的代码侦察，把 C1/C2/C3 拆成能落地的第一片。探针结论和
> 接口细节见 `ANDROID-NEXT.md`、`ANDROID-ROADMAP.md`。

## 实施进展

- **第 32 轮最终产物重建（当前状态）**：旧 `4f8902407` 最终产物归档到
  `artifacts/android/previous-4f8902407/`；从 main HEAD `218ae7137`
  （代码 `9fe159c69`，含 C1–C4）以**默认 flag OFF**重建 6 个最终包
  （debug/release arm64 与 x86_64、universal APK/AAB），AS 构建与验证
  见 `artifacts/android/final-rebuild.log` 及 `verification-*.txt`。
  最终默认构建中 `singleExitPages`/`pagesHere=false`（Android 不提供
  浏览器入口）；C1–C4 只在实验 flag debug 包验证。最终 debug arm64
  （266,050,049 bytes `D75C137D…7ED4`）真机冷启动 COLD545ms pid1787、
  release-test arm64（186,008,764 bytes `7F13CE0E…B17A`，debug cert）
  覆盖安装冷启动 COLD227ms pid4827，flags 无 DEBUGGABLE；会话/机器页
  正常且无浏览器入口（截图 60–62）。x64/universal/AAB 仅静态验证，未在
  模拟器重跑；release 仍是 debug keystore 冒烟签名，无生产签名/Play/CI。
- **C1a（已完成，仅核心/测试；尚未接 UI，`pagesHere` 仍 false）**：
  - 新增 `src/lib/page-exit.ts`：`PageExit`/`PageExitSnapshot`/
    `PageExitBroker`（串行 switch、epoch 递增并在切换开始即失效旧出口、
    `allows(epoch,exit)`、同出口 no-op、失败置 `exit=null`/`error`）与
    `pageExitOf(device)`、`samePageExit`。
  - `src/views/held.ts`：`RetentionOwners.clear()`；`dropSession` 去重并保留
    in-flight promise；新增 `livePages()`、`closeAllPages()`（清空 page
    owner、等待每个 close；close 失败 rethrow）与 `dropAllBorrows()`（清空
    borrow owner/open、等待去重后的 drop 全部 settle）。
  - 新增 `scripts/check-page-exit.mjs`（`npm run page-exit`，已加入
    `test:unit`）：6 组回归覆盖映射、发布/no-op、epoch 失效、close→drop→
    retarget 串行与非重叠、close 失败阻断 drop/retarget、retarget 失败不再
    允许旧出口、真实 held ledger 通过 broker 的整合。
  - 验证：`node scripts/check-page-exit.mjs` 通过；`check-page-retention.mjs`
    10/10；`tsc --noEmit` 通过；`check-mobile.mjs --static-only` 通过。
  - 未做：把 broker 接入 `BrowserPane`/`PageField`/`BrowseLanding`/`App`/
    `SessionContent`；未新增 React hook/feature flag；产物未重建。
- **C1b（已完成 landing-only 接线，flag 默认关闭；未真机/模拟器运行）**：
  - `here.ts` 新增 `singleExitPages`：仅 Android app 且
    `VITE_KHOR_ANDROID_PAGES=1` 才为 true；`pagesHere` 仍 false。
  - 新增 `lib/page-exit-wiring.ts`：单例 `pageExit`（deps = held 的
    `closeAllPages`/`dropAllBorrows` + 顺序 `retargetPageTabs`）、
    `usePageExit()`（useSyncExternalStore）、`switchPageExitFor(device)`。
    `page-exit.ts` 增加纯函数 `planPageTabRetarget`（page kind 全部 + content
    kind 仅 `view=page`，已在目标的跳过）及测试。
  - `BrowseLanding.tsx`：共享 exit 初始化/纠正（从当前 tab/上次机器/本机
    选一个，或把 CLI 写入的旧设备 tab 拉回已定出口）；`machine` 在单出口
    模式来自 broker；新增 `chooseExit`，两条 PageField 的 `onGo`/`onMachine`、
    `pickMachine` 都先 `switchPageExitFor` 再 `tabs.goTo`；narrow 的
    “默认上次机器”仅非单出口时执行。
  - `PagesKind.tsx`：单出口模式下 `useBorrowsHeld` 不再 `releaseBorrows`
    （broker 独占 borrow 账本）；`BrowserPane.tsx`：单出口模式进入 effect
    前和 `openNativePage` resolve 后都用 `pageExit.allows(epoch,exit)` 校验，
    过期则 `closeNativePage(tab)` 不保留；effect 依赖 epoch，切换会自动
    重开当前页。
  - 验证：`check-page-exit`、`check-page-retention` 10/10、`tsc --noEmit`、
    `check-mobile --static-only` 通过；主仓库路径含 `#` 不能直接跑 Vite，
    在 worktree `F:\khor-release` 用 `TAURI_ENV_PLATFORM=android
    VITE_KHOR_ANDROID_PAGES=1 vite build` 成功（47.44s）。
  - **尚未接**：`App.tsx` 的 `openUrlMain`/`OPEN_URL_EVENT`/`openContent("page")`
    等外部入口、`SessionContent`/`MachineWeb` 的页面 surface（单出口模式下
    它们的 BrowserPane guard 会因 exit 不匹配而拒绝，不会误走旧 proxy）；
    未做 React 运行时/设备测试；无 C2 插件；产物未重建。
- **C1c（已完成外部入口与 content 页面的单出口路由，flag 默认关闭）**：
  - `App.tsx`：`openUrlMain` 在 `singleExitPages` 下先按目标设备
    `await switchPageExitFor(target)`，成功后统一走 browser landing 并
    `openTab("page", target.id, url, source)`；不进入每标签独立出口的
    column 路径。`openUrlRef.current` 的所有 URL 入口（终端链接/事件、
    recent、pin 等）都改走这里；`openContent("page", ...)` 也重定向到
    `openUrlMain`，不再创建 session 内的独立出口 page tab。
  - `SessionContent.tsx`：仍可显示已存在的 content page tab，但
    BrowserPane 的 device/machine/here 改取 broker 共享 exit；单出口模式
    跳过 `releaseBorrows(..., "content")`；browser navigation/history 仍用
    tab id。`MobileContentPage`/picker 的新 page tab 创建由 App 入口重定向。
  - `MachineCard.tsx`：`singleExitPages` 时不显示「借它的网」verb，避免进入
    独立 owner 的 `MachineWeb`；其 BrowserPane guard 仍是最后一道拒绝。
  - 回归：`check-page-exit`、`check-page-retention` 10/10、`tsc --noEmit`、
    `check-mobile --static-only` 通过；worktree（VITE_KHOR_ANDROID_PAGES=1）
    `vite build` 成功（42.47s）。**未做**组件/浏览器运行时测试、设备测试；
    MachineWeb 若由非 UI 状态强制打开仍会被 guard 拒绝；无 C2 插件，
    `pagesHere` 仍 false，产物未重建。
- **C2a（已落地最小 Android 原生页面骨架并真机 smoke，debug only；
  pagesHere 仍 false）**：
  - 新 crate `apps/gui/native-pages`（`tauri-plugin-khor-pages`，Kotlin
    `cloud.khor.pages.KhorPagesPlugin`）：Rust 注册 Android 插件；命令
    `openPage/movePage/hidePage/showPage/closePage`；`build.rs` 自动接入
    Gradle，插件模块加 `androidx.webkit:webkit:1.14.0`；根 Cargo.toml/
    Cargo.lock、src-tauri/Cargo.toml 与 lib.rs 注册已接。
  - Kotlin：覆盖层加入主 WebView 的父 ViewGroup；每个 tab 一个独立
    `WebView`，无 Tauri JS bridge；JS/DOM storage 开，file/content 访问关；
    只允许 http/https 顶层导航（拒绝 khor 内部 host）；拦截 file/content/
    android.resource 子资源； borrowed 页尝试 document-start 注入 shim。
    `ProxyController` 串行安装/清理（`http://<borrow.addr>`）；不同 exit
    的页面请求被拒绝；最后一个 borrowed 页 close 后清 proxy 再 resolve。
    `openPage` 同 tab+同 proxy 复用（只 URL 变化才 load），位置按 CSS px ×
    density；hide/show/close 更新可见性/焦点/销毁；当前尚无标题/历史/
    navigation 事件与返回键接线。
  - Rust：`src-tauri/src/android_pages.rs` 保存每 tab 的 `LoopbackLease`，
    close 时释放；lib.rs 的移动端 `open_page` 加 Android 分支：
    borrow→校验 URL/origin→`hold_loopback`→as_a_browser/UA→PAGE_SHIM→
    plugin open；失败时释放 lease 并 drop borrow；`move/hide/show/close_page`
    调插件；`page_step/page_steps/page_deck/page_ground/page_sheet` 的
    Android 事件/历史仍未实现（no-op/None）。
  - 验证：`cargo check --target aarch64-linux-android -p khor-gui` 通过；
    `cargo-tauri android build --debug --apk --target aarch64` 的 Rust 编译
    成功（4m26s，末尾仅 Windows symlink 步骤失败，已知环境限制）；手工
    复制/剥离 `.so` 后 `gradle assembleUniversalDebug ... -x rustBuild...`
    **BUILD SUCCESSFUL（32s）**，含新插件 Kotlin 编译。
  - 真机 smoke（debug arm64 `c2-smoke/khor-android-c2-debug-arm64.apk`，
    265,984,513 bytes，SHA-256 `F0801B9A…FCB6`，v2 signed + 16KB aligned）：
    临时关 ADB 安装监控后 `adb install -r` 成功并恢复开关；数据/配对保留；
    force-stop 后冷启动 **560ms**、pid 18521，无 FATAL。经 CDP 直接调 native
    命令：`open_page`（direct，`https://example.com/`）返回 `{"session":"",
    "addr":""}`，`show_page` 后真实覆盖层显示网页（28）；`move_page` 后位置/
    大小更新（29）；`hide_page` 后主界面恢复（30）；再次 show、`close_page`
    后覆盖层消失、进程仍 18521、无 FATAL（31 + `c2-plugin-smoke.log`）。
  - 该 smoke 的边界：**仅 debug、仅 direct exit**；borrow/proxy/loopback
    路径当时未运行验证；未测导航事件/标题/历史/返回键/IME/错误/权限/下载/
    弹窗/生命周期；未启用 `singleExitPages`（pagesHere 仍 false）；最终
    release artifacts 未重建。
- **C2b（第 19 轮，borrow→loopback→proxy 真机 smoke，debug only）**：
  - 修 `a5b0f2174`：真机首次用 `machine:"host-lab"` 调 `open_page` 报
    `page proxy must be an http loopback address`。原因：`borrow.addr` 是
    `host:port`（如 `127.0.0.1:34937`），无 `http://` 前缀，而 Kotlin 校验
    要求前缀；Rust 失败路径已正确 drop borrow/lease。现 Kotlin 兼容去掉
    可选 `http://`，仅接受 `127.0.0.1|localhost|[::1]:port`，再用
    `ProxyConfig.Builder.addProxyRule("http://$proxy")`。
  - 重打包 debug arm64（265,997,122 bytes，SHA-256 `316B662D…8D17`，
    v2 + 16KB 对齐；存于 `artifacts/android/c2-smoke/`），临时关 ADB 安装
    监控重装（21:24:02 成功），恢复开关 ON，配对被保留，新 pid `27201`。
  - 在 PC（host-lab 本机）用 Node 起 `127.0.0.1:8765` marker 页面
    `KHOR C2 LOOPBACK OK / served by host 127.0.0.1:8765`。经 CDP 直接调
    native：`open_page(tab=c2-borrow, machine=host-lab,
    url=http://127.0.0.1:8765/, at={x:20,y:120,w:380,h:600})` →
    `{"session":"borrow/2adc65f38aa823b3","addr":"127.0.0.1:34937"}`；
    `show_page` 后覆盖层**真实显示该 host 页面**（`32-c2-debug-borrow-loopback-ok.png`），
    无 FATAL/proxy/loopback 错误；`close_page` 返回 ok 后覆盖层消失
    （`33-c2-debug-borrow-closed.png`，223,707 bytes），进程仍存活，HTTP
    server 已停止，临时文件清理。证据 `real-device/c2-borrow-smoke.log`。
  - 仍然只验证了 **debug + CDP 直接调 native 命令**；前端 `singleExitPages`
    与 `pagesHere` 未启用，未走完整 UI broker 流程；只验证了 host loopback
    来源（非 loopback 外部站点经 proxy 的行为、导航/历史/返回/IME/错误/
    Activity 重建/cookie 隔离仍未验证）；最终 release artifacts 未重建，
    手机现停在 `316B662D…8D17` debug arm64。
- **C2c（第 20 轮，启用实验 flag，完整 Khor UI 单出口流程真机通过）**：
  - `here.ts`：`singleExitPages`（Android app + `VITE_KHOR_ANDROID_PAGES=1`）
    现在使 `pagesHere=true`；默认/最终构建仍为 false，无变化。提交
    `32b2f037b`。以该 flag 重建 debug arm64（Vite 47.93s、Rust 1m18s、
    Gradle 7s；实验 APK 495,066,911 bytes / `05E90D95…7C7C`，因 worktree
    增量打包体积偏大，**未归档、非最终产物**；v2 签名与 zipalign 通过）。
  - 真机（pid 10080，冷启动 514ms，无 FATAL）：Khor 的 更多 → 浏览器可用；
    新建页面 tab 后 broker 自动把空 tab 归到本机 EBG-AN00；用真实 adb 输入
    `http://127.0.0.1:8765/` 并 Enter 打开原生页面。随后点 DOM 页 pill
    进入编辑、点机器头像弹出 chooser（EBG-AN00 本机 / DESKTOP-9LUBJNL /
    host-lab），选择 **host-lab** → broker 关旧页面、切 exit、重定向 tab，
    原页面以 host-lab 借网重新打开并真实显示 PC 的
    `KHOR C2 LOOPBACK OK / UI flow via host-lab 127.0.0.1:8765`
    （`34-c2-ui-borrow-hostlab.png`，pill 头像变成 host-lab）。
  - 再切回 **EBG-AN00 本机**：页面以 direct 重新打开，因手机
    localhost:8765 无服务显示 `ERR_CONNECTION_REFUSED`（
    `35-c2-ui-switch-local-direct.png`）；再切回 **host-lab**：marker 页面
    恢复显示（`36-c2-ui-switch-hostlab-again.png`），验证了 broker 的
    close→drop→retarget + clear/set proxy + borrow/loopback 重装循环；
    全程 pid 10080、无 FATAL/KhorPages 错误。之后经 UI 删除测试 tab，
    marker server 停止、临时文件与 CDP forward 清理。
  - 边界：实验 debug、仅 host loopback marker 页面（未测非 loopback 外部
    站点经 proxy）；页面标题/URL 变化/历史事件/返回/重新加载/IME/错误 UI/
    权限/弹窗/下载/上传/cookie 隔离/Activity 重建仍缺（当时没有 title/
    导航事件）；`singleExitPages` 仍为构建期实验开关，最终 release
    artifacts 未重建。
- **C2d（第 21 轮，页面 title / URL 变化 / 历史步骤事件与前进后退真机通过）**：
  - Kotlin `KhorPagesPlugin`：`WebChromeClient.onReceivedTitle`（不是
    WebViewClient）发 `title`；`WebViewClient.onPageFinished` /
    `doUpdateVisitedHistory` 经 `reportUrl`/`reportSteps` 去重后发 `went`、
    `steps`（`"00".."11"`）。回调只在 `records[tab]?.view === view` 时发；
    `nativePageEvent(tab,kind,text)` 为 external JNI。新增命令
    `pageSteps`（返回 present/back/forward）与 `pageStep`
    （back/forward/reload/retry/pass/stop）。
  - Rust `tauri-plugin-khor-pages`：新增 jni 依赖；导出
    `Java_cloud_khor_pages_KhorPagesPlugin_nativePageEvent`，用 setup 时捕获的
    `AppHandle` `emit_to("main", "page:title"/"page:went"/"page:steps",
    {tab,text})`；新增 `steps`/`step` wrapper。`src-tauri/src/lib.rs` 的
    Android `page_steps`/`page_step` 接上（desktop/iOS 分支不变）。
  - 真机修复的 UI 竞态（`996d2245a`）：`page:went` 先于 `page:title` 到达时，
    title 回调读取旧 render 的 `tabs.current.path` 会把刚更新的 URL 写回旧
    path（观察到 title=SECOND 而 url 仍 `/`）。BrowseLanding 新增乐观
    route ref，`routePlace`/`routeTitle` 互相读取最新 path/title。
  - 验证：`cargo check --target aarch64-linux-android -p khor-gui` 通过；
    实验 debug（`VITE_KHOR_ANDROID_PAGES=1`，Vite ~48s + Rust 56.96s +
    Gradle 6s；APK 495,064,351 bytes / `B7387B2F…BCB1`，非最终产物）装在
    真机 pid `16304`、冷启动 566ms、无 FATAL。两页 host marker
    （`/` title `KHOR_MARKER_HOME`，`/second` title `KHOR_MARKER_SECOND`）：
    实点链接后 `tabs_list` url/title 同步为 `/`+HOME；实点页面历史后退 →
    `/second`+SECOND，`page_steps` `{back:false,forward:true}`；点前进 → 回
    `/`+HOME。CDP 旁听原生事件流确认 `page:went`/`page:steps`/`page:title`
    经 JNI→Rust→main 送达；`tabs_list` 显示真实网页 title（窄 deck 仍按设计
    显示 host，tab 行保存 title）。证据 `real-device/37–38` 与
    `c2-page-events-history.log`。
  - 边界：仍仅实验 debug + host loopback marker；未测非 loopback 外部站点
    经 proxy；尚无 `page:navigation`/`page_state` 的 loading/error/failed/
    retry 反馈（只有 title/went/steps），也未测 stop/IME/权限/弹窗/下载/
    上传/cookie 隔离/Activity 重建/系统返回键；最终 release artifacts 未
    重建，手机现停在实验 debug `B7387B2F…BCB1`（pid 16304）；ADB 安装监控
    ON、测试 server/临时文件/forward 已清理。
- **C2e（第 22 轮，导航 loading/failed/retry/recovery 状态真机通过）**：
  - Kotlin：`onPageStarted`→`begin`、`onPageCommitVisible`→`commit`、
    `onPageFinished`→`finish`、`onReceivedError`（仅 main frame）→`fail`
    JSON（url/code/description）、`pageStep(stop)`→`cancel`。
  - Rust `native-pages`：新增 `TabNav` 状态表与 `page:navigation` 发射
    （`PageNavigationState`：view/navigation/revision 十进制、phase、estimate、
    requested_url/url/exit/proxied/error）；`page_state` Android 读该快照；
    open 时发 opening，finish 时 estimate=1，fail 构造
    domain `android.webkit.WebViewClient` 的 `PageNavigationError`。
  - 真机暴露并修复：第一版每次 close/reopen 把 view/navigation/revision 重置
    为 1，前端 `loading-rule` 保留上个已接受的 Finished revision，忽略新
    Opening/Started/Failed，导致失败 UI 不出现；`921f40622` 改为全局单调
    AtomicU64 递增并在 Failed/Cancelled 时屏蔽 Chromium 错误文档的
    title/went/steps。
  - 验证：最终实验 debug（`b4d10acf1`+`921f40622`，`VITE_KHOR_ANDROID_PAGES=1`；
    APK 495,098,655 bytes / `DDCFD87C…254C`，非最终产物）真机 pid `11754`、
    冷启动 530ms、无 FATAL。host-lab slow 路由（2s 延迟）事件流为
    opening rev1 → started rev2 → went/steps/title → finished rev3；切到本地
    EBG-AN00 后实际显示失败 UI（`data-page-failed` =
    `net::ERR_CONNECTION_REFUSED` + `重试`，`data-page-retry` 存在，截图 39）；
    点触重试 → started nav6/rev7 → failed nav6/rev8；再用机器 chooser 切
    host-lab → opening view9/nav10/rev11 → started rev12 → went/steps/title →
    finished rev13；DOM failed=null、retry=false、tabs device=host-lab、
    url `/slow`、title `KHOR_SLOW_OK`、原生页显示 SLOW LOAD OK（截图 40），
    `page_state` 返回 finished 快照；点 reload 后新 state 为 navigation14/
    revision16 finished，无 FATAL。证据 `real-device/39–40` 与
    `c2-navigation-state.log`。
  - 边界：仍仅实验 debug + host loopback marker；错误原因直接显示英文
    `net::ERR_*`，Chromium 原生错误页仍显示在 DOM 失败 deck 后面；retry 在
    仍拒绝的 URL 上验证，stop/loading 视觉、非 loopback 外部站点经 proxy、
    系统返回键、IME、权限/弹窗/下载/上传、cookie 隔离、Activity 重建未测；
    最终 release artifacts 未重建，手机现停在实验 debug `DDCFD87C…254C`
    （pid 11754）；ADB 安装监控 ON，测试 server、tab、临时文件与 forward
    已清理。
- **C2f（第 23 轮，非 loopback 代理 + HTTPS + 系统返回键真机通过）**：
  - **外部代理**（实验 debug `DDCFD87C…254C`，pid 11754）：电脑 Ethernet
    `192.168.3.7`，手机 wlan0 `192.168.1.106/24`。Node marker server 绑定
    `0.0.0.0:8765` 并记录 `socket.remoteAddress`。UI 新建 tab（默认
    host-lab）输入 `http://192.168.3.7:8765/ext`：tabs_list 为
    url `.../ext` / title `KHOR_EXT_PROXY_OK` / device host-lab，failed=null；
    server 日志显示请求源为 **192.168.3.7（host 自身 LAN 地址）而非手机
    192.168.1.106**，证明非 loopback URL 也由 host 侧 borrow proxy 发起
    （截图 41）。接着同 UI 输入 `https://example.com/`（新 tab、host-lab）：
    8 秒后 tabs_list url `https://example.com/`、title `Example Domain`、
    device host-lab、failed=null；截图 42 为真实 example.com 页面，logcat
    无 FATAL/ERR_TUNNEL/ERR_PROXY。HTTPS CONNECT 经 borrowed proxy 可用。
  - **系统返回键**（提交 `235e7503a`，仅 Kotlin `KhorPagesPlugin`+
    `MainActivity`；Gradle 增量 9s；实验 debug `87E7F65B…D937`，
    495,098,655 bytes，v2 签名+zipalign 通过，未归档）：插件 companion 保存
    active 实例，`handleSystemBack()` 只在可见原生页 `canGoBack()` 时调用
    `goBack()` 并返回 true；MainActivity 的 `handleOnBackPressed` 先问它，
    false 才走原有 `window.__khorAndroidBack`。真机 pid `21887`、冷启动
    523ms、无 FATAL：host-lab 两页 LAN marker（`/ext` → `/ext2`），实点
    EXT NEXT PAGE 后 tabs `/ext2`+`KHOR_EXT_TWO`、steps back=true；按系统
    BACK → 同 pid/MainActivity 前台，tabs 回 `/ext`+`KHOR_EXT_PROXY_OK`，
    steps `{back:false,forward:true}`（截图 43），server 再次收到 `/ext`
    请求（源 192.168.3.7）；再按一次 BACK（页面已无可回退）→ 回落到应用
    DOM 返回，显示浏览器 tab 列表（截图 44），同 pid 未退出。
  - 边界：仍仅实验 debug；HTTP LAN 有 server 端源地址证明，HTTPS 只据真实
    页面/title/device 判断（未独立抓包）；错误英文/Chromium 错误页、IME/焦点、
    cookie 隔离、弹窗/下载/上传/权限、WS/WebRTC/QUIC、Activity 重建/进程
    死亡清理仍未做；最终 release artifacts 未重建；手机现停在
    `87E7F65B…D937`（pid 21887）；ADB 监控 ON，server/tab/临时文件/forward
    已清理。证据 `real-device/41–44` 与 `c2-external-proxy-system-back.log`。
- **C2g（第 24 轮，原生页面 IME/焦点真机验证通过；无需改代码）**：
  - 实验 debug `87E7F65B…D937`（pid 21887）上，PC LAN Node server 提供
    `KHOR IME TEST` 表单（input + SHOW VALUE 按钮），UI 经 host-lab 打开
    `http://192.168.3.7:8765/form`（tabs title KHOR IME TEST，failed=null）。
  - 真实 adb 触摸 input(540,550)：Android 调起 `com.baidu.input_huawei/
    .ImeService`，`dumpsys input_method` `mInputShown=true`、
    `mIsInputViewShown=true`；截图 46 可见百度/Huawei T9 键盘打开、原生页
    input 位于键盘上方可用。`adb input text KhorIME123` 实际进入原生
    WebView；点 SHOW VALUE 后键盘收起（mInputShown=false）且页面显示
    `VALUE:KhorIME123`（截图 47）。这验证了独立原生 WebView 的输入焦点与
    IME 文本输入。
  - 焦点/返回交互：再次点 input（IME 显示）后按系统 BACK → 仅键盘收起
    （mInputShown=false），同 pid 21887 前台，tabs 仍 `/form`、
    `KHOR IME TEST`，原生页未关闭；说明 IME 优先消费返回键。
  - 观察：主 WebView 的 `innerHeight` 在 IME 打开时保持 918 CSS 未缩小，
    但键盘覆盖区间上方原生页与输入框仍可用；底部字段的 adjustResize/滚动
    避让未单独实测；未测试中文 IME 组合输入/密码/自动填充/隐藏页面后的
    焦点恢复。测试后 tab 删除、server 停止、临时文件/forward 清理，
    ADB 监控 ON；手机仍在该实验 debug、pid 21887。证据 `real-device/45–47`
    与 `c2-ime-focus.log`。
- **C2h（第 25 轮，失败时隐藏 Chromium 错误页 + Android 错误本地化 + 恢复）**：
  - 提交 `09fd8e38b`：Kotlin `PageRecord.failed`；main-frame
    `onReceivedError` 标记 failed 且把原生 WebView 设 `INVISIBLE`（DOM 失败
    deck 保留）；`onPageStarted` 清 failed 并在 `visible` 时恢复
    `VISIBLE`；`showPage` 对 failed 记录保持隐藏；`openRecord` 重新打开失败
    记录时 reload。前端 `page-fail.ts` 新增
    domain `android.webkit.WebViewClient` 映射：-2 host、-6/-7 connect、
    -8 timeout、-11 TLS、-3..-5/-9/-10/-12..-16 blocked；原始
    `net::ERR_*` 留在 detail。
  - 验证：worktree flag debug（Vite+Rust 55.21s + Gradle 7s；APK
    495,098,655 bytes / `FDE092BC…F158`，v2 签名+zipalign 通过，未归档、
    非最终产物）；22:16:35 重装成功（ADB 监控临时 OFF 后恢复 ON）；数据
    保留；冷启动 537ms、pid `10180`、无 FATAL。
  - UI：新 tab 切本机 EBG-AN00，真实输入 `http://127.0.0.1:59999/`（手机
    localhost 无监听）→ tabs title 空、url 保留；DOM body/`data-page-failed`
    = `127.0.0.1:59999 | 无法连接到服务器 | 重试`；截图 48 是干净浅色背景 +
    DOM 失败 deck，**没有 Chromium“网页无法打开”覆盖层/原始 ERR 文案**
    （detail 仍有原文）。随后 PC 起 `0.0.0.0:59999` marker
    （title `KHOR_RECOVER_OK`）；在失败页点 deck title→编辑，真实点机器
    头像（97,2263）→选 host-lab：broker 关闭失败页→切出口→重定向→借网
    重开；tabs url `http://127.0.0.1:59999/`、title `KHOR_RECOVER_OK`、
    device host-lab；DOM failed=null、retry=false；截图 49 显示
    `KHOR RECOVER OK`；无 FATAL。证据 `real-device/48–49` 与
    `c2-error-ux.log`。
  - 边界：仅实验 debug；仅实测 -6 connection refused 的映射与恢复，其他
    DNS/timeout/TLS/blocked 错误未逐一注入；子资源失败不变；IME 仅前轮
    顶部字段验证；cookie/storage 隔离、弹窗/下载/上传/权限、WS/WebRTC/QUIC、
    Activity 重建/进程死亡清理仍未做；最终 release artifacts 未重建；
    手机现停在实验 debug `FDE092BC…F158`（pid 10180）；ADB 监控 ON，
    测试 tab/server/临时文件/forward 已清理。
- **C3a（第 26 轮，跨出口 Cookie/WebStorage 泄漏实测 + 清库隔离实现）**：
  - **先证明泄漏**（`FDE092BC…`，pid 10180）：host-lab 借网打开
    `https://example.com/`，外部页目标写入 cookie
    `khorTest=fromHost`、localStorage `khorTest=fromHost`；经 chooser 切到
    本机 EBG-AN00（direct）重载后仍读到两者 → WebView 存储跨出口共享。
  - 尝试 1（`7d534c424` / `84104D21…`）：只对记录过的外部 origin 调
    `WebStorage.deleteOrigin` + removeAllCookies。cookie 清了，但
    localStorage 仍为 `fromDirect` → Huawei WebView 114 上 deleteOrigin
    没有清掉 example.com localStorage，不足。
  - 尝试 2（`2c0c1ad5c` / `45E0C8F2…`）：`WebStorage.deleteAllData()` 清全
    部 + 立即快照/恢复主应用 `tauri.localhost` 的 localStorage。外部已清，
    但主应用 `khor.test.pref` / `khor.page-machine` 变 null → 立即恢复被
    正在完成的 deleteAllData 吞掉，不可接受。
  - 最终 `63b39d3ce`：openRecord 在 `records` 为空（新页/新出口第一页）时
    先 purge：快照主 WebView localStorage（对象）；CookieManager
    removeAllCookies + flush、WebViewDatabase.clearFormData/
    clearHttpAuthUsernamePassword、WebStorage.deleteAllData；再用同一快照
    恢复（立即 + 250ms + 600ms 三次，等最后一次成功后才打开新页）；
    `clearCache(true)` 在下一个新建 WebView load 前执行。Rust/frontend
    沿用 `09fd8e38b`，Gradle-only 重建 4s；实验 APK 495,098,655 bytes /
    SHA-256 `11F670D3…3D18`，v2 签名+zipalign 通过，未归档/非最终；
    22:25:34 重装成功并恢复 ADB 监控 ON；冷启动 562ms、pid `28754`、
    无 FATAL。
  - 真机实测（外部页目标 CDP + 主目标 localStorage）：
    - 首次打开旧 tab 即清掉上一版本遗留的 example.com localStorage
      `fromDirect`（cookie/localStorage/keys 全空）；主 `khor.test.pref`
      = `keepme` 恢复；logcat restore attempt 0/1/2 snapshotLen 1289、
      result `"7/7"` 三次。
    - host-lab 下写 `khorHostOnly=secretHost` / cookie
      `khorHostCookie=fromHost`，主 `khor.test.pref=keepme2`；UI chooser
      切 direct EBG-AN00 后：tabs url/title/device 为 example.com /
      Example Domain / EBG-AN00；外部目标 cookie=""、localStorage null、
      keys=[]；主 `khor.test.pref=keepme2`、`khor.page-machine`=EBG id 保持；
      restore log snapshotLen 1404、result `"9/9"` 三次。
    - 反向 direct → host-lab：写 `khorDirectOnly=secretDirect` / cookie
      `khorDirectCookie=fromDirect`；切换后外部 cookie=""、localStorage
      null、keys=[]；主 testPref/machinePref 保持（machinePref 变 host-lab
      id）。证据 `real-device/c2-storage-isolation.log`（无新截图）。
  - 边界/取舍：实验 debug only；全量清 cookie 会影响同进程所有 WebView
    cookie（主应用目前不使用 cookie）；主应用 localStorage 非事务性隔离，
    850ms 重放窗口内并发写可能丢失；最后 native 页关闭后再开新页也会清
    （同一出口也保守登出）；IndexedDB/ServiceWorker/CacheStorage 未独立
    断言（依赖 deleteAllData），HTTP cache clearCache(true) 未独立测；
    Activity 重建/进程死亡、多标签同出口共享语义、下载/上传/弹窗/权限、
    WS/WebRTC/QUIC、生产 keystore/Play/CI 仍未完成；最终 release artifacts
    未重建；手机现停实验 debug `11F670D3…3D18`（pid 28754）。
- **C3b（第 27 轮，Activity 销毁清理 + 重建后插件重绑真机通过）**：
  - 背景/发现：用不在 `configChanges` 列表的 `font_scale 1.0→1.15→1.0`
    触发 Activity 重建时，Tauri `PluginHandle.loaded` 保持 true，
    `plugin.load(WebView)` 不会再调用；旧插件仍持有被销毁 Activity 的
    `mainWeb/host`，重建后打开页面卡在“正在通过 host-lab 的网络打开…”；
    修复前还观察到旧暴露的 `destroyed` guard 使 installProxy 回调提前返回、
    invoke 未 resolve。
  - 代码：`4b591a55b` 加 `onDestroy(activity)`（destroyed 标记、reject
    pendingOpens、清 waiting/records、remove/stop/destroy 所有原生 WebView、
    mainWeb/host 置空、异步 clearProxyOverride）；`25d053a77` 给插件
    Gradle 加 `androidx.appcompat:appcompat:1.7.1` 才能 override；
    `d02aad2c6` 加 lifecycle 日志；`680c3c975` MainActivity.onWebViewCreate
    调 `attachWebView`；最终 `aa2f11f72` 把 activity 改为 var，并在
    `onResume(activity)` 检测新 Activity 时查找其 decorView 第一个 WebView
    重绑（rebind 清 destroyed、更新 activity/mainWeb/host）。
  - 实验 debug：Rust/frontend 沿用 `09fd8e38b`，Gradle-only 重建 4s；
    APK 495,098,655 bytes / SHA-256 `380DE107…C3CD`，v2 签名+zipalign 通过
    （未归档/非最终）；22:37:10 重装成功、ADB 监控 ON、数据保留；冷启动
    531ms、pid `22581`、无 FATAL；font_scale 已恢复 1.0。
  - 真机：重建前 host-lab 打开 example.com（外部目标 Example Domain）；
    font_scale→1.15 时 logcat `Config is relaunching invisible activity`，
    `W onResume with a new Activity but no WebView found` → `I plugin
    rebound after Activity recreate; wasDestroyed=true`，旧 example.com
    目标消失、出现新可见主 WebView；再恢复 font_scale=1.0 又记录
    `activity destroy: pages=0 hadProxy=false` + 重绑日志。重建后在活动
    WebView 新建 tab 选 direct EBG-AN00，输入 `http://127.0.0.1:8765/afterrecreate`
    → tabs device EBG-AN00、title 空；DOM `无法连接到服务器`+`重试`；
    PC marker server 此时没有请求 → 旧 host-lab proxy override 未泄漏到
    新 Activity。随后 deck title→真实点 face(97,2264)→host-lab：7 秒后
    tabs url `/afterrecreate`、title `KHOR_AFTER_RECREATE`、device host-lab、
    failed=null；外部目标 title KHOR_AFTER_RECREATE（截图 50）；server
    日志才收到 `/afterrecreate`（host 侧 127.0.0.1）→ 重建后重新装 proxy
    与原生页均可用。
  - 清理：两个测试 tab 删除（浏览器空）、marker server 停止、临时截图/
    ui.xml 删除、CDP forward 移除、font_scale=1.0；ADB 监控 ON；手机停在
    实验 debug `380DE107…C3CD`、pid 22581、前台亮屏。证据
    `real-device/c3-activity-lifecycle.log` 与 50 截图。
  - 边界：仅实验 debug；只实测 fontScale 触发的重建（未逐项测其他未声明
    配置变化/Don't keep activities）；Tauri 在每次重建后保留旧的隐藏主
    WebView 目标（2→3 个，框架级泄漏，本插件未修）；rebind 选择新
    Activity decorView 的第一个 WebView（当前正确）；进程死亡/后台被杀
    恢复未在本轮验证；异步 onDestroy clearProxyOverride 的时序边界、
    C3a 存储隔离取舍、下载/上传/弹窗/权限、WS/WebRTC/QUIC、生产签名/
    Play/CI 仍未完成；最终 release artifacts 未重建。
- **C3c（第 28 轮，进程死亡后 stale borrow 清理 + 冷启动出口等待）**：
  - 基线（`380DE107…`，Round 27 的 pid 22581 在 host-lab 打开
    example.com 后被 HOME + `am kill` 杀，logcat `Killing ... adj 700:
    kill background`；重启 pid 29680、冷启动 581ms）：持久 tab 仍为
    Example Domain，但首次打开空白/DOM `无法连接到服务器`，稍后
    `page_state` failed error `android.webkit.WebViewClient -6
    net::ERR_CONNECTION_CLOSED`、外部目标 chrome-error；retry 当时无效，
    切 direct EBG 可加载、再切回 host-lab 成功 → 进程死亡后首次拿到的
    borrow 已失效，手动切出口可恢复。
  - 第二个问题（中间构建重建过程中观察到）：冷启动进入 BrowseLanding
    时如果当前 host-lab 设备行的 `hop` 仍为 null（探测未回），初始出口
    选择回退到本机 EBG-AN00，并把所有持久 tab 重定向/写为 EBG id
    （`tabs_list.device` 由 a103… 变 b8ed…，页面 proxied=false，而
    machinePref 仍 a103…）。
  - 修复：`fd8ee61f2` 在 `held.ts` 把 open borrow sessions 持久化到主
    WebView localStorage `khor.page.borrows`（holdBorrow/sweepBorrows
    更新；open 清空时删除）；仅 `singleExitPages` 的 `dropAllBorrows`
    读取持久 sessions，并入 drop 列表、清 key、await `dropWebBorrow`；
    在下次 borrow 前释放上次进程遗留的 lease。`1e1cef426` 在
    `BrowseLanding` 初始出口 effect 中，若当前 tab 的 device 行存在、
    非 me、非 paused 且 `hop===null`，或当前无 device 但 lastPageMachine
    行 hop===null，则等待探测结果，不提前回退到本机（quiet/paused 仍按
    原逻辑回退）。`tsc`、`check-page-exit`、`check-page-retention`
    （10/10）通过。
  - 构建：flag debug Vite+Rust 两轮（1m15s、1m10s）+ Gradle 6s；最终
    `1e1cef426` APK 495,102,751 bytes / SHA-256
    `4DFAF552…C4DA`，v2 签名+zipalign 通过（未归档/非最终）；22:56:41
    重装成功、ADB 监控 ON、数据保留；冷启动 547ms、pid `2104`、font_scale
    1.0、无 FATAL。
  - 真机最终验证：切 host-lab 时 hop=4984ms，首次加载
    `ERR_TIMED_OUT` → DOM `请求超时`+重试（Android -8 映射实测）；点
    retry 后 `page_state` finished view6/navigation11/revision14、
    exit host-lab、proxied true、error null；borrows 持久 key
    `["borrow/1f4d8335670989b4"]`。返回 tab 列表→会话页、等待 8s，HOME
    等 10s 后 `am kill`；冷重启 pid `6289`、COLD 545ms，落在会话页；
    此时 key 仍为 `1f4d…`。等 3s 后 更多→浏览器：2s 时 tab device 仍
    host-lab（等待生效）、key 仍在；再 6s 后 key 变 null（旧 borrow 被
    dropAllBorrows 消费）且 tab device 仍 host-lab（不再被改 direct）。
    点开 tab：12s 后 `page_state` finished view1/navigation2/revision6、
    exit host-lab、proxied true、error null；DOM body example.com；
    localStorage 新 key `["borrow/f5d72941cc42b920"]`；外部目标
    DE6EA3 https://example.com title Example Domain，真实内容为
    example-domain 中文提示；截图 51；无 FATAL；无需 retry/手动切出口。
  - 清理：测试 tab 经 UI 删除（浏览器空）；`khor.persist.test` 删除。
    观察到删除最后 tab 后 ledger 仍持有 host-lab borrow、key 未消失；
    空浏览器 force-stop 冷重启（COLD 505ms、pid 9626）也未触发 broker
    switch，key 仍在；手动 `close_web(borrow/f5d7…)` 并删除 key、确认
    borrows=null。CDP forward 移除、ADB 监控 ON；手机停在实验 debug
    `4DFAF552…C4DA`、pid 9626、空浏览器页。证据
    `real-device/c3-process-death-recovery.log` 与 51 截图。
  - 边界：仅实验 debug；最终 recovery 测试在会话页（页面已返回 tab
    列表、borrow 仍在 ledger）时杀进程，不是页面前台时；基线已验证前台
    被杀会遇 stale borrow。持久 key 依赖 WebView localStorage 落盘：测试
    在 holdBorrow/退后台后等待 8–10s 再杀（更短等待曾丢 key）；刚打开
    就立即杀可能丢 hint。只有 singleExitPages 使用持久 drop；启动等待只
    针对 `hop===null`，真正 quiet/paused 仍回退。删除最后 tab/空浏览器
    冷启动会遗留 key（本轮手动清理；下次 broker switch 会消费）；
    Tauri 隐藏 WebView 泄漏、C3a 存储取舍、下载/上传/弹窗/权限、
    WS/WebRTC/QUIC、生产签名/CI 与最终产物重建仍未完成。
- **C4b（第 29 轮，JS 对话框 / target=_blank / window.open / geolocation 基线探针）**：
  - 页面：PC `0.0.0.0:8765/features`，经 host-lab 在实验 debug
    `4DFAF552…` pid 9626 打开（tab `t1a27a391827-259a-0`、外部目标
    BDBBFB），真实 adb 点按。
  - `alert('KHOR_ALERT_OK')`：默认 WebChromeClient 显示 WebView 对话框
    （带来源 `http://192.168.3.7`、KHOR_ALERT_OK、确定）；弹窗期间 CDP
    evaluate 被阻塞；点确定(892,1408)后 `#out=ALERT_CLICKED`（截图 52）。
  - `confirm('KHOR_CONFIRM')`：默认显示 取消/确定；点确定(892,1392)后
    `CONFIRM_RESULT:true`（截图 53）。取消路径/prompt 未单独测。
  - `<a target=_blank href="/blank">`：同原生 WebView、同 tab 导航到
    `/blank`（title KHOR_BLANK_OK、仍一个 tab、target id 不变），没有新 tab。
  - `window.open('/popup','_blank')`：同 target/同 tab 导航到 `/popup`
    （title KHOR_POPUP_OK、仍一个 tab，截图 55）；无独立 popup 窗口
    （`setSupportMultipleWindows(false)` + `javaScriptCanOpenWindowsAutomatically=false`
    下被合并到当前页；安全但非多窗口 parity）。
  - HTTP LAN 上 geolocation：立即 `GEO_ERR:1:Only secure origins are
    allowed`，无权限弹窗（Chromium 对非安全来源拒绝）；HTTPS 权限
    allow/deny、getUserMedia/相机/麦克风未测。
  - **下载基线（C4a 前）**：真实点 DOWNLOAD 后 host server 收到
    `/download`（192.168.3.7），但无文件/无 toast/无对话框/tab 不变；
    WebView 静默丢掉 Content-Disposition 附件（无 DownloadListener）。
  - 证据 `real-device/c4-dialogs-popups.log`、52/53/55 截图。
- **C4a（第 29 轮，原生 WebView 附件下载 → Downloads）**：
  - 提交 `f43685990`（Kotlin only，无新依赖；Rust/frontend 沿用
    `1e1cef426`）：每个外部 WebView `setDownloadListener`；仅
    http/https；worker 线程用当前 `activeProxy` 构造
    `java.net.HttpURLConnection` 的 HTTP Proxy（direct 时无 proxy），带
    page UA + CookieManager cookie，最多 5 次重定向，非 2xx 抛错；文件名
    从 Content-Disposition（filename*/filename）或 URL 末段解析并净化；
    API29+ 经 MediaStore.Downloads 写 `RELATIVE_PATH=Downloads`、
    `IS_PENDING 1→0`（失败删除）；API<29 写
    `getExternalFilesDir(DIRECTORY_DOWNLOADS)`。成功/失败用原生 Toast
    `已下载：<name>`/`下载失败：…`，Logcat `download saved: ...`；
    blob/data 等非 HTTP URL 只 Toast `暂不支持此类型下载`。
  - 构建：Gradle-only BUILD SUCCESSFUL in 7s；实验 APK 495,102,751 bytes
    / SHA-256 `898FCDF0…7E38`，v2 签名+zipalign 通过（未归档/非最终）；
    23:04:23 重装成功、ADB 安装监控 ON、数据保留；冷启动 535ms、pid
    `19531`、无 FATAL。
  - 真机：浏览器持久 tab `http://192.168.3.7:8765/features`（host-lab）
    在新进程打开成功；真实点 DOWNLOAD(540,1183)。Logcat
    `download requested ... proxied=true`；MediaProvider 生成
    `.pending-…-khor-download.txt` → 移动为
    `/storage/emulated/0/Download/khor-download.txt`；`download saved:
    Downloads/khor-download.txt`。点击前 `ls` 不存在；点击后 17 bytes、
    `cat` 为 `KHOR_DOWNLOAD_OK`。PC server 看到两个 `/download`
    请求（WebView 探测 1797347100423、worker 经 borrow proxy
    1797347100574，源 192.168.3.7）。截图 54 捕获 Toast
    `已下载： khor-download.txt`，原生页面保持原页。证据
    `real-device/c4-download.log`、54 截图。
  - 清理/边界：测试下载文件、tab、server、截图、forward 删除；
    删除最后 tab 后 orphan key `borrow/9a0bb61a1ada054e` 手动 close_web+
    清 key；手机在实验 debug `898FCDF0…` pid 19531 空浏览器页。仅实测
    HTTP LAN 短 text/plain 经 host-lab；HTTPS 经 proxy/重定向/大文件/
    并发/错误/取消/通知/下载完成打开/非 ASCII 名字/API<29 回退/blob URL
    支持均未验证；无下载管理 UI/通知/打开/分享；toast 文案硬编码中文；
    其他 C3/Tauri/发布缺口仍在；最终 release artifacts 未重建。
- **C4c（第 30 轮，外部 WebView 文件选择器 → 页面上传输入）**：
  - 提交 `96e8accd8`（Kotlin only：`KhorPagesPlugin.kt` +
    `MainActivity.kt`；Rust/frontend 沿用 `1e1cef426`）：外部 WebView 的
    `WebChromeClient.onShowFileChooser` 检查记录/未销毁、取消旧 pending、
    构造 `Intent.ACTION_OPEN_DOCUMENT`+CATEGORY_OPENABLE；按
    `acceptTypes` 设单 MIME/`EXTRA_MIME_TYPES`（扩展名回退 `*/*`）、
    `mode==MODE_OPEN_MULTIPLE` 设 `EXTRA_ALLOW_MULTIPLE`；
    `activity.startActivityForResult(intent, 48271)`；保存 callback/tab。
    MainActivity.onActivityResult 转 `KhorPagesPlugin.onFileChooserResult`
    （不匹配返回 false 再 super）；完成时返回 clipData 多 URI/data.data/
    取消 null；destroy、close 所属 tab、再次 chooser 取消旧 callback；
    启动失败返回 null。无新权限/新依赖、无 Tauri JS bridge；只把系统
    URI 回传给外部页面 file input。
  - Gradle-only BUILD SUCCESSFUL in 7s；实验 APK 495,102,751 bytes /
    SHA-256 `C64A7C08…FA0E`，v2 签名+zipalign 通过（未归档/非最终）；
    23:08:03 重装成功、ADB 安装监控 ON、数据保留；冷启动 526ms、pid
    `27037`、无 FATAL。
  - 真机：PC Node 0.0.0.0:8765/upload 提供 `<input id=f type=file
    accept="text/plain">` + FileReader；adb push 14B `khor-upload.txt`
    到 /sdcard/Download（内容 KHOR_UPLOAD_OK）；新 tab 默认 host-lab 经
    真实输入打开 `/upload`（title KHOR UPLOAD TEST，failed=null）。
    - 真实点 input(400,555) → 焦点
      `com.android.documentsui/.picker.PickActivity`；uiautomator 取不到
      picker 文本，截图引导：原在“最近”无文件，点汉堡(75,200)→
      “下载内容”(235,638)，看到 `khor-upload.txt` 14 B 磁贴（截图 56）。
    - 点磁贴(300,1840) → 焦点回 MainActivity；页面 `#out` =
      **`FILE:khor-upload.txt:14:KHOR_UPLOAD_OK`**；`f.files` =
      `{name:khor-upload.txt,size:14,type:text/plain}`；截图 57 显示
      input 文件名与解码正文；无 FATAL。
    - 取消路径：再次点 input → PickActivity；按 BACK 关闭（一次 adb
      daemon 短暂 hiccup，重试即回 MainActivity）；页面 `#out=NO_FILE`、
      `f.files=[]`，页面仍可操作（截图 58），无崩溃。
    - 取消后复用：第三次点 input → picker → 再点同一文件磁贴 → 回页面
      再读到 `FILE:khor-upload.txt:14:KHOR_UPLOAD_OK`，`f.files` 1 项。
  - 清理：upload tab 经 UI 删除（浏览器空）；测试文件
    `/sdcard/Download/khor-upload.txt` 与临时截图删除；upload server
    停止；orphan borrow `borrow/144e83dcd47f71ad` 手动 `close_web`+清
    `khor.page.borrows`；CDP forward 移除；ADB 监控 ON；font_scale 1.0；
    手机停实验 debug `C64A7C08…FA0E`、pid 27037、空浏览器页。证据
    `real-device/c4-upload.log`、56/57/58 截图。
  - 边界：仅实验 debug；仅实测从系统 Downloads 选单个 text/plain 文件，
    FileReader 读出内容证明 URI grant 可用；**未实际发送 HTTP 上传**；
    未测多选/多 MIME/其他 accept/扩展名/图库/云盘/相机拍摄；未实现相机
    capture intent；未取 persistable URI 权限（临时 grant 足够）；
    后台 tab、picker 打开期间 Activity 重建/销毁、关闭 tab 的取消路径
    未真机验证；其他 C3/C4（下载边界、HTTPS 权限/媒体、Tauri 隐藏
    WebView、存储取舍、生产签名/CI、最终产物重建）仍未完成。
- **C4d（第 31 轮，真实 multipart 上传 + 修复 POST 被重开 GET 覆盖）**：
  - **先在 C4c 构建上测真实上传并暴露 bug**（`96e8accd8` /
    `C64A7C08…`，pid 27037）：页面 `/upload` 有
    `enctype=multipart/form-data action=/submit` 表单；用系统 picker
    选 14B `khor-upload.txt`（`CHOSEN:khor-upload.txt:14`），点 UPLOAD
    FILE。server 记录 `POST 1797347548569 /submit len203 ... hasMarker
    true`；约 4s 后 CDP 外部目标 URL 已是 `/submit`，但文档仍是旧表单
    （waiting）；之后 target 变为 GET `/submit` 的表单页，POST 响应丢失。
    原因：原生页导航经 `page:went` 更新前端 `tab.url`，BrowserPane
    `useEffect([...url...])` 再发 `open_page(newUrl)`；Kotlin
    `record.url` 仍是原始 `/upload`，于是 `existing.url != /submit` →
    `loadUrl("/submit")` 发 GET，覆盖 POST 响应（同样导致链接导航重复 GET）。
  - **修复** `9fe159c69`（Kotlin only）：`record.url` 在 onPageStarted、
    doUpdateVisitedHistory、onPageFinished 跟踪主框架当前 URL；前端对
    同一原生导航 URL 重发 open_page 时，existing.url == url 且未 failed
    → 复用、不 reload（POST/重定向/pushState 不重复）。同时下载 worker
    按每个重定向 hop 重新 `CookieManager.getCookie(current)`，不再把原始
    URL 的 cookie 带给跨主机重定向目标（此 cookie 修复仅代码审查，
    本轮未做设备重定向抓包验证）。Gradle-only BUILD SUCCESSFUL in 5s；
    实验 APK 495,102,751 bytes / SHA-256 `93D1C456…7D01`，v2 签名+
    zipalign 通过（未归档/非最终）；23:14:10 重装成功、ADB 监控 ON、
    数据保留；冷启动 537ms、pid `10123`、无 FATAL。
  - **修复后真机重测**：删旧 `/submit` tab，新建 tab host-lab 真实输入
    `http://192.168.3.7:8765/upload`（title KHOR UPLOAD POST TEST，
    目标 6E6AED）；真实点 input(400,625)→DocumentsUI（记住 Downloads）
    →点 `khor-upload.txt` 磁贴(300,1840)→回页面
    `CHOSEN:khor-upload.txt:14`、f.files 14B；清 logcat 后点 UPLOAD FILE
    (540,892)。server：`POST 1797347708679 /submit from 192.168.3.7
    len203 type multipart/form-data boundary=... hasMarker true`（仅一次
    POST）。约 7s 后：外部目标 `href /submit`、title
    **`KHOR_UPLOAD_POST_OK`**、ready complete、body
    `KHOR UPLOAD POST OK | LEN:203:HASMARKER:true`；tabs url `/submit`、
    title `KHOR_UPLOAD_POST_OK`；主 DOM failed=null；page_state finished
    view1/navigation7/revision9 requested_url `/upload` url `/submit`
    exit host-lab proxied true error null；截图 59 显示
    `KHOR UPLOAD POST OK` + `LEN:203:HASMARKER:true`。POST 后 server 仍有
    GET `/submit`+favicon，与 onWent 的 page-icon fetch 一致，不是
    WebView reload（渲染的 POST 响应文档保持）。无 FATAL。证据：
    `real-device/c4-upload-post.log`、59 截图；C4c 的 `c4-upload.log`
    已注记后续实际上传验证。
  - 清理：upload tab 经 UI 删除（浏览器空）；测试上传文件、临时截图
    删除；PC upload server 停止；orphan borrow
    `borrow/befabb0243b9b1e3` 手动 close_web+清 `khor.page.borrows`；
    CDP forward 移除；ADB 监控 ON；font_scale 1.0；手机停实验 debug
    `93D1C456…7D01`、pid 10123、空浏览器页。
  - 边界：仅实验 debug；只上传 14B `text/plain` 单文件、单字段、HTTP
    LAN 经 host-lab；无 cookie/auth、多文件、大文件/进度/取消、HTTPS
    multipart、响应含 JS/表单；跨主机下载重定向 cookie 修复未设备验证；
    POST 后 back/forward、reload、pushState/重定向的 URL 跟踪未逐项实测；
    其他 C3/C4/Tauri/生产签名 CI 与最终产物重建仍未完成。

## 关键约束（先记住）

1. AndroidX `ProxyController` 的 proxy 是**进程级**的，不能按 WebView 隔离；
   任何隐藏/保留的页面、定时器都会跟随当前 proxy。因此 Android 上必须
   限制为**单出口**，并且切换是全局串行、有代次（epoch）的：先关闭全部
   页面 → 释放旧 borrow → 再换 proxy/新出口。桌面/iOS 的“每标签独立
   出口”在 Android 上不能照搬。
2. 即使单出口，Android WebView 的 Cookie/localStorage/cache 仍是应用级
   共享的；启用 `pagesHere` 前必须解决（切换时清登录态或浏览器独立
   profile/进程），否则不能默认打开。
3. 外部页面只能拿到新建的独立 WebView；**绝不能**给它装 Tauri JS bridge /
   `addJavascriptInterface`，也不要加进 Tauri capabilities。只允许
   http/https 导航，拦截 `tauri:`/`ipc:`/`file:`/`content:`/`intent:`/
   `javascript:` 与 Tauri 内部 origin。
4. 页面回调必须绑定原生 WebView 记录的 tab + generation；Rust 丢弃过期
   代次的事件；所有页面事件 `emit_to("main", ...)`，不广播。需要 JS→native
   时用 `addWebMessageListener` 并验证 origin + main frame，MVP 先不做。

## 现有代码的事实

- 页面出口目前是**每标签**：`TabRow.device`、`PageField.tsx` 的
  `tabs.goTo(deviceId, url)`；`BrowseLanding.tsx` 保存每个 tab 的 machine。
- Borrrow（借网）按 machine 复用：`start_borrow` 对同一 `(machine,listed)`
  返回现有 borrow；前端 `src/views/held.ts` 用 `open: Map<deviceId,session>`、
  `borrowOwners`/`pageOwners`（owner 如 `"page"`、`"content"`、MachineWeb、
  预览 id）管理 `holdBorrow`/`releaseBorrows`；`LIVE_TABS=8` 保留隐藏页面。
- 原生页面入口：`PAGES` 浏览首页、`SessionContent` 的 page 标签、
  `MachineWeb`、`ResourcePreview`（Android 已排除）。
- Rust：桌面 `open_page` 在 `src-tauri/src/lib.rs`（约 2312–2736），按
  `page_label(tab)` + `page_exits()[label]` 管理独立数据目录/proxy；
  iOS 实现约 3861–4074 调 `phone_page.rs`（每 tab 一个 WKWebView、
  `retire_other_exit` 重建该 tab、`WKWebsiteDataStore` 每出口独立）。
  非 iOS/桌面的 Android 分支目前只能拒绝/系统浏览器。
- 可复用的 Android 部分：`ProxyController.setProxyOverride` + 第二 WebView
  已探针验证；`khor_gui_core::web::borrow_web`、`hold_loopback`、
  `PAGE_SHIM` 已在 core；`native-files` 是 Kotlin Tauri 插件的现成模板。

## C1：全局单出口消费者（先写、可独立回归）

新增 `src/lib/page-exit.ts`（名字可调）作为唯一 broker：

- `PageExit { deviceId, machine, direct }`、`currentExit`、`exitEpoch`、
  `exitSwitching`、串行 `switchPageExit(next)`。
- `switchPageExit` 的顺序固定：
  1. `exitEpoch++`、`exitSwitching=true`（新 open 被挡住）；
  2. 关闭所有 live native pages 并 await（不只是当前 landing 的 tab）；
  3. 丢弃所有旧 borrow sessions 并 await；
  4. 重定向持久化 page tabs（`fetchTabs("page")`/`fetchTabs("content")`，
     只改 `view==="page"`）到新的 `deviceId`，空白页也要改；
  5. 记录新 exit、清 `exitSwitching`、通知订阅者。
- `direct` 由 `DeviceRow.me === true` 得出；`open_page` 对 direct 传
  `machine=""`。
- `held.ts` 增加 `livePages()`、await 全部 `closeNativePage` 的 helper、
  await 全部 drop borrow 的 helper；单出口模式下由 broker 管 borrow 释放，
  不能让多个 `useBorrowsHeld` 的并集继续保留旧出口。
- `BrowserPane.tsx`：取到共享 exit；`openNativePage` resolve 后先核对
  epoch，再 `holdBorrow/holdPage/exit.current/onOpened/place`；过期则
  `closeNativePage(tab)` 且不保留 borrow。
- `PageField.tsx` / `BrowseLanding.tsx`：machine 改为来自共享 exit；
  `onGo`/`onMachine`/`pickMachine` 只是 `switchPageExit`；默认“上次机器”
  只初始化一次。
- `App.tsx` 的 `openUrlMain`、`OPEN_URL_EVENT`、`openContent("page", ...)`、
  `openTab("page", ...)` 必须先 `ensurePageExitFor`，再建/开 tab；终端
  URL、pin、会话链接都走这里。
- `SessionContent` 的 browser、MachineWeb 使用共享 exit；MVP 可先把
  Android 的这两处页面创建引导到浏览首页/系统浏览器，只让 landing tabs
  完整支持单出口。
- **feature gate**：`here.ts` 的 `pagesHere` 在 Android 仍为 false；另设
  显式 native-pages 开关供 C1/C2 开发和测试，单出口策略只在该开关打开时生效。
- 回归：现有 `page-retention`、`page-retention-ui`、`tabs`、`face`、
  `test:types`；新增“两个不同 machine 的 tab → 切换后两个都关/重载、
  只剩一个 borrow”“切换期间过期的 open_page 结果必须被丢弃”。

## C2：Android `native-pages` MVP

### 插件/构建接线

- 新 crate `apps/gui/native-pages`（`tauri-plugin-khor-pages`，Kotlin
  `cloud.khor.pages.KhorPagesPlugin`），结构照 `native-files`：`build.rs`
  用 `tauri_plugin::Builder::new(&[]).android_path("android").build()`；
  Rust 用 `tauri::plugin::Builder::new("khor-pages")` 注册 Android 插件；
  `android/build.gradle.kts` 加 `project(":tauri-android")` 和
  `androidx.webkit:webkit:1.14.0`。
- 根 `Cargo.toml` members、`src-tauri/Cargo.toml` 的 Android 依赖、
  `lib.rs` `.plugin(tauri_plugin_khor_pages::init())` 与 `native-files` 并列。
- 现有 `gen/android` 的 app 端已有 webkit 依赖；`MainActivity.kt` 目前只有
  主 WebView/insets/返回键，没有页面覆盖层。

### Rust 路径

- 新增 Android 页面状态/模块（`android_pages.rs` 或 cfg 分支）：按 tab 存
  `{ generation, exit, proxy, loopbacks, url }`；一个跨 `borrow → loopback →
  setProxyOverride → load → cleanup` 的异步 mutex，防两个 open 竞争全局 proxy。
- `open_page` Android 分支：校验 http/https；`want_page(tab,true)`；
  `borrow_web`；对初始 loopback URL 调 `hold_loopback` 并保留 lease 直到
  页面可回退；gen 递增后调用 Kotlin 插件（proxy、UA、PAGE_SHIM、bounds、
  generation）；把 `page_navigation` 接进现有 `page_state`/事件。
- `move/hide/show/close_page`、`page_step`、`page_steps` 调插件；同
  tab+exit+URL 复用（只 move/show），URL 变化重载，exit 变化 close+recreate。
  `page_deck/page_sheet/page_ground` 可暂为 iOS-only no-op（`nativeDeckHere`
  已是 iOS-only）。
- 清理顺序安全关键：**先 close 全部 WebView，再 clearProxyOverride，
  再 drop borrow**；最后一个 borrowed 页面关闭才清 proxy；direct exit
  不装 borrow/proxy。`close_web` 不得静默丢掉页面正在用的 proxy。

### Kotlin 路径

- `KhorPagesPlugin`（`@TauriPlugin`、`@InvokeArg`、`@Command`、UI 线程）：
  每 tab 一个 WebView 记录；覆盖层加到主 WebView 的同一 ViewGroup（在
  `load(webView)` 取 parent），把 CSS px 按 `displayMetrics.density` 转 px
  并 clamp。
- 打开：串行执行 `ProxyController.setProxyOverride(http://proxy)`，成功
  后才 load；同 exit 不重复设。配置 JS/DOM storage/自定义 UA；borrowed 页面
  在所有 frame 的 document start 注入 `PAGE_SHIM`（先在 WebView 114 验证
  subframe 支持）。失败 reject 并清掉半成品。
- 导航事件：`doUpdateVisitedHistory`/`onPageFinished` → started/finished、
  `page:went`；`onReceivedTitle` → `page:title`；canGoBack/canGoForward →
  `page:steps` 00|01|10|11；错误回调 → `page_navigation` Failed；后退/前进/
  刷新/停止与 `page_steps` 对应。
- 返回/焦点：`MainActivity.kt` 让可见 native page 优先消费系统返回
  （能 goBack 就 goBack，否则继续现有 `__khorAndroidBack`）；show 时页面
  拿焦点，hide/close 还给主 WebView；Activity `onDestroy` 销毁页面、移除
  overlay、清 proxy。验证 `adjustResize`/insets/IME 端到端。

## C3：启用前必须完成

- 单出口切换时 Cookie/WebStorage/cache/auth 隔离方案（清态或独立浏览器
  进程），验证两台机器同名域名同端口不串、后台 JS 不串出口。
- WS/WSS、WebRTC/QUIC/UDP 泄漏、下载/上传/SAF、`target=_blank`、权限弹窗、
  camera/file chooser、错误/重试、重定向到新 loopback origin、原生
  deck/sheet/ground/scroll、通知/分享、Activity 重建/进程死亡后的 lease 释放。
- 真机 Huawei WebView 114 + API 37 模拟器全量矩阵通过后才改
  `pagesHere=true`。风险/工时：C1 约 1–2 天、C2 约 2–4 天（全局 proxy
  串行/清理与生命周期风险最高）、C3 2–4+ 天；C1 先落地且独立可回滚。

## 推荐的第一片代码（下一次动手）

1. 新建 `src/lib/page-exit.ts` broker 与单测/类型；
2. `held.ts` 的 `livePages/closeAllPages/dropAllBorrows` helper；
3. 用 feature flag 只接 `PAGES` landing/BrowserPane/PageField 的单出口，
   保持 `pagesHere=false` 与 Android 默认行为不变；
4. 跑现有 page-retention/tabs/face 回归，再开始 C2 插件骨架。
