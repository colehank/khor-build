# Android 模拟器验收记录

> 2026-12-15。本文记录在 Windows 主机上用 Android Emulator 实际安装、
> 启动并操作 Khor 的过程与结果；构建前提仍见 [ANDROID.md](ANDROID.md)。
> 模拟器通过不等于真机全部通过；未验证项集中在文末。

## 环境

- 主机：Windows 10.0.26100 x86_64；Android Emulator `37.3.10`；
  WHPX 加速（`emulator -accel-check`：`WHPX(10.0.26100) is installed and usable`）。
- 镜像 1：`system-images;android-36;google_apis;x86_64`（`x86_64-36_r07`，
  Android 16 / API 36）；镜像 2：`system-images;android-37.0;google_apis_ps16k;x86_64`
  （`x86_64-ps16k-37.0_r08`，Android 17 / API 37，16 KB 页大小）；
  另用过 `system-images;android-29;google_apis;x86_64`（Android 10，
  WebView 74）做旧 WebView 验收，以及 `android-24;google_apis;x86_64`
  尝试最低 API（启动失败，见下文）。
- AVD：`khor-api36`，设备模板 Pixel 7（1080×2400，420 dpi），
  数据分区 6 GB；启动命令：

  ```powershell
  emulator -avd khor-api36 -accel on -gpu auto `
    -no-snapshot -no-boot-anim -no-audio -cores 4 -memory 4096
  ```

- 模拟器首次启动用 `-no-snapshot`；确认 `adb devices` 出现
  `emulator-5554` 且 `getprop sys.boot_completed` 为 `1`。
- 第二个 AVD `khor-api37-16k`（同样 Pixel 7，6 GB 数据分区，4 GB RAM）用于
  API 37 + 16 KB 页大小验收，启动时换 `-port 5556`。本机用旧
  `avdmanager` 创建后 `.ini` 写出了 `target=android-0`，这会让 gfxstream
  广播 `ReadColorBufferDma` 而 API 37 的 `mapper.ranchu` 断言崩溃
  （`SurfaceFlinger ... RegionSampling ... hasReadColorBufferDma`，表现为
  system_server 反复重启、`pm` 不可用）。把
  `F:\khor-avd\khor-api37-16k.ini` 改为 `target=android-37.0` 后启动稳定；
  这是模拟器/系统镜像的版本错配，不是 app 崩溃。遇到同样症状先检查
  `target=`，不要把它算作应用失败。
- 本机 `sdkmanager` 直连下载系统镜像过慢，最终把同一官方
  `x86_64-36_r07` 镜像分片下载、解压到 SDK 目录；`emulator` 由
  `sdkmanager` 安装。标准环境直接执行：

  ```powershell
  sdkmanager --sdk_root=$env:ANDROID_HOME `
    "emulator" "system-images;android-36;google_apis;x86_64"
  ```

## 构建与安装

`x86_64` 调试包：

```powershell
cd apps/gui
npm ci
npm run android:build:x64
```

本机没有 Windows 开发者模式/符号链接权限，Tauri CLI 在 Rust 库编完后仍会
卡在 `.so` 符号链接；验收用的 APK 按 [ANDROID.md](ANDROID.md)「本机验证
路径说明」用 Tauri CLI 生成接线 + 手工复制 `libkhor_gui.so`/
`libc++_shared.so` + Gradle `assembleUniversalDebug` 组装。为了在模拟器上
快速装卸，测试包对 `libkhor_gui.so` 做了 `llvm-strip --strip-all`
（只去掉符号/调试信息；JNI 导出符号仍在 `.dynsym`）。正式构建不应依赖
这个剥离步骤。

```powershell
adb -s emulator-5554 install -r app-universal-debug.apk
adb -s emulator-5554 shell am start -W \
  -n io.github.colehank.khor/.MainActivity
```

调试 WebView 可打开 CDP：`adb forward tcp:9222
localabstract:webview_devtools_remote_<pid>` 后访问
`http://127.0.0.1:9222/json`。截图必须先在设备上 `screencap -p` 再
`adb pull`（PowerShell 直接重定向二进制会损坏 PNG）。

## 已跑通的场景

以下都在 API 36 x86_64 模拟器、绑定宿主机上的隔离节点 `host-lab`
（`KHOR_HOME=F:\khor-host\home`，`khor serve`）时完成：

