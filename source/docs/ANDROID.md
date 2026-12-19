# Android

> **2026-12-16 状态更新**：最终 APK/AAB 已从代码 `9fe159c69`（含 C1–C4）
> 默认 flag OFF 重建，并在真机（debug/release arm64）与 API37/16KB
> 模拟器（debug/release x64、universal APK）完成安装启动 smoke。当前
> 权威摘要/哈希/验证边界见 [ANDROID-ACCEPTANCE.md](ANDROID-ACCEPTANCE.md)
> 与 `artifacts/android/final-rebuild.log`；C1–C4 仍只在实验 flag debug
> 包验证，最终 Android `pagesHere=false`。本页下方较早记录属历史状态。

> 2026-12-14 首版落地：同一份 Tauri 2 app，Android 工程、调试 APK 构建、
> SAF 目录/文件选择与保存、安全区/输入法让位、系统返回键都已走通。
> 2026-12-15 在 WHPX 加速的 API 36 模拟器上实际跑通主界面、配对、远程终端、
> SAF、通知与返回；逐项记录见 [ANDROID-EMULATOR.md](ANDROID-EMULATOR.md)。
> 真机/release/内嵌网页等后续工作见 [ANDROID-NEXT.md](ANDROID-NEXT.md)。
> 最终验收摘要与剩余阻塞见 [ANDROID-ACCEPTANCE.md](ANDROID-ACCEPTANCE.md)。
> 真机探测与验收见 [ANDROID-REAL-DEVICE.md](ANDROID-REAL-DEVICE.md)。
> **本页写现状、构建入口、已知限制与验证记录。** iOS 的对应文档是
> [IOS.md](IOS.md)。

Android 不需要另起一套手机端：页面仍是 `apps/gui` 的窄档，
节点仍是嵌在 app 里的同一个 Rust resident，手机不托管会话、终端和对话。
模拟器已验证的项与仍需真机验收的项分列在「验证记录」和「还没验到」；
**内嵌网页/借网、正式签名与 Android CI 仍是完整迁移的缺口**。

## 怎么构建

准备（`2026-12-15` 本机验证过的版本）：

- Rust `1.95.0`，Android 目标：
  `rustup target add aarch64-linux-android x86_64-linux-android`。
- JDK 17（AGP 9.3 的最低要求；在 `JAVA_HOME` 或 `PATH` 里）。
- Android SDK：`platform-tools`、`platforms;android-37.0`（app 的
   `compileSdk = 37`）、`platforms;android-36`（Tauri 及插件库的
  `compileSdk = 36`）、`build-tools;37.0.0`、`ndk;29.0.14206865`；
  模拟器还需要 `emulator` 与 `system-images;android-36;google_apis;x86_64`。
  16 KB 页大小/API 37 验收入口是
  `system-images;android-37.0;google_apis_ps16k;x86_64`（见
  [ANDROID-EMULATOR.md](ANDROID-EMULATOR.md)）。
  `ANDROID_HOME` 指向 SDK，`NDK_HOME` 指向 NDK 目录（或让
  `ANDROID_HOME/ndk` 里有唯一候选）。
- Node 22.19+。Windows 上用 npm 11+ 安装 `apps/gui`：npm 10 无法创建锁文件里
  `no-elk` 覆盖的符号链接（Linux/macOS 的 `npm ci` 不受影响）。
- `cargo-tauri` 2.12.4 在 `PATH` 里；Rust Tauri crate 为 `2.12.7`、
  `tauri-plugin-notification` 为 `2.8.1`、`@tauri-apps/api` 为 `2.12.5`
  （同一 2.12 线；`tauri-runtime-wry` 2.12.5）。
- Windows 上把仓库放在**不含 `#` 的路径**再构建：Vite 会把路径里的 `#`
  当成 URL 片段，入口 HTML 解析不到。`F:\#Gong\...` 这类目录用 worktree
  或普通拷贝到 `F:\khor-android` 再构建即可，仓库内容与分支不变。
- Windows 还需要允许创建符号链接（设置 → 系统 → 开发者选项 → 开发人员模式，
  或以有 `SeCreateSymbolicLinkPrivilege` 的终端运行）：Tauri 把
  `libkhor_gui.so` 与 `libc++_shared.so` 符号链接进 `jniLibs`，普通用户没有
  这个权限时会在 Rust 库编完后报 `Creation symbolic link is not allowed`。
  Linux/macOS 构建不受这条影响。
