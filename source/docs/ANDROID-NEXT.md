# Android 下一阶段计划

> **2026-12-16 状态更新**：原计划的 C1–C4 功能已在实验 flag debug 包实现
> 并做真机验证（详见 [ANDROID-NATIVE-PAGES-PLAN.md](ANDROID-NATIVE-PAGES-PLAN.md)
> 与 [ANDROID-ROADMAP.md](ANDROID-ROADMAP.md)），但最终默认构建仍
> `pagesHere=false`、不开放 Android 浏览器。最终产物重建/模拟器/真机
> smoke 与当前阻塞见 [ANDROID-ACCEPTANCE.md](ANDROID-ACCEPTANCE.md)；
> 本文下方保留最初的优先级分析。

> 实机到位后的阶段划分、出口标准和并行顺序见
> [ANDROID-ROADMAP.md](ANDROID-ROADMAP.md)。
> 基于当前代码的 C1/C2/C3 具体实现设计见
> [ANDROID-NATIVE-PAGES-PLAN.md](ANDROID-NATIVE-PAGES-PLAN.md)。
>
> 2026-12-15。模拟器首版验收（[ANDROID-EMULATOR.md](ANDROID-EMULATOR.md)）
> 已完成；本文记录**完整迁移 / 真机可用**还缺的工作与优先级。
> 构建和当前限制见 [ANDROID.md](ANDROID.md)。

## 已完成到哪

- x86_64 API 36 模拟器跑通：主界面、配对/同步、远程终端、SAF 目录与单文件、
  导出另存、FileProvider 打开、系统浏览器、通知允许/拒绝、键盘/安全区、
  系统返回、网络回调与系统 UI 生命周期保护。
- Android 启动/运行必需的三类系统差异已处理：Application 级环境安装、
  SELinux 禁 hard_link 的原子发布、Rust 标准库文件锁缺失（`flock`）。
- Tauri 安全版本升级到 2.12.7；通知插件 2.8.1；NPM API 对齐 2.12。
- API 37 / 16 KB 页大小 x86_64 模拟器验收通过（启动、store、tabs 锁、
  网络回调、SAF guard）；16 KB `zipalign` 与 ELF `p_align=0x4000` 通过。
- release 签名配置与 R8 keep 规则已接入，debug-key 签名的 release APK
  R8 冒烟通过（插件类名保留在 mapping 中）。
- `.github/workflows/android.yml` 已对 arm64/x86_64 debug APK 构建与校验
  建模；尚未在 GitHub hosted runner 实际运行。
- Android 上 `current_exe()` 是 `app_process64`：已禁用 remote-cancel
  discovery 并让 `mcp_worker::Worker::spawn` 返回明确不支持，消除每秒
  `_mcp_worker` 崩溃循环。
- SAF 复制预算已与 Rust 对齐；模拟器用 70 层嵌套目录验证了拒绝路径并确认
  cache 批次被清理。
- `file://` 终端链接已对 app 私有路径做 FileProvider 映射并在 debug/release
  上验证；越界路径明确拒绝。
- release 构建链路已打通：arm64 release APK、arm64-v8a + x86_64 universal
  release APK，以及含两个 ABI 的 universal AAB 均已构建（AGP，
  Debug keystore 签名）。
- Android JS 构建在 `TAURI_ENV_PLATFORM=android` 时降到 `chrome74` 并加载
  `polyfills.ts`、manifest 申请 `largeHeap`；对缺少 `oklch`/`color-mix`/
  `:has` 的旧 Android WebView 显示更新提示页（API 29 stock WebView 74 实测）。

## P0：真机与可分发基线

1. **真实 arm64 设备验收**：目前 arm64 只有构建/签名证据；在 x86_64 模拟器
   ARM 翻译层仅起 UI，resident 报 `serve did not start: Read-only file
   system`。需要一台 API 34–37 的真机跑配对、终端、SAF、通知、键盘、
   返回、切网，并记录设备型号/系统版本/WebView 版本/APK 哈希。
2. **release 签名与升级测试**：签名配置与 R8 keep 已接入；x86_64 release
   冒烟（debug keystore）已在 API 37/16 KB 上启动并验证插件/JNI 回调；
   arm64 release APK、双 ABI universal APK 与 universal AAB 已构建（都还是
   Debug keystore）；还需生成/保管正式 keystore，验证同签名升级保留身份和
   真机 R8 行为。