| 场景 | 实际操作与结果 |
|---|---|
| 冷启动/主界面 | 装卸 APK 后冷启动成功；Sessions 列表、底部五栏、字体与安全区正常渲染。 |
| 配对与同步 | 手机从 Machines → New → Khor Host → Join network，经相机权限（模拟器无可用预览）切到手工接线；粘贴 `khor invite` 的 ticket 后加入 `host-lab`，宿主机 `khor devices` 看到手机，手机 Machines 显示 `host-lab` 为 Direct，`sync_now` 正常。 |
| 远程终端 | 宿主机 `khor open -d --title lab-shell -- cmd.exe` 建会话；手机同步后打开 `lab-shell`，终端显示 PowerShell/CMD 提示符，输入 `echo ...` 并收到回显。 |
| 软键盘/安全区 | 点终端输入区后系统键盘出现；页面 `data-keyboard`、`--app-h` 生效，工具栏抬到键盘上方；返回键先收键盘，页面恢复，再返回回到上一级。 |
| 系统返回 | 在机器/设置/配对弹层中返回先关表层；根列表返回调用 `moveTaskToBack`，前台切回桌面；曾修掉隐藏 `<dialog data-state="closed">` 吞返回的缺陷。 |
| SAF 目录 | 直接调用 `term_pick_folders` 打开系统目录选择器，选 Download/khor-test/folder 并 ALLOW；Rust 暂存目录中 `a.txt`/`b.txt` 内容完整，Kotlin cache 批次被清理。 |
| SAF 单文件 | `pick_key_file` 选择 Download/khor-test/sshkey.txt；文件复制到 `files/khor-imports/<uuid>/sshkey.txt`。 |
| 导出另存 | `file_export_begin/append/finish` 生成 30 字节文件，`file_handoff_save` 打开 `ACTION_CREATE_DOCUMENT`，保存到 Download/khor-test/khor-export.txt，内容一致。 |
| 打开原件 | 对同一 ready id 调 `file_handoff_open` 返回成功，弹出系统解析器（ResolverActivity）；模拟器镜像没有默认文本查看器。 |
| 外部浏览器 | `open_link` 打开 `https://example.com` 落到系统 Chrome。 |
| 通知 | 新装后首次 `notify_finished` 弹 Android 13+ 通知权限：允许后通知实际出现在通知栏；拒绝后无通知、Promise 正常返回；第二次调用在权限已授予时可立即发布。 |
| 通知权限期间不冻结 | 权限弹窗显示时页面仍可执行 CDP 脚本（如 `1+1`），日志只有 `system UI still using this app; keep the resident awake`，没有 `Suspended`；允许后通知真实发布。 |
| 系统选择器/权限弹窗不误休眠 | SAF 目录选择器打开期间日志同样只有 `system UI still using this app; keep the resident awake`；取消返回后恢复。去 Chrome 仍正常打印 `Background ... Suspend`，回 app 打印 `Foreground ... Resume`，且新 Tauri 不再出现旧的 `android context was not initialized` 日志。 |
| 网络切换回调 | 飞行模式切换时 `KhorNetwork` 打印 `default network changed: 2 -> 0` / `0 -> 2`，JNI 侧打印 `khor android network: usable=false/true`；stripped `.so` 的 `.dynsym` 仍导出 `Java_cloud_khor_files_KhorFilesPlugin_nativeNetworkChanged`。 |
| 内容标签文件锁 | 直接调用 `tabs_open`（kind=content）和 `tabs_list` 成功；说明 Android 上 `tabs.rs` 的 `lock`/`unlock` 已走 `flock`，不再报 `try_lock() not supported`。 |
| SAF 深度预算 | 在 Download 下创建 70 层嵌套的 `khor-too-deep` 并用系统目录选择器选中；Kotlin 在复制阶段立即以 `Folder is nested too deeply` 拒绝，`cache/khor-picked` 未留下批次（Rust 侧统一显示 `Native folder selection is unavailable on this device`）。 |
| `file://` 链接 | app 私有 `files/file-link-test.txt` 经 `open_link` 映射为 FileProvider content URI，弹出系统 ResolverActivity；`file:///system/etc/hosts` 返回 `File is outside the app's shared cache`，无 FileUriExposedException。debug 与 R8 release 包都验证过。 |
| 返回表层判定 | DOM 注入被动通知（`role=dialog data-notice-island`）、`data-state=closed` 对话框、忙的附件面板后 `__khorAndroidBack()` 均返回 `false`；注入图片标注层返回 `true`。 |
| 文件投递 | 宿主机 `khor drop --on <手机名> <file>` 把文件放到手机 `files/khor-drop/`，文件大小一致。 |

## API 37 / 16 KB 页大小

在 `khor-api37-16k`（API 37、`getconf PAGE_SIZE=16384`）上单独验收：