- **Android System WebView**：app 不打包 WebView，使用设备上的系统 WebView。
  Tauri 在 `beforeBuildCommand` 传入 `TAURI_ENV_PLATFORM=android` 时，Vite 用
  `chrome74` 目标转译并加载 `src/lib/polyfills.ts`，manifest 申请
  `largeHeap`。这些只解决旧 WebView 的 JS 语法/标准库/堆问题；Khor 的
  Tailwind 4 CSS（`@layer`、`oklch`、`color-mix`、`:has`）需要约
  **Chrome/WebView 111+**。Android 10 `google_apis` 镜像自带 WebView 74，
  虽然能装上、JS 能跑，但样式完全失效；`src/main.tsx` 对缺少这些 CSS
  能力的 Android WebView 显示「需要更新 Android System WebView」提示页，
  而不是渲染一个不可用的界面。真机使用前请更新 Android System WebView
  （或使用带新版 WebView 的 Android 10+ 设备）；Android 7–9 原厂 WebView
  通常也需要先更新。另从 API 37 镜像取出 WebView 145 的 APK 检查：
  `versionName=145.0.7632.218`、`minSdkVersion=32`，不能装到 Android 10；
  也就是说“更新 WebView”在 Android 10 上未必还有官方新版本，实际可用基线
  更接近 Android 12+（或设备厂商仍提供的较旧 WebView 111–? 版本）。

```sh
cd apps/gui
npm ci
npm run mobile:static        # 源码契约；同时检查 Android（无需 SDK）
npm run android:build        # 调试 APK，aarch64；会先跑 beforeBuildCommand
npm run android:build:x64    # 调试 APK，x86_64（模拟器）
npm run android:build:release     # release APK，aarch64
npm run android:build:release:x64 # release APK，x86_64
```

前两个调试 `android:build*` 脚本分别等于：

```sh
npm run tauri -- android build --debug --apk --target aarch64
npm run tauri -- android build --debug --apk --target x86_64
```

release 脚本去掉 `--debug`。release 走 AGP 9.3 的
`optimization { enable = true }`（R8 代码/资源优化 + 默认优化规则）；
`app/proguard-rules.pro` 显式保留 Tauri 按 Java 类名加载、由 JNI 回调的
`cloud.khor.files.KhorFilesPlugin` 及其 native 方法。

release 签名由 `app/build.gradle.kts` 读取环境变量，或读取被
`.gitignore` 挡住的 `gen/android/keystore.properties`，键为 `storeFile`、
`keyAlias`、`storePassword`、`keyPassword`（Tauri 常用的 `password` 同时作为
两个密码的后备键）：

```sh
export KHOR_ANDROID_KEYSTORE="$HOME/keys/khor-release.jks"
export KHOR_ANDROID_KEY_ALIAS="khor"
export KHOR_ANDROID_KEYSTORE_PASSWORD="..."
export KHOR_ANDROID_KEY_PASSWORD="..."
```

没有配置 keystore 时 `assembleRelease` 仍会产出未签名 APK。仓库不提交任何
keystore 或密码。

产物在 `src-tauri/gen/android/app/build/outputs/apk/` 下。调试包由 Android
调试密钥签名，可直接 `adb install -r`；AAB、Play 分发和 CI release 签名尚未
接入。`.github/workflows/android.yml` 在 ubuntu-24.04 上对 arm64 与 x86_64
两个 ABI 构建 debug APK，跑 `mobile:static`、`apksigner verify`、
`aapt2 dump badging` 和 16 KB `zipalign -c -P 16` 后上传产物；该 workflow
是在本机加入的，尚未在 GitHub 托管 runner 上实际运行。
模拟器的 AVD 创建、启动和验收命令见 [ANDROID-EMULATOR.md](ANDROID-EMULATOR.md)。

`gen/android` 是 `tauri android init` 生成的工程，**整个进仓库**（见
`apps/gui/.gitignore`），构建留下的 `build/`、`tauri.properties`、
`tauri.settings.gradle` 等由它自己的 `.gitignore` 挡住。不要重跑
`tauri android init`：它会覆盖下面的手改资源。

## 进了仓库的是什么

- `apps/gui/src-tauri/gen/android/`：Gradle 工程（AGP 9.3.1 / Gradle 9.6.1 /
  Kotlin 2.2.10）。`KhorApplication.kt` 在 `attachBaseContext` 里、任何
  Activity/ContentProvider/Rust 启动之前设置进程环境（模拟器实测
  `MainActivity.onCreate` 已经太晚，Rust 会把仓库落到只读的 `/`）；
  `MainActivity.kt` 安装安全区/输入法 insets 监听和系统返回键回调；
  `AndroidManifest.xml` 声明网络、相机、通知、振动权限，关闭备份并挂上
  `data_extraction_rules.xml` 排除 `.khor` 身份仓库；`res/` 是 Khor 的图标
  和主题。