3. **Android CI**：`.github/workflows/android.yml` 已加入 arm64/x86_64
   debug 构建、static、apksigner/zipalign 检查和上传；还需在 GitHub
   hosted runner 实际跑通，并在 KVM runner 上加模拟器 smoke 与截图/logcat
   归档。
4. **API 37 / 16 KB page size**：x86_64 16 KB API 37 模拟器已验；还需真实
   arm64 设备/API 37 与 16 KB 设备上的启动、安装与运行验证。

## P1：手机可靠性补完

1. **SAF 大目录预算**：Kotlin 复制树期间已按实际字节、条目数、深度限制并
   上报失败，与 Rust 的 200 MB / 20,000 条目 / 深度 64 对齐；已有通知栏
   复制进度（条目数/MB）与 Cancel action，取消后 resolve 空选择 `[]` 并清
   cache；每个文件写入前检查 `usableSpace`（预留 8 MB）。API 37 上用
   2×80 MB 与 2000 个小文件实测了进度通知和通知栏取消；最终 x64 release
   也复验了取消路径。仍待：in-app
   进度 UI、通知权限被拒时的取消入口、低磁盘失败路径实测。
2. **系统分享**：已给原件增加独立的「分享」动作（`file_handoff_share`，
   Kotlin `Intent.ACTION_SEND` + FileProvider 只读 URI + `ClipData`），
   与「打开」「另存」保持三个独立语义；API 37 上已弹出系统 Sharesheet
   并列出分享目标（单文件分享；`ACTION_SEND_MULTIPLE` 暂无调用场景）。
3. **file:// 终端链接**：app 私有 `files/`、`cache/` 下的 URI 已映射到
   FileProvider content URI；远程机器/共享存储路径会明确拒绝。若要让终端
   里的远程路径直接回到应用内预览，需要另做路径解析与预览跳转。
4. **相机权限与生命周期**：barcode-scanner 的 CAMERA 权限弹窗已通过
   `scanTicket` 外包 `scan_ui_begin`/`scan_ui_end` 纳入
   `AndroidSystemUiGuard`；API 37 实测弹窗期间 resident 不挂起，拒绝后
   按 Home 仍正常 `Background/Suspend`、返回 `Foreground/Resume`。相机
   预览本身不包 guard（离开 app 仍挂起）。真实相机扫码仍需真机。
   若后台传输成为需求，再评估仅传输期间启动的 dataSync 前台服务与
   `push_grace` 等价宽限。
5. **旧系统矩阵 / 旧 WebView**：API 29 stock WebView 74 无法渲染 Khor 的
   Tailwind 4 CSS，已显示更新提示页；还需验证「API 29 + 更新 WebView 111+」
   和真实 Android 7–9 设备。从 API 37 取出的 WebView 145 的 minSdk 是 32，
   装不进 Android 10，因此 Android 10 实际只能依赖厂商仍可提供的较旧
   WebView；真机推荐基线应提高到 Android 12+。API 24 模拟器镜像在本机 WHPX/Emulator 37 下
   adb shell 无响应，尚未完成。API 24–29 的 `adjustResize`/IME 是否重复扣高、
   横屏 left/right 安全区、`renameat2(RENAME_NOREPLACE)` 在旧内核/F2FS 的
   可用性仍未验证。
6. **通知**：权限引导页（拒绝后的再次请求策略）、通知点击回会话、
   渠道/声音、免打扰下的表现。
7. **手机本地 Khor Agent MCP worker**：当前 Android 禁用 remote-cancel
   discovery 和 `mcp_worker::Worker::spawn` 防崩溃循环；若要支持手机本地
   agent 工具，需要进程内 worker 或可执行的 native helper，并重新验证
   cancel/MCP 预算与进程包含关系。

## P2：内嵌网页/借网（完整迁移最大缺口）

Android 现在 `pagesHere=false`：`open_page` 拒绝，链接交给系统浏览器，
机器卡「借网」隐藏。完整迁移需要真正移植 `phone_page` 的语义，而不是
把 iframe 或 `shouldInterceptRequest` 当透明代理。

**硬约束**：AndroidX `ProxyController` 的代理设置是应用内 WebView 全局的，
不能让每个浏览标签拥有独立出口，也不能影响 Tauri 主 WebView 的 IPC。
必须先做架构验证：

- 方案 A（同进程、单出口）：所有网页共用一个出口；切出口时销毁并重建
  页面，产品上明确接受的限制。验证主界面/IPC 不受影响、localStorage/
  Cookie 不跨出口、页面几何与返回/键盘协调。