| 项目 | 结果 |
|---|---|
| 系统属性 | `ro.build.version.sdk=37`、`getconf PAGE_SIZE=16384`，机型 `sdk_gphone16k_x86_64`。 |
| 安装/启动 | x86_64 调试 APK 安装成功，冷启动到 Sessions 页面；`KhorApplication` 正常设置环境，`files/.khor` 创建了 `identity.key`、`owner`、`endpoint.json` 等。 |
| 文件锁 | `tabs_open`（kind=content）在 API 37 上成功，未出现 `try_lock() not supported`。 |
| 网络回调 | 飞行模式开关触发 `KhorNetwork default network changed: 2 -> 0 network 100 -> 0` / `0 -> 2 network 0 -> 101`，JNI 打印 `usable=false/true`。 |
| SAF/生命周期 | `term_pick_folders` 打开系统选择器期间只出现 `system UI still using this app; keep the resident awake`；取消后 Promise 返回 `[]`。 |
| MCP 子进程循环 | 修复前 `app_process64 _mcp_worker` 每秒崩溃（`ANDROID_DATA environment variable unset`）；修复后的最终 debug APK 在 API 37 与 API 36 上启动后，`logcat -b crash` 中该崩溃计数为 0；API 37 上 `tabs_open` 与网络回调仍正常。 |
| release/R8 冒烟 | 用 Debug keystore 签名的 x86_64 release APK 在 API 37/16 KB 上安装并冷启动成功；`KhorApplication` 环境、`tabs_open`、通知（`notify_finished` 后通知栏出现标题/正文）、`term_pick_folders`（取消返回 `[]`）和网络回调均正常；`_mcp_worker` 崩溃计数为 0；R8 mapping 保留 `cloud.khor.files.KhorFilesPlugin`。 |
| 16 KB 对齐 | 两个调试 APK 的 `zipalign -c -P 16 -v 4` 均 `Verification successful`；两个 ABI 的 `libkhor_gui.so` 的 `LOAD` 段 `p_align` 均为 `0x4000`。 |

API 37 首次打开时系统 Launcher 可能因模拟器刚启动而 ANR，关掉 Launcher
ANR 后 Khor 正常；这不是 Khor 的 ANR。模拟器 `-gpu auto` 配合修正后的
`target=` 可稳定启动 16 KB 镜像。

## API 29 / 旧 WebView 与 API 24 尝试

- `khor-api29`（Android 10，`ro.build.version.sdk=29`，`PAGE_SIZE=4096`，
  `dumpsys webviewupdate` 显示 `com.google.android.webview
  74.0.3729.185`）：APK 能安装并冷启动，`.khor` store 正常创建。
  - 默认 Vite 7 目标：`Uncaught SyntaxError: Unexpected token ?`（旧 WebView
    不支持 `?.`/`??`），页面空白。
  - 加入 `chrome74` 目标、`largeHeap` 与 `src/lib/polyfills.ts` 后，JS 能跑、
    Sessions 文本能读到；但 Tailwind 4 的 `@layer`/`oklch`/`color-mix`/`:has`
    在 WebView 74 不生效，页面布局和内联 SVG 尺寸完全错乱（截图
    `21-api29-polyfills.png`）。
  - 最终 `main.tsx` 对缺少这些 CSS 能力的 Android WebView 显示中英文
    「需要更新 Android System WebView」提示页（截图
    `22-api29-webview-gate.png`），不再展示不可用界面。API 29 上仍会看到一条
    16 MB Java 堆的 `OutOfMemoryError` 日志（WebView 资产拦截分配 3.9 MB
    主 bundle；进程还能显示提示页，`largeHeap=true` 已写入 APK manifest）。
  - 结论：**stock WebView 74 不能跑 Khor 的真正界面**；真机需要更新
    Android System WebView（约 111+）或使用带新版 WebView 的设备。
- 从 API 37 镜像取出 `com.google.android.webview` 145.0.7632.218
  （`WebViewGoogle.apk`，200,789,512 bytes）检查：`minSdkVersion=32`，
  不能安装到 API 29；当前主流 WebView 已不再支持 Android 10。实际可用基线
  更接近 Android 12+ 或厂商仍提供的较旧 WebView 111+ 版本。
- API 24（`system-images;android-24;google_apis;x86_64`）创建的
  `khor-api24` 在本机 Emulator 37.3.10/WHPX 下 `adb devices` 显示 online，
  但 adb shell 在 6 分钟内始终无响应，没有进入可测试界面；已删除该 AVD 与
  镜像，不能算作 app 的验证结果。

## 内嵌网页代理探针（2026-12-15）

为验证 `docs/ANDROID-NEXT.md` P2 的两个硬前提，在 API 37（WebView 145）
上用一次性探针（未提交到产品代码）做了如下实验：