- `scripts/android_icon.py`：从唯一安装图标母图
  `apps/gui/src-tauri/icons/Icon.icon/Assets/app-icon.png` 派生 Android
  legacy/round mipmap、adaptive foreground、背景色与 `mipmap-anydpi-v26`。
  改母图后跑 `npm run android:icons`（在 `apps/gui`）。
- `apps/gui/native-files/android/.../KhorFilesPlugin.kt`：Rust 原生适配器。
  `open` 继续用 FileProvider 把 app 缓存里的原件只读交给 `ACTION_VIEW`；
  新增 `openUrl`（系统浏览器）、`pickFolders`（SAF 目录）、`pickFile`
  （SSH 密钥文件，复制进 app 私有目录）、`saveAs`（`ACTION_CREATE_DOCUMENT`）、
  `vibrate`（触觉）与 `setSystemBars`（状态栏/导航栏图标明暗）。
  `load()` 里注册 `ConnectivityManager.registerDefaultNetworkCallback`，
  默认网络或传输方式变化后经 JNI 通知 Rust；`onDestroy()` 注销。
- `apps/gui/native-files/src/lib.rs`：插件命令的 Rust 包装；
  `apps/gui/src-tauri/src/lib.rs` 的 Android 分支接入 `term_pick_folders`、
  `pick_key_file`、`pick_paths`、`file_handoff_save`、`open_link`、
  `haptic` / `bell_haptic` / `joy_haptic`、`set_window_theme` 与网络 JNI。
- `apps/gui/src-tauri/src/lib.rs`：`notify_finished` 改为 async 并在
  `off_main` 上调用插件（首次通知权限弹窗期间不冻结 WebView）；
  `Java_cloud_khor_files_KhorFilesPlugin_nativeNetworkChanged` 把 Android
  默认网络变化送进 resident 的 `mobile_network_changed`，并 `rejoin::kick`；
  `AndroidSystemUiGuard` 在 SAF/另存/通知权限往返期间不把 Activity 的暂停
  当成退后台。
- `crates/node/src/tree.rs`：Android 的独占重命名用直接内核 syscall
  （`renameat2` 的 `RENAME_NOREPLACE`；bionic 的 libc 包装到 API 30 才有，
  低于本 app 的 minSdk 24）；不支持的 ABI 拒绝，不退回 precheck + rename。
  没有它，SAF 目录暂存、远端目录落盘和本机重命名都会失败。
- `crates/net/src/atomic.rs`：Android 的 SELinux 禁止 `untrusted_app` 对
  应用数据文件建硬链接，身份密钥和根密钥的原子发布改用
  `renameat2(RENAME_NOREPLACE)`；仍然拒绝覆盖已有身份。
- `crates/fslock`：Rust 标准库的文件锁在 Android 上返回
  “try_lock() not supported”；Android 用 bionic 的 `flock(2)`，其他平台沿用
  std。文档传输状态门、会话行锁、同步块锁、节点 agent/import 锁与文件移交
  租约都经过它。
- 前端：`lib/here.ts` 对 Android app 关掉 `pagesHere`（没有内嵌网页）并隐藏
  「借网」；聊天/终端/Markdown 的链接改走系统浏览器，Android 的导航里不
  出现浏览器落点；`lib/viewport.ts` 接 `__khorAndroidInsets`，把系统栏与
  IME inset 折算成 `--safe-top`/`--safe-bottom` 和键盘让位；`App.tsx` 安装
  `__khorAndroidBack`，系统返回先关可见弹层/菜单/附件面板，再按左缘滑动的
  同一目的地返回；隐藏的关闭态 `<dialog>` 不再吞返回或 Escape；Android 上
  不再启用页面自己的左缘手势。
- `apps/gui/scripts/check-mobile-static.mjs`：`mobile:static` 的 Android 源码
  契约（manifest 权限与备份规则、KhorApplication 环境含 TMPDIR、insets/
  返回键、SAF 插件命令与网络监听 JNI、链接路由、Android 独占重命名与文件锁、
  身份原子发布、图标资源、异步通知）。

## 启动与手机边界

- **数据根**：`KhorApplication.installEnvironment()` 在 `attachBaseContext`
  里设 `HOME` 和 `KHOR_HOME` 到 `filesDir`、`TMPDIR` 到 `cacheDir`（Rust 的
  `temp_dir()` 否则回落到只读的 `/tmp`）、`LANG` 到系统语言、`KHOR_NAME` 到
  机型、`KHOR_ANDROID_ID` 到 `Settings.Secure.ANDROID_ID`。Rust 因此照常使用
  `Node::root_from_env()`；`Node::root_from_env_default()` 与
  `Node::claim_store_stamp()` 也把 Android 当应用沙箱。