- 方案 B（独立浏览进程）：代理只作用于浏览进程；验证跨进程视图嵌入、
  输入/IME/无障碍、生命周期、独立 WebView 数据目录。不能把跨进程 View
  直接 `addView`。
- 验证样例：两台机器同名域名和同端口 localhost 返回不同内容；HTTP/HTTPS/
  POST/重定向/WS/WSS；页面后台连接时切出口；Cookie 不串；关闭标签/
  Activity 重建后租约释放。
- 通过前不恢复 `pagesHere`。页面桥只允许必要消息，校验来源/main frame/
  tab 代次；外部页面不得注入 Tauri 通用 IPC。

**2026-12-15 第一轮架构验证（一次性探针，未提交产品代码）**：
在 API 37 / WebView 145 上，用 `androidx.webkit:webkit:1.14.0` 的
`ProxyController.setProxyOverride("http://127.0.0.1:18088")` 设置进程级代理，
再新建一个 WebView 加载不可解析的 `http://probe.khor.invalid/hello`；
宿主机 HTTP 代理经 `adb reverse tcp:18088 tcp:18088` 收到
`GET http://probe.khor.invalid/hello HTTP/1.1` 并返回页面，WebView 读到
`PROBE_VIA_PROXY_OK`。同时 Tauri 主 WebView 的 IPC `config` 调用仍成功，
`clearProxyOverride` 正常返回；探针 WebView 在页面完成后移除。
证据：`artifacts/android/emulator/proxy-probe.log`、`proxy_probe.py`。
这验证了「代理是进程级」「主界面 IPC 不经过网络栈」两个关键前提。

**2026-12-15 第二轮验证（真实 borrow 隧道，一次性探针）**：
配对 `host-lab` 后调用真实 `borrow_web`（会话
`borrow/7309c520fa05e55c`，本地代理 `127.0.0.1:38607`），第二个 WebView
经该代理加载 `http://127.0.0.1.nip.io:18080/`；宿主机 HTTP 服务收到
`GET /`，页面文本为 `BORROW_VIA_HOST_OK`。此时主 Tauri WebView 的 IPC
`config` 仍成功，探针结束后 `drop_web_borrow` 释放了租约并清除代理。
证据：`artifacts/android/emulator/borrow-probe.log`、`borrow-http.log`。
**关键发现**：同一 borrow 代理下，直接加载 `http://127.0.0.1:18080/`
得到 `ERR_CONNECTION_REFUSED`——Chromium 对 loopback 目标默认绕过代理；
而用解析到 `127.0.0.1` 的域名（`127.0.0.1.nip.io`）则正常经 borrow 到达
宿主机回环服务。Android 原生页面必须有显式 loopback 方案（例如像 iOS 的
`hold_loopback` 在本机转发，或调整 ProxyConfig 的 bypass 规则），不能假设
代理会接管 `127.0.0.1`；`khor_gui_core::web::hold_loopback` 已有实现并
被 iOS 使用，Android 可直接复用（它在本机绑定同端口并带 CONNECT 穿过
借网代理）。

**2026-12-15 第三轮验证（真实 borrow 上的 HTTPS/重定向/POST）**：
API 37 / WebView 145 上，`pages_borrow_probe(machine=host-lab, ...)` 分别
验证：`https://example.com/` 经 borrow 返回 example.com 文档文本
（CONNECT/TLS 成立）；`http://127.0.0.1.nip.io:18080/redirect` 经
302 到 `/final`，最终 URL 为 `/final`、文本 `BORROW_FINAL_OK`；
`/post` 的表单自动提交产生 `POST /submit body=probe=post-through-borrow`，
最终文本 `BORROW_POST_OK`。代理生效时主 WebView IPC 仍成功，
`clearProxyOverride` 正常。证据：`artifacts/android/emulator/borrow-probe2.log`、
`borrow2_server.py`。
仍未验证：WS/WSS、Cookie/存储隔离、几何/IME/返回键、切换出口时重建、
下载/上传、弹窗事件与 shim 注入。

实现建议：独立 `native-pages` Tauri 插件（Kotlin WebView + Rust tab
生命周期/borrow_web/代理租约），与 `native-files` 分工；几何、返回、
sheet/deck、下载/上传、弹窗事件按 iOS `phone_page` 行为对齐。

## P3：分发

- AAB / Play 或 GitHub Release 侧载渠道；版本号与 `versionName` 在
  release 标签上的门禁；崩溃/日志收集；隐私与权限说明。
- 与 iOS 一样，手机端不托管本地会话/终端；保持这一边界。