1. 宿主机启动一个最小 HTTP 代理（`0.0.0.0:18088`，对任何请求返回
   `PROBE_VIA_PROXY_OK`），并用 `adb reverse tcp:18088 tcp:18088` 把它
   映射到模拟器的 `127.0.0.1:18088`。
2. Kotlin 侧用 `androidx.webkit:webkit:1.14.0` 的
   `ProxyController.setProxyOverride(ProxyConfig.Builder()
   .addProxyRule("http://127.0.0.1:18088").build(), ...)` 设置进程级代理后，
   向 `android.R.id.content` 添加第二个 WebView，加载不可解析的
   `http://probe.khor.invalid/hello`。
3. 代理日志收到
   `GET http://probe.khor.invalid/hello HTTP/1.1`，WebView 页面文本为
   `PROBE_VIA_PROXY_OK`；此时主 Tauri WebView 仍能执行 IPC `config`
   并返回配置；`clearProxyOverride` 也正常完成。

证据：`emulator/proxy-probe.log`、`emulator/proxy_probe.py`。
注意：直接访问 `http://10.0.2.2:18088` 时 WebView 超时（同端口从
`adb shell nc` 可达，原因未定）；改用 `adb reverse` 的
`127.0.0.1:18088` 后成功。真实 borrow 代理本来就在 app 的
`127.0.0.1` 上，因此验证形态与目标一致，但仍需在真实 `borrow_web`
隧道上复验 HTTP/HTTPS/POST/重定向/WS/WSS。

## 真实 borrow 代理验证（2026-12-15，第二轮探针）

在 API 37 与 `host-lab` 配对后，探针调用真实 `borrow_web`：

- 返回会话 `borrow/7309c520fa05e55c`，本地代理 `127.0.0.1:38607`；
  `/proc/net/tcp` 可见 app UID 在 `127.0.0.1:38607` 上的 LISTEN 套接字。
- 第二个 WebView 经该代理加载 `http://127.0.0.1.nip.io:18080/`，宿主机
  `python -m http.server 18080`（只绑定宿主机，页面内容
  `BORROW_VIA_HOST_OK`）收到 `GET /` 并返回 200；WebView 读到
  `BORROW_VIA_HOST_OK`，证明请求确实经 `host-lab` 出口到宿主机回环服务，
  而非模拟器本地 loopback。
- 同一代理下加载 `http://127.0.0.1:18080/` 却得到
  `ERR_CONNECTION_REFUSED`：Chromium 对 loopback 目标默认绕过代理。
  这要求 Android 原生页面为 `127.0.0.1` 目标准备显式转发方案。
- 代理仍生效时，主 Tauri WebView 的 IPC `config` 仍成功；
  `drop_web_borrow` 与 `clearProxyOverride` 均完成（探针用
  `pages_probe_clear` 验证清除）。

证据：`emulator/borrow-probe.log`、`emulator/borrow-http.log`、
`emulator/borrow-site-index.html`。

第三轮同形态探针又验证了：

- `https://example.com/` 经 borrow 正常返回文档文本（CONNECT/TLS 成立）；
- `http://127.0.0.1.nip.io:18080/redirect` 的 302 最终落在 `/final`，
  页面文本 `BORROW_FINAL_OK`；
- `/post` 的表单自动提交产生 `POST /submit body=probe=post-through-borrow`，
  最终文本 `BORROW_POST_OK`；
- 代理生效时主 Tauri WebView 的 IPC 仍成功，`clearProxyOverride` 正常。

证据：`emulator/borrow-probe2.log`、`emulator/borrow2_server.py`。
WS/WSS、Cookie 隔离、几何/IME、下载/上传、弹窗和 shim 注入尚未验证。

## 模拟器暴露并修掉的 Android 差异

这些不是编译问题，而是 Android 真机约束，已在模拟器上复现并验证修复：

1. **Rust 启动早于 `MainActivity.onCreate` 的环境安装**：首启 session list
   报只读文件系统，仓库落到 `/`。环境安装移到
   `KhorApplication.attachBaseContext`，并设置 `HOME`、`KHOR_HOME`、
   `TMPDIR`、`LANG`、`KHOR_NAME`、`KHOR_ANDROID_ID`。
2. **SELinux 拒绝应用数据文件硬链接**：`identity.key` 发布失败。身份密钥与
   根密钥在 Android 改用 `renameat2(RENAME_NOREPLACE)`；不再依赖
   `std::fs::hard_link`。