- **身份**：`crates/node/src/hardware.rs` 读取 `KHOR_ANDROID_ID` 再做与
  macOS/Linux/iOS 相同的哈希；`ANDROID_ID` 随应用签名密钥、用户和设备
  变化，不随改设备名变化。身份密钥首次创建经 `renameat2` 发布；硬链接被
  SELinux 拒绝时不再失败。
- **系统栏**：`MainActivity` 在 `decorView` 上监听
  `systemBars() | displayCutout()` 与 `ime()`，把 CSS 像素写给
  `window.__khorAndroidInsets`；页面没加载完时延后重推几次。终端输入区
  聚焦后 `data-keyboard`、`--app-h`/`--kb` 生效，键盘上方工具栏与终端
  行数重排。
- **返回**：`OnBackPressedCallback` 先调页面 `__khorAndroidBack()`；页面
  处理了（关闭可见表层或返回上一级）就留在前台，否则 `moveTaskToBack`。
  隐藏/关闭态弹层不算可关闭表层；没有页面可见表层时不会直接销毁 WebView。
- **通知/相机**：仍用官方 `tauri-plugin-notification`（`2.8.1`）与
  `tauri-plugin-barcode-scanner`（`capabilities/scan.json` 已含 android）。
  `POST_NOTIFICATIONS`、`CAMERA` 权限由 app manifest 明示。
  `notify_finished` 异步运行；模拟器验证了首次授权、拒绝与已授权三种路径，
  权限弹窗不再冻结 WebView。相机权限弹窗由 `scanTicket` 在
  `scanner.requestPermissions()` 外包住 `scan_ui_begin`/`scan_ui_end`，
  使 `AndroidSystemUiGuard` 覆盖这次系统 UI 往返（只包权限弹窗，不包相机
  预览；扫码中按 Home 仍会正常挂起）。
- **网络切换**：`KhorFilesPlugin` 监听 `ConnectivityManager` 的默认网络
  与传输方式，变化经 JNI 调 `khor_node::link::mobile_network_changed` 和
  `khor_gui_core::rejoin::kick`，不依赖被暂停的页面 JS。首次回调只建立
  基线；传输方式变化或可用性翻转才通知。
- **生命周期**：打开 SAF 目录/文件、另存或通知权限弹窗时，Activity 会暂停，
  但这不是退后台；Rust 的 `AndroidSystemUiGuard` 在这类系统 UI 往返期间
  让 resident 保持连接。去系统浏览器或 Home 仍按 Tauri 的
  `WindowEvent::Suspended/Resumed` 挂起和恢复；没有 iOS 的前台服务/后台
  推送宽限，真正后台期间的长传输不保证完成。
- **无内嵌网页**：Android 首版不做 `phone_page` 的 Kotlin WebView 实现。
  `open_page` 仍以 `page-needs-desktop` 拒绝；普通超链接交给系统浏览器；
  浏览器落点和机器卡「借网」不出现。需要经某台电脑的 `localhost` 打开的
  内网页，Android 首版不支持。
  2026-12-15 的三轮一次性探针验证了：`ProxyController` 进程级代理 + 第二
  WebView 可通过本地 HTTP 代理加载不可解析主机名；真实 `borrow_web`
  隧道也能把 `http://127.0.0.1.nip.io:18080/` 送到宿主机回环服务，同时
  支持 HTTPS/CONNECT、302 重定向与 POST 表单，且
  Tauri 主 WebView 的 IPC 不受影响（见
  [ANDROID-EMULATOR.md](ANDROID-EMULATOR.md)「内嵌网页代理探针」与
  「真实 borrow 代理验证」）。关键注意：Chromium 对 `127.0.0.1` 目标
  默认绕过代理，Android 原生页面需要显式 loopback 方案。`pagesHere`
  仍未恢复；几何/IME/生命周期/Cookie 隔离、HTTPS/POST/WS 等见
  [ANDROID-NEXT.md](ANDROID-NEXT.md) P2。
- **PDF/Office**：Android 没有 iOS Quick Look/PDFKit 的原生呈现；
  PDF 走页面里的 PDF 预览或「用其他应用打开」，Office 走页面渲染/提取或
  外部应用。

## 还没验到 / 首版限制

- **真机验收尚未完成**。模拟器已验证 API 36 x86_64 与 API 37/16 KB
  x86_64（记录见 [ANDROID-EMULATOR.md](ANDROID-EMULATOR.md)）；真实 arm64
  设备、相机真实扫码（模拟器预览为黑屏）、中文输入法组字、挖孔/刘海与
  横屏、通知点击、通知拒绝后再次请求、切网恢复时长、后台传输等仍需真机过
  一遍。`docs/IOS.md` 真机清单里的键盘/相机/安全区项对 Android 同样适用。