3. **Rust 标准库文件锁在 Android 不支持**：`try_lock() not supported`
   使会话列表/同步/文件租约失败。新增 `crates/fslock`，Android 走
   `flock(2)`，并迁移文档传输状态、会话行锁、同步、handoff、内容标签
   （`tabs.rs` 含 `unlock`）、chat、recognition、A2A、runtime/update
   等生产文件锁；便携取消标记的 hard_link 也换成 Android 复制 + 独占
   rename。
4. **隐藏弹层吞系统返回**：关闭的 `<dialog>` 仍在 DOM，按返回不会退后台。
   返回/Escape 只把有布局矩形的表层当成打开。
5. **通知权限同步命令冻结 WebView**：首次权限弹窗期间页面脚本无法执行。
   `notify_finished` 改为 async + `off_main`，并升级
   `tauri-plugin-notification 2.8.1`。
6. **系统选择器/权限弹窗误触发节点挂起**：SAF/另存/通知权限往返期间
   Activity 会暂停。Rust `AndroidSystemUiGuard` 在这类系统 UI 期间不把
   Suspended 转成后台，并且只把真正发过的 Background 与后续 Resumed
   配对；真正去浏览器/Home 仍然挂起。
7. **Android 网络切换无主动通知**：新增 `ConnectivityManager` 默认网络
   监听，JNI 通知 resident 的 `mobile_network_changed` 并重连。
8. **Tauri 安全版本**：升级到 `tauri 2.12.7`、
   `tauri-plugin-notification 2.8.1`、`@tauri-apps/api 2.12.5`，覆盖
   `GHSA-w28w-mhc8-qvjv` 修复版本；升级后旧日志里的
   `ndk-context ... android context was not initialized` 不再出现。
9. **Android 不能把自己重新执行为子进程**：`std::env::current_exe()` 在
   Android app 里是 `/system/bin/app_process64`，不是 Rust 可执行文件。
   remote-cancel 的后台发现每秒尝试 `Worker::spawn`，子进程
   `/system/bin/app_process64 _mcp_worker` 以 `ANDROID_DATA environment
   variable unset` 崩溃，循环消耗 CPU/日志并可能拖出 ANR（在 API 36 debug
   与 API 37/release 上都能复现）。Android 上 `remote_cancel::pump` 不再启动
   discovery，`mcp_worker::Worker::spawn` 返回不支持错误；手机本来就不托管
   会话/agent。若要让手机本地运行 Khor Agent 的 MCP 工具，需要进程内 worker
   或打包一个可执行的 native helper。

## 相机权限弹窗生命周期

API 37 上清掉 app 数据（或撤销 `CAMERA`）后，从 Machines → New → Khor Host
→ Join network 打开配对相机，系统弹出“Allow Khor to take pictures and
record videos?”。此时 logcat 记录：

```text
I/RustStdoutStderr( 7285): khor front: system UI still using this app; keep the resident awake
```

拒绝后页面显示“khor isn't allowed to use the camera”，之后按返回键、再按
Home，日志恢复为 `Background ... Suspend`；回到 app 时出现
`Foreground ... Resume`，说明 `scan_ui_end` 正常释放了 guard。
证据：`emulator/23-api37-camera-permission.png`、
`emulator/camera-guard-permission.log`。相机权限弹窗之外的系统选择器
（SAF、通知权限、另存）仍由现有 `AndroidSystemUiGuard` 命令覆盖。

## 系统分享 Sharesheet

API 37 上与 `host-lab` 重新配对后，用 CDP 调用
`file_handoff_start`（machine=`host-lab`，path=`F:\khor-adb-tmp\share-test.txt`），
轮询 `file_handoff_state` 到 `ready=true`，再调用 `file_handoff_share`。
系统弹出 Sharesheet（`com.android.intentresolver/.ChooserActivityLauncher`），
显示 “Sharing 1 file” 与文件名，列出 Quick Share / Messages / Gmail / Drive /
Chrome 等目标；命令返回 `true`。按返回后 app 回到前台并记录
`Foreground ... Resume`。Sharesheet 打开时记录 `Background ... Suspend`
（视为真实离开 app，不套 system-UI guard）。

证据：`emulator/24-api37-share-sheet.png`、
`emulator/share-sheet.log`。弹窗实测包为 `fcf5bada5` 的 debug x64；
`file_handoff_share` 也出现在界面 `data-file-share` 按钮上。最终产物已统一
重建自 `c5d672721`，并在最终 x64 release 上确认 share 能力为 true。

## SAF 目录复制进度/取消（2026-12-15）

用 CDP 调用 `term_pick_folders` 打开系统 SAF 选择器，经 uiautomator 选择
`Download` 下的测试文件夹：