- **API 24–29 / 旧 WebView**：API 29 模拟器（Android 10，系统 WebView 74）
  能安装并启动，JS 在 `chrome74` 目标 + polyfill 下能跑，但 Tailwind 4 的
  CSS 完全不生效；现在会显示「需要更新 Android System WebView」提示页。
  真正可用需要约 WebView 111+（更新的系统 WebView 或 Android 10+ 真机）；
  API 29 + 新 WebView 的组合未在模拟器验证。API 24 镜像在本机模拟器
  （WHPX/Emulator 37.3.10）启动后 adb shell 长时间无响应，未能完成测试；
  旧内核 `renameat2`、IME 双重扣高、横屏左右安全区、`adjustResize` 差异
  仍未验证。
- **生命周期**：`AndroidSystemUiGuard` 只覆盖本应用发起的 SAF/另存/通知
  权限往返；去浏览器、Home、锁屏仍会挂起节点，回来时恢复并重新入网。
  相机权限弹窗现在也纳入该保护（`scan_ui_begin`/`scan_ui_end`）；相机预览
  本身不包住，离开 app 仍挂起。没有 iOS 的
  `push_grace` 后台传输宽限或前台服务，也没有 `ProcessLifecycleOwner`
  级别的后台事实源。
- **网络切换**：已接默认网络回调和 resident 唤醒；飞行模式实测 `usable` 翻转，
  但切 Wi-Fi/蜂窝、后台期间网络变化后的补报时机、省电策略与真机恢复时长
  未验证。
- **SAF 目录**：先由 Kotlin 复制整棵树到 cache，再由 Rust
  `term_drop_stage_native` 复制到 app 暂存；Kotlin 复制已按 Rust 同一预算
  （200 MB、20,000 条目、深度 64）边读边计数，超限立即失败并清掉 cache
  批次。复制期间在通知栏显示 “Copying selected folder / N items · M MB”
  （带 Cancel action，需要通知权限）；取消是协作式的（在 provider
  枚举/读取返回后生效），取消后 JS 得到空选择 `[]`、通知清除、cache
  批次删除；每个文件写入前检查 cache 分区的 `usableSpace`（预留 8 MB），
  不足则失败并清理。仍没有 in-app 进度 UI；通知权限被拒时没有取消入口；
  低磁盘失败路径未实测；大目录在触及上限前已经复制的部分不可恢复。选中后
  `tree::rename_new` 的 Android 分支保证最终落盘不覆盖已有名字。
- **保存/分享**：`file_handoff_save` 用 `ACTION_CREATE_DOCUMENT` 让用户选
  保存位置；「用其他应用打开」仍是 FileProvider + `ACTION_VIEW`。
  没有 Android 的系统分享面板路径，也没有 MIME 未知扩展名的应用推荐；
  `open_link` 收到 app 私有 `files/`、`cache/` 下的 `file://` URI 时先映射为
  FileProvider content URI 再交给系统（终端里指向已落地原件的链接可用）；
  远程机器路径或共享存储路径会明确返回 `File is outside the app's shared
  cache`，不再触发 FileUriExposedException。
- **通知**：`notify_finished` 异步并经 `off_main` 调用
  `tauri-plugin-notification 2.8.1`；模拟器验证了首次允许、拒绝与已授权
  路径。仍没有权限引导页，通知点击回到会话、渠道/声音定制尚未验收。
- **签名与分发**：`app/build.gradle.kts` 已支持 env/`keystore.properties`
  的 release 签名和 R8 优化。验收时用 Android Debug keystore 签了一个
  arm64 release APK、双 ABI universal APK 与 universal AAB 做 R8 冒烟
  （都不是生产密钥）；仓库没有正式 keystore，没有 Google Play 或
  GitHub Release 接入。`docs/RELEASE.md` 的「Android 安装包尚未接入分发」
  仍然成立。
- **CI**：`.github/workflows/android.yml` 已加入 Android debug APK 的
  arm64/x86_64 构建、static/apksigner/zipalign 检查和上传；本地只验证了
  YAML 可解析，尚未在 GitHub 托管 runner 实际运行。当前构建与模拟器证据
  来自本机 Windows 工具链。
- **安全公告**：Tauri 核心已升到 `2.12.7`，覆盖 `GHSA-w28w-mhc8-qvjv`
  的修复版本；`tauri-plugin-notification` 与 NPM API 已对齐到 2.12 线。