- `saf-progress`（2×80 MB）：通知栏出现 “Copying selected folder /
  2 items · 0 MB / Cancel”；约 1.25 s 复制完成，logcat 记录
  `done entries=3 bytes=167772160`，通知被移除。
- `saf-many`（2000 个 1 KB 文件）：复制启动后展开通知栏点击 Cancel；
  logcat `start saf-many` → `cancel requested`（约 1.1 s）→
  `stopped: Folder copy cancelled`（约 3.5 s，等待 provider 枚举返回），
  通知消失，`term_pick_folders` 的 JS Promise resolve 为 `[]`。取消后
  cache 批次被删除。

截图与日志：`emulator/25-api37-saf-copy-notification.png`、
`emulator/saf-copy-progress-cancel.log`。验证包为 `f404fee0d` 构建的
debug x64（`E00E1FEB...`）。最终统一重建后的 x64 release
（`67EFEA21...`，R8）也在 `saf-many` 上复验：`start` →
`cancel requested` → `stopped: Folder copy cancelled`，JS resolve `[]`；
证据 `emulator/saf-copy-release-cancel.log`。通知权限被拒时不会显示进度通知，也没有
取消入口；低磁盘失败路径尚未实测。

## 调试备注

- 反复卸载重装会为每次安装生成新的节点身份；测试宿主机上会留下同名
  `Down` 旧设备，重装后需要重新配对。这是身份密钥不落备份的设计结果，
  不是配对残留 bug。
- 模拟器的相机预览是黑屏；已验证相机权限弹窗、权限被拒 UI、guard 释放
  与扫码页挂载，但没有可扫的画面。若需要，可用「Photos」入口配一张
  二维码图片验证图片识别路径。
- 模拟器刚启动的 1–2 分钟内，Launcher / TTS / Photos 等系统应用以及
  Khor 可能出现 ANR 或短暂白屏（logcat 有 `ANR in ...`）。等系统稳定后
  重新启动 app 即可正常验收；最终一轮 release 验证时复现过，不是 app
  回归。

## 还没在模拟器/真机过完

- 真实相机扫码（模拟器没有可用的相机画面；只验证了权限弹窗和扫码入口）。
- 真实 arm64 设备安装、启动和手感（API 37 + 16 KB page 的 x86_64 模拟器
  已验；arm64 真机未验）。
  arm64 APK 在 x86_64 模拟器的 ARM 翻译层里只到达 UI，resident 报
  `serve did not start: Read-only file system`，原生 arm64 运行未验证。
- 中文输入法组字、刘海/挖孔几何、横屏、三键/手势导航矩阵。
- 切 Wi-Fi/蜂窝/飞行模式后的重新入网时长、后台期间网络变化的补报时机。
- 通知点击回会话、拒绝后再次请求、通知渠道/声音设置。
- 大目录 SAF 的进度/取消/低磁盘行为；内嵌网页与借网仍是完整迁移的主要
  缺口。
- `adjustResize` 与原生 IME 在旧 WebView 上是否可能重复扣减键盘高度、
  横屏左右安全区变量、旧内核/文件系统不支持
  `renameat2(RENAME_NOREPLACE)` 时的身份创建，仍需 API 24–29/真机验证。

模拟器证据（截图、UI XML、APK、日志）保存在仓库外的
`F:\#Gong\#AI4S\khor\artifacts\android\`；最终交付记录在
[ANDROID.md](ANDROID.md) 的「验证记录」。

## 第 33 轮：第 32 轮最终产物的 API37 / 16 KB 模拟器复验（2026-12-16）

- 目的：上轮重建后的最终 x86_64/universal 产物只做过静态验证；本轮用
  `khor-api37-16k`（Android 17 / API37，x86_64，`getconf PAGE_SIZE=16384`）
  补实际安装/启动 smoke。启动命令：
  `emulator.exe -avd khor-api37-16k -port 5556 -no-snapshot -no-boot-anim
  -no-audio -cores 4 -memory 4096 -gpu auto -no-window`（`ANDROID_AVD_HOME=
  F:\khor-avd`），约 102s 完成启动（`sys.boot_completed=1`）；AVD 保留
  旧配对数据（host-lab）。
- **最终 debug x86_64**（`B3840736…4554`，303,454,725 bytes）：
  `adb install -r` Success；force-stop 后 `am start -W` Status ok、COLD
  2574ms、pid 2003、mCurrentFocus MainActivity、无 FATAL。headless 首几帧
  为白色（UI 加载中），约 20s 后 WebView CDP 显示机器页：host-lab 8 ms
  Direct、sdk_gphone16k_x86_64 本机、其他 simulator Down；底栏无浏览器
  入口；截图 `emulator/26-final-api37-debug-x64-machines.png`。
- **最终 release-test x86_64**（`D4BE29A6…6C53`，203,277,488 bytes）：
  覆盖安装 Success；force-stop 后 Status ok、pid 5315；约 22s 后截图 27
  显示机器页（host-lab 11 ms Direct、本机、其他 Down；底栏 Machines/
  Sessions/Quota/Workspaces/More，无浏览器）；KhorPages loaded；无 FATAL。
- **最终 release-test universal APK**（`F7D0426D…3AC7`，371,000,819 bytes）：
  覆盖安装 Success；force-stop 后 Status ok、COLD 1242ms、Displayed
  MainActivity +1s242ms、pid 7146；约 22s 后截图 28 显示同一机器页
  （host-lab 5 ms Direct）；无 FATAL。证明 universal APK 在 x86_64 16 KB
  上运行，仅 AAB 未直接安装（静态 native libs / jarsigner 验证）。
- 清理：模拟器临时截图删除，emulator 停止（`adb emu kill`），forward 移除；
  未改真机状态（EBG-AN00 仍运行最终 release-test arm64、pid 4827）。
  证据与记录：`artifacts/android/emulator/26–28*.png`、
  `emulator/final-artifact-smoke.log`、`artifacts/android/final-rebuild.log`。

## 第 36 轮：最终 debug x86_64 通知显示/点击回前台复验（2026-12-16）

- 环境：重新启动 `khor-api37-16k`（API37/16KB，x86_64，headless），从第 33
  轮最终 universal release 覆盖安装最终 **debug x86_64**
  （`B3840736…4554`，303,454,725 bytes，默认 flag OFF），`adb install -r`
  Success。force-stop 后 `am start -W` Status ok / COLD 1545ms / pid 2857；
  等待至 WebView DOM 为机器页（host-lab 3ms Direct、本机等）。CDP 连接
  WebView，`Notification.permission=granted`。
- 通过 CDP 调应用命令
  `window.__TAURI_INTERNALS__.invoke("notify_finished",{title:"Khor final emulator click test",body:"Tap to return to Khor"})`；
  `dumpsys notification --noredact` 确认
  `NotificationRecord pkg=io.github.colehank.khor id=133884192 importance=3`，
  `android.title=String (Khor final emulator click test)`、
  `android.text=String (Tap to return to Khor)`。
- 按 HOME 后展开通知栏（`cmd statusbar expand-notifications`），截图 29
  显示 **Khor · now / Khor final emulator click test** 通知卡片；真实 adb
  点 (500,760) 通知。点击后同一 pid `2857` 存活、
  `mCurrentFocus=io.github.colehank.khor/.MainActivity`；立即截图为过渡白帧
  （21,519 bytes），约 3s 后 WebView CDP `visibilityState=visible`，DOM 再次
  显示机器页 `Machines | host-lab | 10 ms | Direct | 7 seconds ...`，
  截图 30（221,690 bytes）为机器页；无 FATAL。
- 真机同轮对照：最终 debug arm64 在 EBG-AN00 上 `notify_finished` 经
  `dumpsys notification` 确认成功创建 `Khor final click test` 记录
  （importance=3）；但 HarmonyOS 通知栏有大量既有低优先级华为/资讯通知，
  滚动多次未定位到 Khor 测试通知卡片，**未在真机通知栏点击**。随后手机已
  恢复最终 release-test arm64，冷启动 COLD 230ms、pid 9467、无
  DEBUGGABLE、ADB 监控 ON、font_scale1.0。
- 清理：模拟器/手机临时截图与 ui.xml 删除，forward 移除，`adb emu kill`
  停止模拟器（后台作业 exit0）；`adb devices` 仅真机。
- 结论/边界：API37/16KB **已有任务**的通知显示→点击→恢复原任务/原屏幕
  已验证；它不验证通知 deep-link 到特定会话、进程被杀后的通知冷启动、
  HarmonyOS 通知栏可见性/点击，也没有复测权限请求 UI（本轮用 `pm grant`）。
  证据 `emulator/29–30*.png`、`emulator/final-notification-click.log`。

## 第 37 轮：最终 universal AAB 经官方 bundletool 生成 APK 并实际安装（2026-12-16）

- 目的：闭合“AAB 仅静态验证/未直接安装”的边界。用官方
  **bundletool 1.18.3**（GitHub release `bundletool-all-1.18.3.jar`，
  32,520,401 bytes）从最终 `khor-android-release-test-universal.aab`
  （169,370,676 bytes，`276B2643…3A67`，JDK17 jarsigner + debug keystore）
  执行：
  `build-apks --mode=universal --overwrite --ks=debug.keystore
  --ks-key-alias=androiddebugkey --ks-pass=pass:android --key-pass=pass:android`。
  exit 0；输出 `.apks` 370,957,160 bytes，含 `toc.pb` 与 `universal.apk`
  370,956,852 bytes。
- 生成 `universal.apk` SHA-256
  `4866C063DEB0C8F65524CA92AE59428F713AF26BDBF41BE5B6F25023C17C3CCE`；
  aapt2：`io.github.colehank.khor` versionCode2000/versionName0.2.0/
  minSdk24/targetSdk37；apksigner v2 `Verifies`；`zipalign -c -P 16 4`
  exit0（debug keystore 签名，冒烟用途）。
- API37/16KB `khor-api37-16k`（x86_64，headless）：
  `adb install -r universal.apk` **Success**；force-stop 后 `am start -W`
  Status ok / **COLD 972ms** / pid `2785`；Displayed MainActivity
  +972ms、KhorPages plugin rebound/loaded、`dumpsys package` flags 无
  DEBUGGABLE、无 FATAL。首次 ~24s 截图仍为 WebView 加载白帧，再 ~20s 后
  截图 31（222,471 bytes）显示机器页：host-lab 6ms Direct、本机
  SDK gphone16k x86_64 CPU0%/Memory47%/Disk48%、其他 simulator Down；
  底栏无浏览器入口。
- 结论：最终 AAB 被官方 bundletool 接受并生成可验签/对齐/实际安装运行的
  universal APK；关闭“AAB 未安装”的该条边界。**仍未验证** Play 分发、
  device-specific split APK 安装、生产签名；生成 APK 为 debug keystore
  签名冒烟。
- 清理：模拟器临时截图删除，`adb emu kill` 停止，`adb devices` 仅剩真机；
  手机未改动，仍为最终 release-test arm64 pid9467。
- 证据：`emulator/31-final-api37-aab-bundletool-universal-machines.png`、
  `emulator/final-aab-bundletool-smoke.log`、
  `verification-aab-bundletool.txt`。

## 第 39 轮：最终 AAB → 官方 bundletool **device-specific split APK** 安装（2026-12-16）

- 目的：补上第 37 轮遗留的 device-specific split 路径。用同一官方
  **bundletool 1.18.3** 对最终 universal AAB（`276B2643…3A67`）执行默认
  split 模式 `build-apks`（不加 `--mode=universal`，debug keystore 冒烟
  签名，`--overwrite`）→ exit 0；输出 `final-aab-split.apks`
  **1,118,040,484 bytes**，含 `toc.pb` + 大量 `splits/base-*.apk`
  （ABI/密度/语言 splits，如 `base-arm64_v8a*.apk` 167,735,706 bytes）。
- 安装：`bundletool install-apks --apks=... --device-id=emulator-5556
  --adb=<adb> --timeout-millis=180000` → **exit 0**（首次误用
  `--adb-path/--timeout` 被 bundletool 拒绝，查 `help install-apks` 后
  改用正确 flags）。环境 `khor-api37-16k`（API37/Android17，x86_64，
  `getconf PAGE_SIZE=16384`，headless port 5556，保留配对数据；安装前
  为第 37 轮 universal APK）。
- 安装后 `adb shell pm path io.github.colehank.khor` 返回 **4 个包**：
  `base.apk`、`split_config.en.apk`、`split_config.x86_64.apk`、
  `split_config.xxhdpi.apk`（无 arm64 split，确认按设备匹配选择）。
- 启动：清 logcat，force-stop 后 `am start -W` Status ok / **COLD
  1171ms** / pid `3184`；Displayed MainActivity +1s171ms；KhorPages
  plugin rebound/loaded；无 FATAL；约 40s 后截图 32（222,595 bytes）
  显示机器页：host-lab 6ms Direct、本机 CPU0%/Memory47%/Disk45%、
  其他 simulator Down；底栏无浏览器入口。
- 结论：最终 AAB 在官方 bundletool 默认 split 模式下生成 device-specific
  APK set，并通过 `install-apks` 在 API37/16KB 模拟器实际安装为 base+
  语言+ABI+密度 splits 并运行到机器页；关闭“split 路径未验证”的边界
  （限定 bundletool/模拟器，仍非 Google Play 分发、非生产签名、真机
  HarmonyOS split 安装未测）。
- 清理：模拟器临时截图删除，`adb emu kill` 停止，`adb devices` 仅真机；
  手机未改动，仍最终 release-test arm64 pid9467。证据
  `emulator/32-final-api37-aab-split-install-machines.png`、
  `emulator/final-aab-split-smoke.log`、`verification-aab-splits.txt`。