- **Android 上的 Khor Agent MCP worker**：`current_exe()` 在 Android app 里
  是 `/system/bin/app_process64`，不能重入为 Rust worker。本版在 Android 上
  禁用 remote-cancel discovery，并让 `mcp_worker::Worker::spawn` 返回明确
  不支持；手机仍不托管会话/本地 agent 执行。若要让手机本地运行 Khor
  Agent 的 MCP 工具，需要进程内 worker 或单独的 native helper（见
  [ANDROID-NEXT.md](ANDROID-NEXT.md)）。
- **完整迁移缺口**：Android 没有内嵌网页/借网与页面子 WebView（代理探针
  只验证了架构前提）；系统分享已接入（`file_handoff_share`）；SAF 复制
  仍无进度/取消 UI；没有生产 release keystore/Play 分发与已运行的托管
  CI；这些属于完整迁移的后续工作。

## 验证记录

2026-12-15，Windows 10.0.26100 x86_64；Rust 1.95.0、Node 22.19.0、npm 11.6.2、
JDK 17.0.6、`cargo-tauri` 2.12.4、Tauri crate 2.12.7、
`tauri-plugin-notification` 2.8.1、`@tauri-apps/api` 2.12.5、Gradle 9.6.1、
AGP 9.3.1、Android SDK `android-37.0`/`android-36`、Build-Tools 37.0.0、
NDK 29.0.14206865；模拟器 Android Emulator 37.3.10 + API 36
`google_apis;x86_64` + API 37 `google_apis_ps16k;x86_64`（16 KB 页）+ WHPX。

- `npm run mobile:static`：通过（含 Android 源码契约）。
- `npm run build`（`tsc --noEmit` + `vite build`）：通过；x86_64 与 aarch64
  构建都重新跑过。
- Rust：`x86_64-linux-android` 与 `aarch64-linux-android` 的 `khor-gui`
  库均编译通过；Kotlin/Gradle `assembleUniversalDebug` 两个 ABI 均通过。
- `x86_64` 调试 APK（模拟器验收包，`.so` 已 strip 调试符号）：
  303,143,370 bytes；SHA-256
  `E30D08D7F22537AC374292BDCC0259053597E108A44D47A7EC1B556A9008D707`。
- `aarch64` 调试 APK（真机安装包，`.so` 已 strip 调试符号）：
  265,787,846 bytes；SHA-256
  `81FECD87B3096A9063377497BA09660358816FF1A01CC4274AAA0B0BF90320FB`。
- APK 检查：`aapt2 dump badging` 为 `io.github.colehank.khor`、versionName
  `0.2.0`、versionCode `2000`、minSdk `24`、targetSdk `37`；权限含
  INTERNET / ACCESS_NETWORK_STATE / CAMERA / POST_NOTIFICATIONS / VIBRATE；
  manifest 中 `allowBackup=false`、`fullBackupContent=false`、
  `dataExtractionRules` 指向排除 `.khor` 的规则、窗口软键盘模式
  `adjustResize`、FileProvider authority 为
  `io.github.colehank.khor.khor.files`。`apksigner verify` 通过
  （APK Signature Scheme v2，Android Debug 证书）。APK 内含
  `lib/<abi>/libkhor_gui.so`、`libc++_shared.so` 及
  `res/xml/data_extraction_rules.xml`；验证用 stripped 库仍导出
  `Java_cloud_khor_files_KhorFilesPlugin_nativeNetworkChanged`。
- 模拟器实测（详见 [ANDROID-EMULATOR.md](ANDROID-EMULATOR.md)）：冷启动、
  主界面/设置、配对 `host-lab` 与 Direct 同步、远程终端发命令并回显、
  SAF 目录/单文件选择、导出另存、FileProvider 打开、外部 Chrome、
  通知允许/拒绝、键盘与安全区、系统返回、通知权限与 SAF 期间不误休眠、
  飞行模式网络 `usable` 翻转。日志证据保存在
  `F:\#Gong\#AI4S\khor\artifacts\android\emulator\final-lifecycle-network.log`
  与同目录截图/UI XML。
- API 37 / 16 KB 页大小（`khor-api37-16k`，`getconf PAGE_SIZE=16384`）：
  最终 x86_64 调试 APK 安装、冷启动、`.khor` store、`tabs_open`、飞行模式
  网络回调和 SAF/guard 均通过；`_mcp_worker` 崩溃循环在修复后计数为 0；
  选择 70 层嵌套目录时 Kotlin 预算拒绝并清理 cache。
  两个 ABI 的调试 APK 均通过 `zipalign -c -P 16 -v 4`，`libkhor_gui.so` 的
  `LOAD` 段 `p_align` 都为 `0x4000`。
- **相机权限弹窗**：API 37 上撤销 `CAMERA` 后走 Machines → New → Khor Host
  → Join network 触发系统权限弹窗；日志出现
  `khor front: system UI still using this app; keep the resident awake`，
  拒绝后 UI 显示“没有相机权限”；按返回键再按 Home 仍记录
  `Background ... Suspend`，回到 app 记录 `Foreground ... Resume`，证明
  `scan_ui_end` 已释放 guard。证据：
  `artifacts/android/emulator/23-api37-camera-permission.png` 与
  `camera-guard-permission.log`（验证包为上面的 x86_64 调试 APK）。
- **SAF 复制进度/取消**：API 37 上用 SAF 选 `Download/saf-progress`
  （2×80 MB 文件）时通知栏出现 “Copying selected folder / 2 items · 0 MB”
  与 Cancel action（截图 `emulator/25-api37-saf-copy-notification.png`），
  复制在 1.25 s 内完成并记录 `done entries=3 bytes=167772160`。另用含
  2000 个小文件的 `Download/saf-many` 启动复制后点击通知 Cancel：日志
  `cancel requested` → `stopped: Folder copy cancelled`，通知被清除，
  `term_pick_folders` resolve 为 `[]`（不是错误），缓存批次被清理。
  证据：`emulator/saf-copy-progress-cancel.log`（验证包为
  `f404fee0d` 构建的 debug x64，303,165,996 bytes，SHA-256
  `E00E1FEBFC0523B29B9D01C508099A790D2F9D08EE3A006BAB6FBB1799EC8C22`）；
  最终产物统一重建后，x64 release 也复验了同一取消路径（证据
  `emulator/saf-copy-release-cancel.log`）。
- `x86_64` release 冒烟 APK（AGP 9.3 `optimization.enable=true`，R8 代码/
  资源优化；用 Android Debug keystore 签名，**不是生产 release 密钥**）：
  203,036,529 bytes；SHA-256
  `400BC0ECA460862F5D7E27E1F054729F046F0135B7CFB7F955BF8CDC59039B3C`；
  `apksigner verify` 与 16 KB `zipalign` 通过。R8 mapping 中
  `cloud.khor.files.KhorFilesPlugin` 保持原名；API 37/16 KB 上安装、冷启动、
  `KhorApplication` 环境、`tabs_open`、`notify_finished`（通知栏出现
  `Khor release` / `R8 notification test`）、`term_pick_folders`（取消返回
  `[]`）与飞行模式网络回调（`usable=false/true`）均正常，`_mcp_worker`
  崩溃计数为 0。最终一轮重建后的 x64 release 在 API 37 上再次验证冷启动、
  `host-lab` Direct、`tabs_open`、`notify_finished`（通知栏
  `Khor final release`）与 `file_handoff_share_supported=true`，
  `_mcp_worker` 仍为 0；随后在同一 release 包上选择 `Download/saf-many`
  并在通知栏取消，日志 `start saf-many` → `cancel requested` →
  `stopped: Folder copy cancelled`，JS resolve `[]`（证据
  `emulator/saf-copy-release-cancel.log`）。模拟器刚启动的 1–2 分钟内容易系统级 ANR/白屏，
  等稳定后重启 app 正常，不是 app 回归）。另构建了：
  - arm64 release 冒烟 APK：`185,784,173` bytes，SHA-256
    `7D1A995A79014786E0D61DEE7AFD9F7AA31831D263ABA26EE5875DC165DF29E6`；
  - 双 ABI universal release APK（arm64-v8a + x86_64）：`370,645,172` bytes，
    SHA-256 `69CAD1ABCD98D0B5505374397BC51CCB1248CD61B676630170B5286A5CD5B027`；
  - 双 ABI universal AAB：`169,170,091` bytes，SHA-256
    `AB19BB8E83148E571B0CF151F76FA5475B81AF4B58B2D7658F4C601E99817B86`。
  这些 release 产物都含 frontend assets、通过 `apksigner` 与 16 KB
  `zipalign`，但都用 Android **Debug keystore** 签名；生产 keystore、
  Play 分发和真实 arm64 运行仍未全部验证（2026-12-15 真机验收见
  `ANDROID-REAL-DEVICE.md`）。最终一轮统一重建自 `4f8902407`
  （`f404fee0d` 的相机权限 guard + 系统分享 + SAF 复制进度/取消，
  加上 Windows 路径在 POSIX 上取 basename 的修复，以及 AGP 9 R8 下
  ML Kit 条码扫码 release 崩溃的修复）；旧的 x86_64-only
  AAB 冒烟已被 universal AAB 取代。
- `file://` 终端链接：在 API 37 的 debug 与 release 包上打开
  `file:///data/user/0/io.github.colehank.khor/files/file-link-test.txt`
  时解析为 FileProvider content URI 并弹出系统 ResolverActivity，
  `open_link` 返回成功；`file:///system/etc/hosts` 被明确拒绝为
  `File is outside the app's shared cache`，未出现 FileUriExposedException。
- **系统分享**：`file_handoff_share` 在 API 37 上对一份完成传输的原件弹出
  系统 Sharesheet（`com.android.intentresolver/.ChooserActivityLauncher`），
  列出 Quick Share / Messages / Gmail / Drive / Chrome 等目标；文件以
  FileProvider 只读 URI + `ClipData` 传递。按返回回到 app 后记录
  `Foreground ... Resume`。Sharesheet 视为真实离开 app（期间
  `Background ... Suspend`，不套 `AndroidSystemUiGuard`），避免把“分享给
  别的 app”误当成权限弹窗。证据：
  `artifacts/android/emulator/24-api37-share-sheet.png`、
  `emulator/share-sheet.log`。界面新增 `data-file-share` 按钮
  （`gui.chat_file_share`），仅在 `file_handoff_share_supported` 为真的
  Android 上出现。Sharesheet 弹窗的实测包为 `fcf5bada5` 的 debug x64
  （303,143,370 bytes，SHA-256
  `857B65BAE5C6CB9989C06E6EADB3BEA27DD03705F06E15EECA8300BEE9A52532`）；
  随后提交 `c5d672721` 删除其中一处无效的 guard 包装，分享行为不变，最终
  产物已统一重建自 `c5d672721`，并在最终 x64 release 上确认
  `file_handoff_share_supported=true`。
- **API 29 旧 WebView**：Android 10 `google_apis` 镜像自带 WebView
  74.0.3729.185。默认 Vite 目标白屏（`Unexpected token ?`）；加
  `chrome74`/polyfill/`largeHeap` 后 JS 可执行但 Tailwind 4 CSS 完全不生效。
  最终在 `src/main.tsx` 按 `oklch`/`color-mix`/`:has` 能力检测显示
  「需要更新 Android System WebView」中英文提示页（截图
  `22-api29-webview-gate.png`），避免露出坏掉的界面。API 29 + 更新 WebView
  可用性未验证；API 24 镜像在本机模拟器里启动后 adb shell 长时间无响应，
  未能完成测试。
- **未执行**：真实 Android 设备的安装与运行、相机真实扫码、中文组字、
  横屏/刘海、通知点击、后台传输、生产 release 签名与 Play AAB、托管 CI
  实际运行。
  arm64 APK 在 x86_64 模拟器的 ARM 翻译层可以起 UI，但 resident 报
  `serve did not start: Read-only file system`；因此 arm64 包目前只有构建/
  签名验证，原生 arm64 运行仍须真机（不能把翻译层失败当成真机结论）。

**本机验证路径说明**：这台 Windows 环境没有开发者模式/符号链接权限，
Tauri CLI 在 Rust 库编完、准备把 `.so` 符号链接进 `jniLibs` 时被
`Creation symbolic link is not allowed` 挡住（见「怎么构建」的 Windows 前提）。
验证时改为等价的两段：Tauri CLI 先完成前端、Rust 库和
`tauri.settings.gradle`/`tauri.build.gradle.kts` 接线；随后把
`libkhor_gui.so` 与对应 ABI 的 `libc++_shared.so` 复制进 `jniLibs/<abi>`，
用 Gradle 9.6.1 直接执行
`assembleUniversalDebug -PabiList=<abi> -ParchList=<arch> -PtargetList=<target>`
并跳过再次写符号链接的 `rustBuild*` 任务。验收包另用 NDK
`llvm-strip --strip-all` 去掉调试符号以缩短模拟器装卸/启动时间；正式发布包
不应依赖剥离步骤。`npm run android:build` 的端到端脚本在无开发者模式的
Windows 上并未跑通；在开启开发者模式的 Windows 或 Linux/macOS 上应直接走
Tauri CLI 的符号链接路径。

**宿主机回归检查**：`cargo check --locked -p khor-gui`（Windows 宿主 target）
未完成：本机 rustc 1.95.0 在编译 `winapi`/`windows` 依赖 crate 时以
`STATUS_STACK_BUFFER_OVERRUN` 崩溃，失败发生在进入 `khor-gui` 之前。
`cargo test --locked -p khor-net --lib identity` 也因本机 `ring` 的 C 编译
（`cl.exe` D8050）在进入测试前失败。两项不能当作通过证据；Android 目标
编译、Gradle 与模拟器实际运行是本次验证依据。
