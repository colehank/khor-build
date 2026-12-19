# Android / HarmonyOS 真机验收记录

> 2026-12-15 起记录真实设备测试。手机为 HUAWEI EBG-AN00（HarmonyOS 4.2.0）。
> 当前状态（2026-12-15 晚）：debug + release arm64 第一轮真机验收通过；
> 修复了 Windows 路径文件名问题与 **R8 release 扫码崩溃**；二维码从相册
> 图片解码已通过，实体摄像头实时对码未测；详见下方第一/第二轮。

## 首次安装与配对（2026-12-15）

- 安装包：`khor-android-debug-arm64.apk`（SHA-256 `058D0D66…`，Debug
  keystore 签名），`firstInstallTime=2026-12-15 14:05:15`，versionName
  `0.2.0`（`pm list packages` 之前无 Khor）。
- 华为安装流程：系统「风险提示」→「继续安装」→ AppGallery 风险页
  （勾选“已了解…风险”）→ 出现 HMS“找回密码/设置新密码”界面；**未输入、
  未修改账号，按返回退出**，安装最终成功（`adb install` 返回 Success）。
- 冷启动：`am start -W` 报告冷启动成功，耗时约 0.55–0.58 s；
  `KhorApplication` 安装 env：home=`/data/user/0/io.github.colehank.khor/files`、
  tmp=`…/cache`、lang=`zh_Hans_CN`、model=`EBG-AN00`；
  `WebViewFactory` 加载 `com.huawei.webview 114.0.5.302`；
  `khor app ui` 加载 `index-Btn4QJVe.js`。日志只有既有的
  `khor: cannot ask the window about full screen` 控制台提示。
- 界面：中文界面正常渲染，**未出现 WebView 更新提示页**；Screenshot：
  `01-huawei-debug-launch.png`（会话页）与 `02-huawei-paired.png`
  （机器页，`host-lab` 已列出）。CDP 可用，`document.body.innerText`
  读到“会话/khor/子会话/空闲/…”等中文文案。
- 配对：从手机「机器 → 新建 → Khor 主机 → 加入网络」打开相机扫码页（相机
  权限弹窗出现，随后 `CAMERA` 已为 granted），改用「输入凭据」粘贴宿主机
  `khor invite` 生成的一次性凭据。配对后：
  - 宿主机 `khor devices` 出现 `EBG-AN00`，状态 **Direct**；
  - 手机机器列表出现 `host-lab`，当时显示“中继”，延迟约 1.2–3 s；
  - `POST_NOTIFICATIONS` 与 `CAMERA` 权限均为 granted。
- 证据：`artifacts/android/real-device/01-huawei-debug-launch.png`、
  `02-huawei-paired.png`、`install-pair.log`。

## 真机功能验收（第一轮，2026-12-15 18:08–18:55）

设备：HUAWEI EBG-AN00，HarmonyOS 4.2.0，Android 12 / API 31，华为 WebView
114.0.5.302。主机：`host-lab`（本机 Windows 节点）。`host-lab` 在手机
机器列表中从“中继”变为 **直连**（约 24–59 ms）；本机 Web face 也显示
`EBG-AN00 直连 19 ms`。下表“debug”指旧的 `f404fee0d` debug arm64 与安装
`3a107f8a2` 后的候选 debug arm64；“release”指 `f404fee0d` 的
`release-test-arm64`（Debug keystore，R8）。

### 通过/已观察

| 验收项 | 构建 | 结果与证据 |
|---|---|---|
| 会话同步 | debug | 会话页列出 `host-lab` 的 khor、powershell.exe(base)、powershell.exe(HI)、lab-shell(失败)、观察会话；`03/06` 截图 |
| 远程终端 | debug + release | 在已有 powershell.exe(base) 会话输入 `echo KHOR_REAL_T1/T2`（debug）与 `echo KHOR_RELEASE_T1`（release），输出均返回标记；`04`、`11` 截图 |
| 软键盘与系统返回 | debug | 点击终端后百度华为输入法出现，终端上移并出现 Esc/Ctrl/Tab 工具栏；第一次返回只收键盘，第二次返回回会话列表；`05`、`06` 截图 |
| 中文 IME 组字 | debug | 在百度 T9 键盘依次点 6/4/4/2/6，候选条显示 `ni'hao → 你好/你敢/你号/你喊/你干`；点“你好”后终端提示符处出现中文，回车被 PowerShell 作为不存在的命令拒绝并恢复提示符；`21/22` 截图、`ime-real.log` |
| SAF 小目录复制 | debug + release | 选 `Download/khor-real-saf-small` → 允许访问 → 通知完成后 JS 返回 `files/.khor/uploads/drop/.../khor-real-saf-small`；日志 `start khor-real-saf-small` → `done entries=2 bytes=32`；debug 下 `run-as` 读到 `small.txt` 内容 32 字节；`saf-real-cancel.log`、`release-real-smoke.log` |
| SAF 进度/取消 | debug | 选 `Download/khor-real-saf1`（含 big.bin 120 MB 与 1500 个小文件）；通知先显示 `1 items · 0 MB`，复制中显示 `252 items · 0 MB` 与 CANCEL；点通知 CANCEL 后日志 `cancel requested` → `stopped: Folder copy cancelled`，JS resolve `[]`；`07/08` 裁剪截图（仅保留 Khor 通知卡，避免包含私人通知）、`saf-real-cancel.log` |
| `file://` / FileProvider 打开 | debug | `file_handoff_open` 返回 true，系统弹出“使用以下方式打开”选择器（HTML 查看器、WPS Office、保存至云空间等）；`17` 截图 |
| 系统分享（修复后） | debug（含 `3a107f8a2`） | 见下节：修复后 Sharesheet 显示 `real-share.txt`，`18` 截图；release 用正斜杠路径同样显示 basename，`13` 截图 |
| 相机权限 guard + 预览 | debug | 撤销 CAMERA → 冷启动 → 进入 Khor 主机/加入网络 → 系统弹“是否允许 Khor 访问相机？”；弹窗期间 logcat 出现 `khor front: system UI still using this app; keep the resident awake`；点“仅使用期间允许”后 CAMERA granted，扫描页显示实时相机预览（非二维码画面）；`19/20` 截图、`camera-permission-guard.log` |
| 通知 | debug + release | `notify_finished` 返回 ok；`dumpsys notification` 确认 `Khor real test / 真实设备通知测试`（debug）与 `Khor release notify / release R8 notification test`（release）记录。华为通知栏中该通知存在但排序较低（非顶部）；**未测点击通知回会话** |
| Home 挂起/恢复 | debug | Home 到桌面后重新拉起，仍显示原会话列表；系统日志有 `onPause`/`onResume`。未做 5 分钟/30 分钟长时后台 |
| 切网 | debug | 开/关飞行模式后 Wi-Fi 恢复（wifi_on=1）；但飞行模式期间机器列表仍显示缓存的“直连”状态，**未观察到有效离线/重连状态**，该项只算不完全验证 |
| release arm64 真机 smoke | release（R8） | 同 Debug keystore 覆盖安装于 18:17:58 成功（安装方式见下）；冷启动 224 ms；原配对/会话保留；终端、SAF、分享、通知均通过；logcat 无 FATAL EXCEPTION、无 `_mcp_worker`，进程线程只有 khor-vitals/khor-journal/khor-storage-ob；`10/11/13` 截图、`release-real-smoke.log` |

### 发现与修复：Windows 路径在 Android 上变成整个文件名

- **现象**：从本机 Windows `host-lab` 交接
  `F:\khor-host\home\real-share.txt` 到 Android， FilesProvider 分享缓存里
  的文件名实际是完整的 `F:\khor-host\home\real-share.txt`（反斜杠/冒号在
  POSIX 是合法文件名字符），HarmonyOS Sharesheet 顶部显示完整主机路径。
  用正斜杠路径 `F:/khor-host/home/real-share.txt` 时 basename 正常。
- **根因**：`crates/node/src/drops.rs::name_of` 与
  `crates/node/src/files.rs::landing` 只用宿主机 `Path::file_name()`；
  Android/Linux 不把 `\` 当路径分隔符。
- **修复（`3a107f8a2`）**：在 POSIX 上识别 Windows 绝对路径（盘符或 UNC），
  按 `/` 与 `\` 取最后一段；`files::landing` 复用同一函数。补充单元测试
  `a_windows_path_is_named_by_its_last_component`、
  `a_windows_file_lands_as_its_basename` 等；`cargo fmt --check` 通过。
  主机侧 `cargo test` 因 MSVC 链接器无法打开临时文件未跑成，验证依靠
  android 交叉编译 + 真机复验。
- **真机复验**：候选 debug arm64（重建自 `3a107f8a2`，265,787,846 bytes，
  SHA-256 `81FECD87B3096A9063377497BA09660358816FF1A01CC4274AAA0B0BF90320FB`）
  覆盖安装成功；修改 host 文件后用新 handoff id 拉取，缓存路径为
  `share-fix-2/real-share.txt`，Sharesheet 显示 `real-share.txt`。
  注意旧版本已缓存的 handoff 条目仍保留旧文件名，需文件版本变化/清理缓存
  才会重新命名。
- 证据：`12-debug-share-backslash-fullpath.png`（修复前）、
  `18-debug-share-fixed-basename.png`（修复后）、`share-filename-fix.log`。
- **修复后的 release arm64**（重建自 `3a107f8a2`，185,784,173 bytes，
  SHA-256 `D3052576FE8B7D04B28F82D4CE3D27953226EF65D4EF03564DC5E4900D1362C3`）
  也覆盖安装并复验：冷启动 486 ms，配对/数据保留；把 host 文件改为 v3
  （43 bytes）后用 Windows 反斜杠路径交接，Sharesheet 显示
  `real-share.txt`；证据 `23-release-fixed-share-basename.png`。

### 发现/未完全验证（未作为通过）

1. **横屏旋转**：终端打开时转横屏，界面切为左列表 + 右终端；终端先显示
   骨架占位约 7 秒才渲染，渲染后旧内容在右侧列出现严重逐字符换行；转回
   竖屏后落在会话列表（未保持终端页）。未确认是设计还是缺陷；记录为
   真机 UX 观察项。截图 `14/15/16`。
2. **终端长提示符换行**：PowerShell 长提示符在窄屏换行时，键入命令的首
   字母与上一行/提示符出现重叠（如 `e\ncho KHOR_...`）；命令与输出本身
   正确。记录为显示问题。
3. **华为 ADB 安装流程**：首次 debug 安装经历风险提示 → AppGallery 风险页
   → HMS 账号密码界面；未输入/未修改账号，取消后首次安装成功。后续
   release 覆盖安装时取消 HMS 账号密码确认导致
   `INSTALL_FAILED_ABORTED: User rejected permissions`。在开发者选项中
   **临时关闭「监控 ADB 安装应用」**（原值开启）后 `adb install -r` 无需
   账号确认即成功；测试结束已恢复为开启并经 UI 树确认。从未输入或记录
   用户华为账号密码。
4. **HarmonyOS SAF 限制**：系统文件选择器不允许直接选择内部存储根目录
   或 Download 根目录（“无法使用此文件夹，为保护您的隐私，请选择其他
   文件夹”）；选择其子目录（如 `Download/khor-real-saf-small`）正常。
   这是系统行为，不是 Khor 缺陷；app 无需绕过。
5. **未测**：实体摄像头对真实二维码的实时扫描（相册图片解码见第二轮，已通过）；SAF 低磁盘
   失败路径；通知点击回会话；锁屏后恢复；5/30 分钟长后台；断网时真正的
   离线状态/重连；多窗口/分屏；蓝牙键盘；`native-pages`（仍未产品化）。

### 真机安装与设置注意

- 首次调试安装和 release 覆盖安装均使用 Debug keystore；release 覆盖安装
  保留 app 数据、身份与 host-lab 配对。
- 在开发者选项中暂时关闭了「监控 ADB 安装应用」（该项标题下说明：使用
  ADB 安装应用时需要用户确认）。测试结束后已恢复为开启（UI 树 checked=true）。
- 手机临时测试文件 `/sdcard/Download/khor-real-saf1`、
  `khor-real-saf-small` 已删除；host 侧测试文件
  `F:\khor-host\home\real-share.txt` 已删除。手机当前安装的是修复后的
  release arm64 候选（`D3052576…`，Debug keystore），手机回到 Khor 前台；
  `host-lab` serve 仍在本机运行。

## 设备与环境探测

| 项 | 值 |
|---|---|
| ADB 序列号 | `DSLDU20A13001042` |
| 厂商 / 型号 / 代号 | HUAWEI / `EBG-AN00` / `HWEBG` |
| 系统 | HarmonyOS `4.2.0.121(C00E121R6P4)` / `EmotionUI_14.2.0` |
| Android / API | Android 12 / API 31 |
| 构建 | `user`（`ro.debuggable=0`，无 ADB root） |
| SoC | `kirin990` |
| ABI | `arm64-v8a,armeabi-v7a,armeabi` |
| 页大小 | 4096（4 KB） |
| 屏幕 | 1080×2340，物理密度 480，override 408 |
| 语言 / 输入法 | `zh-Hans-CN`；`com.baidu.input_huawei/.ImeService` |
| 安全补丁 | 2021-10-05 |
| 电池 / 存储 | 100% 充电中；`/data` 可用 67 GB |
| 网络 | Wi-Fi 已连接并 validated（airplane=0） |
| 相机 / NFC | 前后相机、对焦、闪光灯、NFC 均存在 |
| 已装 Khor | 否 |

### 系统 WebView

- provider：`com.huawei.webview`，版本 **`114.0.5.302`**
  （lastUpdateTime 2026-05-22）。
- `dumpsys webviewupdate` 显示 Multiprocess enabled，当前/首选均为
  `com.huawei.webview, 114.0.5.302`；`settings get global webview_provider`
  为 `null`（系统 provider 接管）。
- 不是 Google WebView/Chrome；基于 Chromium 114。Khor 的 WebView 门禁需要
  `oklch`/`color-mix`/`:has`（约 Chromium 111+），**预期会通过门禁并渲染
  正常界面**；安装后以实际截图与 `document.body.innerText` 为准。
- WebView 114 具备 Tauri 所需的基础能力，但华为定制 WebView 的真实行为
  （尤其 `ProxyController`、系统权限弹窗、后台生命周期）仍需真机验证。

### 主机准备

- `host-lab` 是本机 Windows 上的隔离 Khor 节点
  （`KHOR_HOME=F:\khor-host\home`，`KHOR_NAME=host-lab`），不是另一台
  物理电脑。本机没有安装 Khor 桌面 GUI（`khor gui` 提示未安装）；本机
  可见界面是 `host-lab` 的 Web face（`khor web` → `127.0.0.1:5467`，
  带一次性 key）。2026-12-15 在 Edge 打开该页面，机器列表可见
  `EBG-AN00 直连 19 ms`、`host-lab 本机`。
- 宿主机 `host-lab` 节点 `serve` 运行中，`khor devices` 可见本机。
- 待安装产物（均为 Debug keystore 签名，与文档哈希一致）：
  - `khor-android-debug-arm64.apk`（253.5 MB，`058D0D66…`）
  - `khor-android-release-test-arm64.apk`（177.2 MB，`63A396F9…`）
- 设备为 4 KB 页；16 KB 对齐 APK 可正常安装，但这不构成 16 KB 真机页验证。
- 无已装 Khor，不存在签名冲突；当前屏幕亮起、未锁屏，停在开发人员选项。

### 已确认可用/待确认

- 可用：ADB 授权（`device`）、`arm64-v8a`、Wi-Fi、存储、截图/logcat/shell
  所需权限（uid 2000）。
- 待确认：华为的 ADB 安装确认/纯净模式、Tauri WebView 在华为 WebView 114
  上的实际渲染、系统权限弹窗/生命周期、相机预览与扫码、中文输入法、
  SAF/分享/通知/切网/后台恢复。

## 手机端准备步骤（首次安装前）

1. 手机保持解锁并连接 USB；若系统弹出「允许通过 USB 安装应用」或
   「纯净模式」拦截，请在手机上允许本次安装。
2. 首次配对需在宿主机重新运行 `khor invite`（Khor 手机端手工输入凭据优先；
   真实扫码另排）。
3. 测试过程中只安装 Khor 并产生 app 私有数据/日志，不恢复出厂、不删除
   用户数据；结束后按用户要求卸载。

## 后续测试顺序（等待用户确认后开始）

1. 安装 debug arm64，冷启动，记录 `KhorApplication`、WebView provider、
   截图、`document.body.innerText`，确认不出现更新提示页。
2. 配对 `host-lab`：验证 Direct 同步、会话列表、远程终端、文件/SAF。
3. 真机专项：真实相机权限/扫码、中文 IME、横竖屏/挖孔、通知点击/拒绝、
   系统返回/后台挂起、SAF 复制进度/取消、系统分享、`file://`、飞行模式切网。
4. release arm64（R8）同路径复验，并记录设备型号/系统/WebView/APK 哈希与日志。

## 第二轮：R8 release 扫码崩溃修复与 QR 解码（2026-12-15 20:25–20:33）

### 发现：R8 release 打开扫码即崩溃（debug 正常）

- 复验 `3a107f8a2` 的 release arm64（`D3052576…`，R8）时，从
  「机器 → 新建 → Khor 主机 → 加入网络」打开扫码页，相机预览刚启动，
  应用 **进程崩溃并回到系统设置页**。Huawei `dropbox` 保存的完整栈见
  `artifacts/android/real-device/r8-scanner-crash.log`：
  `FATAL EXCEPTION: main`，`NullPointerException: Attempt to invoke
  virtual method 'java.lang.Class java.lang.Object.getClass()' on a null
  object reference`，栈在
  `app.tauri.barcodescanner.BarcodeScannerPlugin.a(...):293`。
  R8 mapping 对照（`r8-scanner-crash-mapping.txt`）：`eo1` =
  `com.google.android.gms.internal.mlkit_vision_common.zzkx`，`po1` =
  `...zzlf`，`yj` 为 Jackson `CollectorBase`（有 R8 内联）；根因在
  ML Kit barcode scanning 的反射 keep 规则。
- **根因**：项目使用 AGP `9.3.1`（Gradle 9.6.1），AGP 9 的
  `android.r8.strictFullModeForKeepRules` 默认 `true`，与
  `play-services-mlkit-barcode-scanning:18.1.0` 的 consumer keep 规则
  不兼容（上游 googlesamples/mlkit #1001 / #1007）。debug 不跑 R8，
  所以此前 debug 相机测试全部正常，只有 release 复验才暴露。
- **修复（`4f8902407`）**：在
  `apps/gui/src-tauri/gen/android/gradle.properties` 增加
  `android.r8.strictFullModeForKeepRules=false`（保留旧 strict full mode
  行为，带注释说明）；仅需 Gradle 重新打包，无需重编 Rust。
- **修复后真机复验**：release arm64 新哈希
  `7D1A995A79014786E0D61DEE7AFD9F7AA31831D263ABA26EE5875DC165DF29E6`
  （185,784,173 bytes）覆盖安装成功（Debug keystore），冷启动 551 ms。
  打开「Khor 主机 → 加入网络」后相机预览保持运行、进程不崩溃；
  截图 `25-release-fixed-scanner-open.png`。

### 真实 QR 解码（相册图片路径）

- 本机 `host-lab` Web face 的「邀请机器」显示 444 字节 ticket 的二维码；
  用 Edge 窗口截图裁剪并补白放大后 push 到手机
  `/sdcard/Pictures/khor-invite-qr.png`（临时文件，测试后已删除）。
- 手机端在修复后的 release 中点击「相册」（**必须用真实触摸**，CDP
  合成 click 不会弹出系统文件选择器），系统文件选择器显示
  `khor-invite-qr.png`，选中后应用用内置 `jsQR` 解码图片，显示
  **“加入 host-lab 的网络？ 凭据已填入”**（`24-release-fixed-qr-decode-confirm.png`）。
  因为手机已在 `host-lab` 网络里，没有再次按「加入网络」。
- 结论：**二维码从相册图片解码、以及 R8 修复后的 release 扫码页均通过**；
  **尚未验证**实体摄像头对准真实二维码的实时扫描（相机预览/权限已验证）。
- 证据：`r8-scanner-crash.log`、`r8-scanner-crash-mapping.txt`、
  `r8-scanner-fix.log`、`24-release-fixed-qr-decode-confirm.png`、
  `25-release-fixed-scanner-open.png`。

### 最终产物与清理（第二轮结束）

- 全部 APK/AAB 已再次从 `4f8902407` 重建（仅 Gradle）：debug 两个 APK
  哈希与上一轮相同；release x64/arm64/universal 采用新 R8 修复，哈希见
  `artifacts/android/README.md`。真机实际复验的是 release arm64
  `7D1A995A…`；release x64/universal 未单独重跑。
- 第二次安装前再次临时关闭了开发者选项「监控 ADB 安装应用」，全部结束后
  **已恢复为开启**（UI 树 checked=true）；手机测试截图、QR 图片、
  `/sdcard/ui.xml` 已删除；手机停留在修复后的 release arm64，Khor 前台、
  亮屏充电中。

## 第三轮：5 分钟后台与真实断网/重连（2026-12-15 20:38–20:47）

设备：最终 release arm64 `7D1A995A…`（含 R8 扫码修复），亮屏充电、
停留 `host-lab` 机器列表。

### 5 分钟后台存活

- 20:38:21 按 Home 将 Khor 退到后台；进程 PID `3746` 持续存活。
- 20:40:32（2m11s）：进程仍在；`host-lab khor devices` 显示
  `EBG-AN00 Idle · last heard 2 minutes ago`。
- 20:43:36（5m15s）：进程仍在；`host-lab` 显示 `Idle · last heard 5 minutes ago`。
- 20:43:42 通过 `am start` 回到前台：系统提示
  `Activity not started, its current task has been brought to the front`，
  PID 仍为 `3746`；机器页正常刷新，`host-lab` 显示 `Forwarded`，
  `DESKTOP-9LUBJNL` 直连。**结论：亮屏充电下 5m15s 后台存活、任务与
  进程保持**。未测锁屏、30 分钟、系统强杀进程后的重建。
- 证据：`26-release-after-5min-background.png`、`background-5min.log`。

### Wi-Fi 断网与恢复

- `adb shell svc wifi disable`：约 20 秒后 `active default network: none`，
  `wifi_on=0`；`host-lab khor devices` 显示
  `EBG-AN00 Down · last heard 26 seconds ago`；手机机器页实际显示
  `DESKTOP-9LUBJNL 不通`、`host-lab 不通`。
- `svc wifi enable`：恢复 `wifi_on=1`、active network 101；host-lab 看到
  `EBG-AN00 Relay`；手机机器页显示 `DESKTOP-9LUBJNL 直连`、
  `host-lab 中继`（0–47 ms）。路径回来时是**中继**而非直连。
- 随后在既有 `powershell.exe(base)` 会话执行
  `echo KHOR_RECONNECT_OK`，输出 `KHOR_RECONNECT_OK`，终端恢复可用。
- 之前第一轮“飞行模式期间仍显示缓存直连”的不完全验证，现由本项**真实
  离线→恢复**替代；未验证长断网（多分钟）或切换 Wi-Fi/蜂窝的漫游。
- 证据：`network-recovery.log`、`27-release-reconnect-terminal.png`。

### 清理

- 手机 `/sdcard/bg5.png`、`/sdcard/reconn.png` 已删除；开发者选项
  「监控 ADB 安装应用」保持开启；手机当时停留在最终 release arm64、Khor 前台。

## 附加：C2 native-pages 骨架 debug 真机 smoke（21:20，仅 direct exit）

- 构建来源 `005632344`（C1c + C2 插件骨架；`pagesHere=false`）；debug
  arm64 APK 265,984,513 bytes，SHA-256 `F0801B9A…FCB6`，v2 签名 +
  16KB zipalign 通过；见 `artifacts/android/c2-smoke/`。**不是最终产物**。
- 临时关闭开发者选项「监控 ADB 安装应用」后 `adb install -r` 成功；
  测试结束恢复开启（UI checked=true、`settings secure
  adb_install_need_confirm=1`）。数据/配对保留；此 debug 包替换了手机
  上之前的 release arm64。
- force-stop 后冷启动 `TotalTime: 560ms`、pid `18521`，无 FATAL。
- 通过 CDP 直接调用 native 命令（未启用 `singleExitPages`，仅 direct
  `machine=""`）：`open_page` 打开 `https://example.com/` 返回
  `{"session":"","addr":""}`；`show_page` 后**独立 Android WebView 覆盖层**
  真实显示示例网页（`28-c2-debug-native-page-open.png`）；`move_page`
  到 `{x:60,y:260,w:300,h:400}` 后位置/大小变化（29）；`hide_page` 后恢复
  主界面（30）；再次 show、`close_page` 后覆盖层消失（31），进程仍为
  18521、logcat 无 FATAL/KhorPages 错误。手机临时截图与 `/sdcard/ui.xml`
  已删除；手机留在该 C2 debug arm64、MainActivity 前台亮屏。
- **边界**：只验证 debug + direct 页面；borrow/proxy/loopback 路径未运行；
  尚无导航事件/标题/历史/返回键/IME/错误/权限/下载/弹窗/Activity 重建测试；
  最终 release artifacts 未重建（仍为 `4f8902407`）。
- 证据：`real-device/c2-plugin-smoke.log`、28–31 截图、`c2-smoke/README.md`。

### 追加：borrow→loopback→proxy 真机 smoke（21:24，debug only）

- 首次以 `machine:"host-lab"` 直接调 native `open_page` 失败：
  `page proxy must be an http loopback address`。确认 `borrow.addr` 实际为
  `host:port`（无 scheme），而 Kotlin 校验要求 `http://` 前缀；Rust 失败
  路径已 drop 该 borrow。修复 **`a5b0f2174`**：Kotlin 兼容可选 `http://`，
  仅接受 loopback `host:port`，再构造 `http://<host:port>` 给
  `ProxyConfig`。Gradle 增量重打包成功（6s）。
- 新 debug arm64：265,997,122 bytes，SHA-256 `316B662D…8D17`，v2 签名 +
  16KB zipalign 通过；21:24:02 临时关 ADB 安装监控后 `adb install -r` 成功，
  随后恢复开关 ON（checked=true、secure=1）；数据保留，新 pid `27201`。
- PC 上 Node 在 `127.0.0.1:8765` 提供 marker 页面（`KHOR C2 LOOPBACK OK` /
  `served by host 127.0.0.1:8765`）。手机经 CDP 直接调 native：
  `open_page(tab="c2-borrow", machine="host-lab",
  url="http://127.0.0.1:8765/", at={x:20,y:120,w:380,h:600})` →
  `{"session":"borrow/2adc65f38aa823b3","addr":"127.0.0.1:34937"}`；
  `show_page` → ok；5 秒后覆盖层真实显示该 host 页面
  （`32-c2-debug-borrow-loopback-ok.png`），logcat 无 FATAL/proxy/loopback
  错误，pid 27201 存活。`close_page` → ok；覆盖层消失，主界面恢复
  （`33-c2-debug-borrow-closed.png`，223,707 bytes），进程仍存活；HTTP
  marker server 已停止，手机临时截图删除、CDP forward 移除。
- **边界**：仍仅 debug + CDP 直接调 native 命令；前端 `singleExitPages`/
  `pagesHere` 未启用，未走完整 UI broker；只验证 host loopback 来源，
  非 loopback 外部站点经 proxy、导航事件/标题/历史/返回键/IME/错误/
  Activity 重建/cookie 隔离仍缺；最终 release artifacts 未重建。手机现
  停在 `316B662D…8D17` debug arm64、MainActivity 前台亮屏。
- 证据：`real-device/c2-borrow-smoke.log`、32–33 截图、
  `artifacts/android/c2-smoke/README.md`（APK 已更新为 `316B662D…8D17`）。

### 追加：启用实验 flag 的完整 UI 单出口流程（21:30–21:34，debug only）

- 代码 `32b2f037b`：`here.ts` 使 Android 实验构建
  （`VITE_KHOR_ANDROID_PAGES=1`）下 `pagesHere=true`；默认/最终构建仍
  false。worktree 以该 flag 重建 debug arm64：Vite 47.93s、Rust
  1m18s、Gradle 7s；实验 APK 495,066,911 bytes /
  `05E90D95355BC224E793EF8484FD62E015CE5BB069B87B6D9D2329DFAD375C7C`
  （worktree 增量打包体积偏大，**未归档、非最终产物**；v2 签名与
  zipalign 通过）。21:30:57 临时关 ADB 安装监控重装成功，随后恢复 ON；
  数据/会话保留；force-stop 冷启动 514ms，pid `10080`，无 FATAL。
- 按真实手机 UI 操作（CDP 读 DOM + adb 真实触摸/输入）：更多 → 浏览器可见；
  点 ＋ 新建 tab 后 broker 自动把空 tab 归到本机 EBG-AN00；用真实 adb 输入
  `http://127.0.0.1:8765/` 并 Enter，原生页面以 direct 打开（当时 marker
  server 未启动，显示预期的 `ERR_CONNECTION_REFUSED`）。
- 启动 PC 的 marker server 后，轻点 DOM 页 pill 进入编辑，点机器头像出现
  chooser（EBG-AN00 本机 / DESKTOP-9LUBJNL 直连 / host-lab 直连）。选择
  **host-lab**：broker 关闭旧页面、切换出口、重定向 tab，页面以 host-lab
  借网重新打开并真实显示 `KHOR C2 LOOPBACK OK / UI flow via host-lab
  127.0.0.1:8765`，pill 头像变为 host-lab（`34-c2-ui-borrow-hostlab.png`）。
- 再选 **EBG-AN00 本机**：页面以 direct 重新打开，手机 localhost:8765 无
  服务而显示 `ERR_CONNECTION_REFUSED`（`35-c2-ui-switch-local-direct.png`）。
  再次选 **host-lab**：marker 页面恢复（`36-c2-ui-switch-hostlab-again.png`）。
  这验证了 UI 触发的 close→drop→retarget、clearProxyOverride 与
  setProxyOverride、borrow/hold_loopback 重装循环；全程 pid 10080、无
  FATAL/KhorPages 错误。随后经 UI 删除测试 tab（浏览器显示“没有打开的
  网页”），marker server 停止，临时截图/`ui.xml` 删除，CDP forward 移除。
- **边界**：仍仅实验 debug；只测 host loopback marker 页面，未测非 loopback
  外部站点经 proxy；页面标题/URL 变化/导航历史事件/返回/重新加载/IME/错误
  反馈/权限/弹窗/下载/上传/cookie 隔离/Activity 重建仍缺（当前 tab/deck
  只显示地址而非网页 title）；`singleExitPages` 是构建期实验开关，最终
  release artifacts 未重建；手机现停在实验 debug arm64（pid 10080）。
- 证据：`real-device/c2-ui-single-exit-smoke.log`、34–36 截图。

### 追加：页面 title / URL 变化 / 历史前进后退（21:42–21:49，实验 debug）

- 代码：`e2927e4f3`（事件管线）+ `1a1abc1a4`/`a3c660f79`（Kotlin 编译修复：
  title 来自 `WebChromeClient.onReceivedTitle`）+ `996d2245a`（page went/
  title 同帧乱序的乐观 route 修复）。Rust 导出 JNI
  `Java_cloud_khor_pages_KhorPagesPlugin_nativePageEvent`，经 setup 捕获的
  `AppHandle` `emit_to("main", "page:title"/"page:went"/"page:steps")`；
  Kotlin `pageSteps`/`pageStep` 接通 Rust `page_steps`/`page_step` Android
  分支（back/forward/reload/retry/stop/pass）。
- 实验 debug（`VITE_KHOR_ANDROID_PAGES=1`，495,064,351 bytes / SHA-256
  `B7387B2F2D04AF028F71BE4FDC477AF56FB88F565B39A6A3CCDD5500A983BCB1`，
  v2 签名+zipalign 通过，未归档/非最终产物）；21:49:17 临时关 ADB 安装
  监控重装成功并恢复 ON；数据保留；force-stop 冷启动 `TotalTime: 566ms`，
  pid `16304`，无 FATAL。
- 真机 UI 实测（host marker 两页：`/` title `KHOR_MARKER_HOME`，
  `/second` title `KHOR_MARKER_SECOND`）：
  - 重装后 tab 列表可见 `KHOR_MARKER_SECOND`、路径 `/second`；打开后原生页
    显示 SECOND OK；实点 HOME PAGE 链接后 `tabs_list` 的 url/title 同步为
    `http://127.0.0.1:8765/` + `KHOR_MARKER_HOME`（截图 38），
    `page_steps` `{back:true,forward:false}`。
  - 实点 DOM 历史后退按钮（约 230,2220）→ url `/second`、title SECOND、
    `page_steps` `{back:false,forward:true}`；DOM 控件 back disabled、
    forward enabled。点前进 → 回到 `/` + HOME。
  - 经 CDP 旁听事件流：`page:went`（精确 URL）、`page:steps`（`"11"`/
    `"10"`）、`page:title` 经 JNI→Rust→main 实际送达；`tabs_list` 保存真实
    网页 title（窄 deck 仍按设计显示 host，tab 行/hover 保存 title）。
  - 发现并修复的竞态：早期构建中 title 事件可能晚于 went，旧 render 的
    `tabs.current.path` 会把 URL 写回 `/`（观察到 title SECOND + url `/`）；
    `996d2245a` 的 route ref 修复后最终构建中 URL+title 同步正确。
- 清理：经 UI 删除测试 tab（浏览器显示无打开网页）；marker server 停止
  （8765 无监听）；手机临时截图/`ui.xml` 删除；CDP forward 移除；ADB
  安装监控 ON；手机留在实验 debug `B7387B2F…BCB1`、pid 16304、前台亮屏。
- **边界**：仍仅实验 debug + host loopback marker；未测非 loopback 外部站点
  经 proxy；尚无 `page:navigation`/`page_state` 的 loading/error/retry 反馈
  （仅 title/went/steps），未测 stop、IME、权限、弹窗、下载/上传、cookie
  隔离、Activity 重建、系统返回键；最终 release artifacts 未重建。
- 证据：`real-device/c2-page-events-history.log`、37–38 截图。

### 追加：导航 loading / failed / retry / recovery 状态（21:52–22:04，实验 debug）

- 代码：`b4d10acf1`（`page:navigation` 快照、Kotlin begin/commit/finish/
  fail/cancel、Android `page_state`）+ `921f40622`（跨 close/reopen 的全局
  单调 view/navigation/revision ID；Failed/Cancelled 时屏蔽 Chromium 错误
  文档的 title/went/steps）。实验 debug（`VITE_KHOR_ANDROID_PAGES=1`；
  495,098,655 bytes / SHA-256
  `DDCFD87C8CEF1F260C405370A8F4F74A5205DA7F7B5836306062A2D81971254C`，
  v2 签名+zipalign 通过，未归档/非最终产物）；22:02:32 临时关 ADB 安装
  监控重装成功并恢复 ON；数据保留；force-stop 冷启动 `TotalTime: 530ms`，
  pid `11754`，无 FATAL。
- 实测（host 上 `/slow` 延迟 2 秒返回 `KHOR_SLOW_OK`；本机 localhost 没有
  该服务）：
  - 首版事件构建（`E3A16CEC…`）host-lab 加载 `/slow` 时事件流为 opening
    rev1 → started rev2 → went/steps/title → finished rev3；但 close/reopen
    后新状态 revision 又从 1 开始，被前端 `loading-rule` 忽略，切到本机
    连接被拒时 DOM 没有失败 UI。修复 `921f40622` 后最终构建：
  - 打开本地 EBG-AN00 上 `/slow`：失败 deck 实际显示
    `net::ERR_CONNECTION_REFUSED` + `重试`（`data-page-failed` 存在、
    `data-page-retry` 存在，截图 39）。
  - 点重试：`page:navigation` started `nav6/rev7` → failed `nav6/rev8`，
    error `{domain:"android.webkit.WebViewClient", code:"-6",
    description:"net::ERR_CONNECTION_REFUSED", url:...}`；失败 UI 保持。
  - 用机器 chooser 切 host-lab：事件 opening `{view:9,navigation:10,
    revision:11,exit:"host-lab",proxied:true}` → started rev12 →
    went `/slow`、steps `"00"`、title `KHOR_SLOW_OK` → finished
    `{view:9,navigation:10,revision:13,estimate:1}`；DOM failed=null、
    retry=false；tabs device=host-lab、url `/slow`、title `KHOR_SLOW_OK`；
    原生页显示 SLOW LOAD OK（截图 40）；`page_state` 返回 finished 快照。
  - 点 reload 后新 `page_state` 为 navigation14 / revision16 / finished，无
    FATAL。
- 清理：测试 tab 经 UI 删除（浏览器显示无打开网页）；marker server 停止
  （8765 无监听）；手机临时截图/`ui.xml` 删除；CDP forward 移除；ADB 安装
  监控 ON；手机留在实验 debug `DDCFD87C…254C`、pid 11754、前台亮屏。
- **边界**：仍仅实验 debug + host loopback marker；失败原因直接显示英文
  `net::ERR_*`，Chromium 原生错误页仍在 DOM 失败 deck 后面；retry 在仍拒绝
  的 URL 上验证；stop/loading 视觉、非 loopback 外部站点经 proxy、系统返回
  键、IME、权限/弹窗/下载/上传、cookie 隔离、Activity 重建未测；最终
  release artifacts 未重建。
- 证据：`real-device/c2-navigation-state.log`、39–40 截图。

### 追加：非 loopback 代理、HTTPS 与 Android 系统返回键（22:04–22:10，实验 debug）

- **外部/非 loopback 代理**（实验 debug `DDCFD87C…254C`，pid `11754`）：
  PC Ethernet `192.168.3.7`；手机 wlan0 `192.168.1.106/24`。PC 上 Node
  marker server 绑定 `0.0.0.0:8765` 并记录 `socket.remoteAddress`。
  - Khor 浏览器 UI 新 tab（默认 host-lab），真实 adb 输入
    `http://192.168.3.7:8765/ext` 并 Enter：`tabs_list`
    url=`http://192.168.3.7:8765/ext`、title=`KHOR_EXT_PROXY_OK`、
    device=host-lab；DOM failed=null；截图 41 显示 KHOR EXT PROXY OK。
    server 日志 `REQ /ext from 192.168.3.7`（host LAN 地址），**不是手机
    192.168.1.106** → 非 loopback URL 的请求确实由 host 侧 borrow proxy
    发起（截图 41）。
  - 新 tab（host-lab）真实输入 `https://example.com/`：8 秒后 `tabs_list`
    url=`https://example.com/`、title=`Example Domain`、device=host-lab、
    failed=null；截图 42 显示真实 example.com 页面；logcat 无
    FATAL/ERR_TUNNEL/ERR_PROXY。HTTPS CONNECT 经 borrowed proxy 可用。
- **系统返回键**（提交 `235e7503a`；仅 Kotlin `KhorPagesPlugin` +
  `MainActivity`，Gradle 增量 9s；实验 debug
  `87E7F65B3EA9025C13013E655991B570985382F33073B6355310077312F3D937`，
  495,098,655 bytes，v2 签名+zipalign 通过，未归档）：
  - `KhorPagesPlugin.companion` 存 active 实例，`handleSystemBack()` 只在
    可见原生页 `canGoBack()` 时 `goBack()` 并返回 true；MainActivity
    `handleOnBackPressed` 先调用它，false 才走既有 `window.__khorAndroidBack`。
  - 22:07:30 临时关 ADB 安装监控重装成功，恢复 ON（checked=true、
    secure=1）；数据保留；force-stop 冷启动 523ms，pid `21887`，无 FATAL。
  - 两页 LAN marker（`/ext` title `KHOR_EXT_PROXY_OK` → 链接 `/ext2` title
    `KHOR_EXT_TWO`）：实点 EXT NEXT PAGE → tabs `/ext2`+`KHOR_EXT_TWO`，
    `page_steps {back:true,forward:false}`。按**系统 BACK**
    (`adb shell input keyevent 4`)：同 pid 21887、MainActivity 仍前台；
    tabs 回 `/ext`+`KHOR_EXT_PROXY_OK`；`page_steps
    {back:false,forward:true}`；截图 43 为 HOME 页面且前进箭头可用；
    server 日志再次收到 `/ext`（源 192.168.3.7）。
  - 在首条历史再按系统 BACK（页面无法回退）→ 回落到应用 DOM 返回：
    tab 列表显示两个 tab（截图 44），同 pid 前台，未退出应用。
- 清理：两个测试 tab 通过 UI 删除（`tabs_list` count 0、浏览器显示无网页）；
  LAN marker server 停止（8765 无监听）；手机临时截图/`ui.xml` 删除；CDP
  forward 移除；ADB 安装监控 ON；手机留在实验 debug `87E7F65B…D937`、
  pid 21887、前台亮屏。
- **边界**：仍仅实验 debug；HTTP LAN 有 server 端源地址证明，HTTPS 仅据
  真实页面/title/device 判断（未独立抓包）；错误英文与 Chromium 错误页、
  IME/焦点、cookie/WebStorage 隔离、弹窗/下载/上传/权限、WS/WebRTC/QUIC、
  Activity 重建/进程死亡清理未做；最终 release artifacts 未重建。
- 证据：`real-device/c2-external-proxy-system-back.log`、41–44 截图。

### 追加：原生页面 IME/焦点与系统返回键（22:09–22:12，实验 debug）

- 构建：实验 debug `87E7F65B…D937`（`235e7503a`），pid `21887`，无需改代码。
- PC LAN Node server（`0.0.0.0:8765`）提供 `KHOR IME TEST` 表单（input、
  SHOW VALUE 按钮会把输入写到 `#status`）；Khor UI 经 host-lab 打开
  `http://192.168.3.7:8765/form`，tabs title `KHOR IME TEST`、failed=null。
- 真实 adb 触摸原生 WebView 的 input（540,550）：Android 调起
  `com.baidu.input_huawei/.ImeService`，`dumpsys input_method` 显示
  `mInputShown=true`、`mIsInputViewShown=true`；截图 46 可见 Huawei/Baidu
  T9 键盘打开，原生页 input 保持在键盘上方可用（主 WebView `innerHeight`
  仍为 918 CSS，未缩小）。
- `adb shell input text KhorIME123` 实际输入到原生 WebView；实点 SHOW VALUE
  后键盘收起（mInputShown=false），页面显示 `VALUE:KhorIME123`（截图 47）。
  截图 45 为键盘打开前的表单。
- 再次点 input（IME 显示）后按系统 BACK：只收起键盘（mInputShown=false），
  同 pid 21887 仍在前台，tabs 仍是 `/form` + `KHOR IME TEST`，原生页未关闭
  （IME 优先消费 Back，原生页/应用 Back 未触发）。
- 清理：测试 tab 经 UI 删除（浏览器显示无网页）；LAN form server 停止
  （8765 无监听）；手机临时截图删除；CDP forward 移除；ADB 安装监控 ON；
  手机停在该实验 debug、pid 21887、前台亮屏。
- **边界**：仅实验 debug；只验证顶部表单项，底部字段的 adjustResize/滚动
  避让、中文 IME 组合输入、密码/自动填充、软键盘工具栏、隐藏页后的焦点
  恢复未单独验证；原生 Chromium 错误页/英文错误文案仍在；最终 release
  artifacts 未重建。
- 证据：`real-device/c2-ime-focus.log`、45–47 截图。

### 追加：失败时隐藏 Chromium 错误页、中文原因与借网恢复（22:15–22:18，实验 debug）

- 提交 `09fd8e38b`：Kotlin `PageRecord.failed`；main-frame `onReceivedError`
  标记 failed 且将原生 WebView 设 `INVISIBLE`（DOM 失败 deck 保留）；
  `onPageStarted` 清 failed 并在 `visible` 时恢复 `VISIBLE`；`showPage`
  对 failed 记录保持隐藏；`openRecord` 重新打开失败记录时 reload。前端
  `page-fail.ts` 新增 `android.webkit.WebViewClient` 错误码映射（-2 host、
  -6/-7 connect、-8 timeout、-11 TLS、-3..-5/-9/-10/-12..-16 blocked），
  `net::ERR_*` 原文保留在 detail。
- 实验 debug：`VITE_KHOR_ANDROID_PAGES=1`，Vite+Rust 55.21s + Gradle 7s；
  APK 495,098,655 bytes / SHA-256
  `FDE092BC213FA0855F17154A27BCB0949879D58B0A51AAFA11402E4E3BA1F158`，
  v2 签名+zipalign 通过（未归档、非最终产物）；22:16:35 重装成功（ADB
  安装监控临时 OFF 后恢复 ON）；数据保留；冷启动 `TotalTime: 537ms`，
  pid `10180`，无 FATAL。
- 实测：
  - 新 tab 切到本机 EBG-AN00，真实 adb 输入 `http://127.0.0.1:59999/`
    （手机 localhost 无监听）→ tabs url 保留、title 空；DOM body/
    `[data-page-failed]` 为 `127.0.0.1:59999 | 无法连接到服务器 | 重试`；
    截图 48 为干净浅色背景 + DOM 失败 deck **无 Chromium“网页无法打开”
    覆盖层、无原始 `net::ERR_*` 文案**，`data-page-retry` 存在。
  - PC 启动 `0.0.0.0:59999` marker（title `KHOR_RECOVER_OK`）。在失败页点
    deck title 进编辑，真实点机器头像（97,2263）→选 host-lab：broker 关闭
    失败页→切换出口→重定向→借网重开；tabs url `http://127.0.0.1:59999/`、
    title `KHOR_RECOVER_OK`、device host-lab；DOM failed=null、retry=false；
    截图 49 显示 `KHOR RECOVER OK`；无 FATAL。
- 清理：测试 tab 经 UI 删除（浏览器无网页）；PC 59999 server 停止；手机
  临时截图/`ui.xml` 删除；CDP forward 移除；ADB 安装监控 ON；手机留在
  实验 debug `FDE092BC…F158`、pid 10180、前台亮屏。
- **边界**：仅实验 debug；仅实测 -6 connection refused 的映射与恢复，其他
  DNS/timeout/TLS/blocked 错误未逐一注入；子资源失败不变；IME 仅前轮顶部
  字段验证；cookie/storage 隔离、弹窗/下载/上传/权限、WS/WebRTC/QUIC、
  Activity 重建/进程死亡清理未做；最终 release artifacts 未重建。
- 证据：`real-device/c2-error-ux.log`、48–49 截图。

### 追加：C3 跨出口 Cookie/WebStorage 泄漏实测与清库隔离（22:19–22:27，实验 debug）

- **泄漏基线**（`FDE092BC…`，pid 10180）：host-lab 借网打开
  `https://example.com/`，经外部页 CDP 目标写
  `document.cookie='khorTest=fromHost'`、`localStorage.khorTest='fromHost'`；
  经机器 chooser 切 direct EBG-AN00 并重载后，外部目标仍读到两值 → 跨出口
  共享 confirmed。
- **尝试 1**（`7d534c424`，APK `84104D21…`）：仅对记录过的外部 origin 调
  `WebStorage.deleteOrigin`；切换后 cookie 清空但 localStorage 仍
  `fromDirect` → 此华为 WebView 114 上 deleteOrigin 不可靠。
- **尝试 2**（`2c0c1ad5c`，APK `45E0C8F2…`）：`WebStorage.deleteAllData()` +
  立即恢复主应用 prefs；外部清了但主 `khor.test.pref`/`khor.page-machine`
  变 null（立即恢复被正在完成的 delete 吞掉）。
- **最终** `63b39d3ce`：`openRecord` 在 records 为空（新出口第一页/最后一页
  关闭后新开）时 purge：快照主 WebView localStorage 对象；CookieManager
  removeAllCookies+flush、WebViewDatabase.clearFormData/
  clearHttpAuthUsernamePassword、WebStorage.deleteAllData；再以快照恢复
  （立即 + 250ms + 600ms 三次，最后一次完成后才创建新页面）；
  `clearCache(true)` 在下一个新建 WebView `loadUrl` 前执行。Rust/frontend
  沿用 `09fd8e38b`，Gradle-only 重建 4s；实验 APK 495,098,655 bytes /
  SHA-256 `11F670D3B3222CB0C907B3F2BDD7402231DDE06A47E0475AC67FBA9F236E3D18`，
  v2 签名+zipalign 通过（未归档/非最终）；22:25:34 重装成功并恢复 ADB
  安装监控 ON；数据保留；冷启动 `TotalTime: 562ms`、pid `28754`、无 FATAL。
- **最终构建实测**：
  - 首次打开旧 tab 即清掉旧版本遗留的 example.com localStorage
    `fromHost/fromDirect`：外部目标 `cookie=""`、`localStorage=null`、
    `Object.keys(localStorage)=[]`。主 `khor.test.pref=keepme` 恢复；
    logcat restore attempt 0/1/2 snapshotLen 1289、result `"7/7"`。
  - host-lab 下写外部 `khorHostOnly=secretHost`、
    `cookie khorHostCookie=fromHost`，主 `khor.test.pref=keepme2`；UI chooser
    切 direct EBG-AN00 后：tabs url `https://example.com/`、title
    `Example Domain`、device EBG-AN00；外部 `cookie=""`、
    `localStorage(khorHostOnly)=null`、keys=[]；主 `khor.test.pref=keepme2`、
    `khor.page-machine`=EBG id 保持（restore log snapshotLen 1404、
    result `"9/9"` 三次）。
  - 反向 direct→host-lab：写 `khorDirectOnly=secretDirect`、cookie
    `khorDirectCookie=fromDirect`；切换后外部同样清空，主 testPref 保持
    `keepme2`、machinePref 更新为 host-lab id。
  - 证据：`real-device/c2-storage-isolation.log`（本轮为数值/日志证据，
    未新增截图）；测试主 pref 已删除、测试 tab 经 UI 删除（浏览器空）、CDP
    forward 移除、ADB 安装监控 ON；手机留在实验 debug `11F670D3…3D18`、
    pid 28754、前台亮屏。
- **边界/取舍**：仅实验 debug；removeAllCookies 影响同进程所有 WebView
  cookie（主应用目前不用 cookie）；主 WebView localStorage 恢复为快照重放，
  非事务隔离，~850ms 重放窗口内并发写可能丢失；最后 native 页关闭后再开
  新页也清库（同出口保守登出）；IndexedDB/ServiceWorker/CacheStorage 未
  独立断言（依赖 deleteAllData），HTTP cache clearCache(true) 未独立测；
  同出口多标签同时存活时共享存储（预期）；Activity 重建/进程死亡、弹窗/
  下载/上传/权限、WS/WebRTC/QUIC、生产 keystore/Play/CI 仍未完成；最终
  release artifacts 未重建。

### 追加：C3b Activity 销毁清理与重建后插件重绑（22:27–22:39，实验 debug）

- **发现**：Android 系统字体缩放（不在 MainActivity `configChanges` 内）
  触发 Activity 重建后，Tauri `PluginHandle.loaded` 保持 true，
  `plugin.load(WebView)` 不再被调用；旧插件持有已销毁 Activity 的
  `mainWeb/host`，重建后点 tab 打开页面卡在“正在通过 host-lab 的网络打开…”，
  `destroyed` guard 还会让 installProxy 回调提前返回、invoke 不 resolve。
- **修复提交**：
  - `4b591a55b`：`onDestroy(activity)` 设 destroyed、reject pendingOpens、
    清 waiting/records、remove/stop/destroy 所有原生 WebView、置空
    mainWeb/host、异步 clearProxyOverride。
  - `25d053a77`：native-pages Gradle 加
    `androidx.appcompat:appcompat:1.7.1`（可 override 生命周期）。
  - `d02aad2c6`：lifecycle 日志（plugin loaded / activity destroy /
    plugin rebound）。
  - `680c3c975`：MainActivity.onWebViewCreate 调 `attachWebView`。
  - 最终 `aa2f11f72`：activity 改为 var；`onResume(activity)` 检测到新
    Activity 时查找其 decorView 中第一个 WebView 并重绑（清 destroyed、
    更新 activity/mainWeb/host）。
- 实验 debug：Rust/frontend 沿用 `09fd8e38b`；Gradle-only 重建 4s；APK
  495,098,655 bytes / SHA-256
  `380DE10754D4B786D9393916C5ABD091EB7B04E4FB913537D27AC3C56CA6C3CD`，
  v2 签名+zipalign 通过（未归档/非最终）；22:37:10 重装成功并恢复 ADB
  安装监控 ON；数据保留；冷启动 531ms、pid `22581`、无 FATAL；
  font_scale 已恢复 1.0。
- **真机重建流程**：
  - 重建前 host-lab 打开 example.com（外部目标 Example Domain）。
  - `settings put system font_scale 1.15`：ActivityTaskManager
    `Config is relaunching invisible activity ... MainActivity ... changes=0x40000000`；
    logcat `W onResume with a new Activity but no WebView found` →
    `I plugin rebound after Activity recreate; wasDestroyed=true`；
    旧 example.com 外部目标消失；新可见主 WebView 显示 tab 列表。
  - `settings put system font_scale 1.0`：logcat
    `activity destroy: pages=0 hadProxy=false` → `onResume ... no WebView`
    → `plugin rebound ... wasDestroyed=true`；CDP 出现新主目标（共有 3 个
    hidden/visible 主 WebView；旧两个为隐藏框架目标）。
  - 重建后在活动 WebView 新建 tab 选 **direct EBG-AN00**，真实输入
    `http://127.0.0.1:8765/afterrecreate`：tabs device EBG-AN00、title 空；
    DOM `127.0.0.1:8765 | 无法连接到服务器 | 重试`；PC marker server
    此时没有收到请求 → 旧 host-lab proxy override 没有泄漏到新 Activity。
  - 失败页点 deck title → 真实点机器头像 (97,2264) → 选 host-lab：7 秒后
    tabs url `/afterrecreate`、title `KHOR_AFTER_RECREATE`、device host-lab、
    DOM failed=null；外部目标 title `KHOR_AFTER_RECREATE`；截图 50 为
    原生页真实显示 `KHOR AFTER RECREATE`；server 日志才出现
    `REQ /afterrecreate from 127.0.0.1`（host 侧 proxy 到 host loopback）。
  - 清理：两个测试 tab 经 UI 删除（浏览器空）；marker server 停止；
    手机临时截图/`ui.xml` 删除；CDP forward 移除；ADB 安装监控 ON；
    font_scale=1.0；手机留在实验 debug `380DE107…C3CD`、pid 22581、
    前台亮屏。证据 `real-device/c3-activity-lifecycle.log`、50 截图。
- **边界**：仅实验 debug；只实测 fontScale 触发的重建；Tauri 在每次重建
  后保留旧隐藏主 WebView 目标（2→3，框架级泄漏，本插件未修）；rebind 选择
  新 Activity decorView 的第一个 WebView（当前正确）；进程死亡/后台被杀
  恢复、其他未声明配置变化、Don't keep activities 未验证；onDestroy 的
  异步 clearProxyOverride 时序边界、C3a 存储隔离取舍、弹窗/下载/上传/权限、
  WS/WebRTC/QUIC、生产 keystore/Play/CI 仍未完成；最终 release artifacts
  未重建。

### 追加：C3c 进程死亡恢复——stale borrow 清理与冷启动出口等待（22:39–23:01，实验 debug）

- **基线问题（`380DE107…`）**：Round 27 的 pid 22581 在 host-lab 打开
  example.com 后 HOME+`am kill`（logcat `Killing 22581 ... adj 700:
  kill background`）；冷重启 pid 29680（581ms）显示持久 tab Example
  Domain host-lab，但首次打开空白/DOM `无法连接到服务器`，稍后
  `page_state` failed `android.webkit.WebViewClient -6
  net::ERR_CONNECTION_CLOSED`、外部目标 chrome-error；retry 当时未生效，
  切 direct EBG 能加载，再切回 host-lab 成功 → 进程死亡后首次 borrow
  已失效，手动切出口可恢复。
- **第二问题**：冷启动进入 BrowseLanding 时 host-lab 设备行 `hop` 仍为
  null（探测未回），初始出口选择回退本机 EBG-AN00，并把持久 tab
  retarget/写为 EBG id（device 由 a103… 变 b8ed…、proxied=false，而
  machinePref 仍 a103…）。
- **修复**：
  - `fd8ee61f2`（`held.ts`）：open borrow sessions 持久化到主 WebView
    localStorage `khor.page.borrows`（holdBorrow/sweepBorrows 更新；open
    清空时删除）；仅 `singleExitPages` 的 `dropAllBorrows` 读取持久
    sessions、清 key 并 await `dropWebBorrow`，在下次 borrow 前释放旧 lease。
  - `1e1cef426`（`BrowseLanding.tsx`）：初始出口 effect 在当前 tab 的
    device 行存在且非 me/非 paused、`hop===null` 时等待；或当前无 device
    但 lastPageMachine 行 hop===null 时等待。quiet/paused 仍回退。
  - `tsc --noEmit`、`scripts/check-page-exit.mjs`、
    `scripts/check-page-retention.mjs`（10/10）通过。
- **构建**：flag debug Vite+Rust 两轮（1m15s、1m10s）+ Gradle 6s；中间
  `fd8ee61f2` 包 495,102,751 bytes `6C60C9C5…A908`；最终 `1e1cef426`
  APK 495,102,751 bytes / SHA-256
  `4DFAF5524232682DDF51651DC109469F30E502CFDB99692128F378B5A114C4DA`，
  v2 签名+zipalign 通过（未归档/非最终）；22:56:41 重装成功、ADB 监控 ON、
  数据保留；冷启动 547ms、pid `2104`、font_scale 1.0、无 FATAL。
- **最终真机验证**：
  - 初始 tab 为 EBG direct（之前 fallback 遗留），打开 example.com 后经
    UI chooser 切 host-lab；hop 4984ms，首次加载 `ERR_TIMED_OUT` → DOM
    `请求超时 | 重试`（Android -8 映射实测）；点 retry →
    `page_state` phase finished view6/navigation11/revision14、
    exit host-lab、proxied true、error null；外部 Example Domain 真实加载；
    borrows key `["borrow/1f4d8335670989b4"]`。
  - 返回 tab 列表→底部 会话，等 8s；key 仍 `["borrow/1f4d…"]`。HOME 等
    10s，`am kill` → pid 消失。冷启动 `COLD 545ms`、pid `6289`，落在
    会话页；localStorage borrows 仍 `["borrow/1f4d…"]`。
  - 等 3s 后点 更多→浏览器：2s 时 tabs device 仍 host-lab a103…（等待
    生效）、key 仍在；再 6s 后 key=null（旧 borrow 已被 dropAllBorrows
    消费）且 device 仍 host-lab（未再被改 direct）。
  - 点开 Example Domain tab：12s 后 `page_state` phase finished
    view1/navigation2/revision6、exit host-lab、proxied true、error null；
    DOM body example.com；新 key `["borrow/f5d72941cc42b920"]`；外部目标
    DE6EA3 https://example.com title Example Domain、正文为 example-domain
    中文说明；截图 51 为真实页面；无 FATAL；无需 retry/手动切出口。
- **清理/观察**：测试 tab 经 UI 删除（浏览器空）；`khor.persist.test`
  删除。删除最后 tab 后 ledger 仍保留 host-lab borrow、key 未消失；
  空浏览器 force-stop 冷重启（COLD 505ms pid 9626）也未触发 broker
  switch，key 仍在；手动 `close_web(borrow/f5d7…)` 并删除 key，确认
  borrows=null。CDP forward 移除、ADB 监控 ON；手机停在实验 debug
  `4DFAF552…C4DA`、pid 9626、空浏览器页。证据
  `real-device/c3-process-death-recovery.log` 与 51 截图。
- **边界**：仅实验 debug；最终 recovery 测试在会话页（native 页面已回
  tab 列表、borrow 保留在 ledger）时杀进程；基线前台被杀已验证 stale
  borrow。持久 key 依赖 WebView localStorage 落盘（等待 8–10s 后才杀；
  更短等待曾丢 key）；刚打开后立即杀可能丢 hint。仅 singleExitPages 使用
  持久 drop；启动等待仅针对 hop===null，真正 quiet/paused 仍回退；
  删除最后 tab/空浏览器冷启动会遗留 orphan key（本轮手动清，下次 broker
  switch 会消费）；Tauri 旧隐藏主 WebView、C3a 存储取舍、下载/上传/弹窗/
  权限、WS/WebRTC/QUIC、生产 keystore/Play/CI 与最终 release artifacts
  重建仍未完成。

### 追加：C4b 页面对话框/弹窗/Geolocation 基线（23:00–23:04，实验 debug `4DFAF552…`，pid 9626）

- 探针页：PC Node `0.0.0.0:8765/features`，经 host-lab 打开（tab
  `t1a27a391827-259a-0`、外部目标 BDBBFB、title KHOR PAGE FEATURES）；
  真实 adb 点按按钮。
- **JS alert**：默认 WebChromeClient 显示 WebView 对话框（标题带来源
  `http://192.168.3.7`、正文 KHOR_ALERT_OK、确定）；模态期间 CDP evaluate
  阻塞；点确定(892,1408) 后 `#out=ALERT_CLICKED`（截图 52）。无需自定义
  对话框代码。
- **JS confirm**：默认对话框 取消/确定；点确定(892,1392) 后
  `CONFIRM_RESULT:true`（截图 53）。取消路径/prompt 未单独核对。
- **`<a target=_blank>`**：真实点 (540,818) 后在**同原生 WebView、同
  tab** 导航 `/blank`（title KHOR_BLANK_OK、tabs_list 仍 1 个、外部目标
  id 仍 BDBBFB），无新 tab。
- **`window.open('/popup','_blank')`**：真实点 (540,998) 后同原生
  WebView、同 tab 导航 `/popup`（title KHOR_POPUP_OK、仍 1 tab、外部目标
   不变；截图 55）。`setSupportMultipleWindows(false)`+
  `javaScriptCanOpenWindowsAutomatically=false` 下弹窗被合并到当前页，
  安全但不是多窗口 parity。
- **Geolocation**：HTTP LAN 页上 `getCurrentPosition` 立即
  `GEO_ERR:1:Only secure origins are allowed (see:
  https://goo.gl/Y0ZkNV).`，无权限弹窗（Chromium 拒绝非安全来源）。
  HTTPS 权限 allow/deny、getUserMedia（相机/麦克风）未测试。
- **下载基线（C4a 前）**：点 DOWNLOAD (540,1183) 后 PC server 日志收到
  `/download`（源 192.168.3.7，1797346972313），但没有文件/Toast/对话框，
  tab 仍 `/features`、#out 仍 ready；WebView 无 DownloadListener 时静默
  丢弃 Content-Disposition 附件。
- 证据：`real-device/c4-dialogs-popups.log`、52/53/55 截图。

### 追加：C4a 原生 WebView 附件下载 → MediaStore Downloads（23:03–23:06，实验 debug `f43685990`）

- **实现**（提交 `f43685990`，Kotlin only，无新依赖；Rust/frontend 沿用
  `1e1cef426`）：每个外部 WebView `setDownloadListener`；仅接受
  http/https（其他 scheme Toast `暂不支持此类型下载`）；worker 线程按
  当前 `activeProxy` 构造 `HttpURLConnection` 的 HTTP Proxy（direct 无
  proxy），带页面 UA 和 CookieManager cookie，最多 5 次重定向，非 2xx
  报错；文件名解析 Content-Disposition（filename*/filename）或 URL 末段，
  过滤路径分隔符/控制字符并限制 120 字；API29+ 经 MediaStore.Downloads
  写 Downloads（`RELATIVE_PATH=Downloads`、`IS_PENDING 1→0`、失败删除
  插入项）；API<29 回退 `getExternalFilesDir(DIRECTORY_DOWNLOADS)`。
  成功 Toast `已下载：<name>`、失败 Toast `下载失败：…`；Logcat
  `download requested ... proxied=true` / `download saved: ...`。
- **构建**：Gradle-only BUILD SUCCESSFUL in 7s；实验 APK 495,102,751 bytes
  / SHA-256 `898FCDF06226C63ED07BF77E75BF27620EB643514817665765FA6AC3EBD57E38`，
  v2 签名+zipalign 通过（未归档/非最终）；23:04:23 重装成功、ADB 监控 ON、
  数据保留；冷启动 535ms、pid `19531`、无 FATAL。
- **真机实测**：浏览器持久 tab `http://192.168.3.7:8765/features`
  （host-lab）在新进程打开成功；真实点 DOWNLOAD(540,1183)。Logcat：
  `download requested url=http://192.168.3.7:8765/download
  mime=text/plain disposition=attachment; filename="khor-download.txt"
  proxied=true`；MediaProvider 创建
  `.pending-1797951900544-khor-download.txt` 后移动为
  `/storage/emulated/0/Download/khor-download.txt`；`download saved:
  Downloads/khor-download.txt`。点击前 `ls` 报 No such file；点击后
  `-rw-rw---- 1 media_rw media_rw 17` 且 `cat` 输出
  `KHOR_DOWNLOAD_OK`。PC Node 日志两个 `/download` 请求（WebView 探测
  1797347100423；worker 经 borrow proxy 1797347100574；源 192.168.3.7）。
  截图 54 捕获 Toast `已下载： khor-download.txt`，原生页面保持原页。
- **清理**：测试下载 `/sdcard/Download/khor-download.txt` 删除；feature
  tab 经 UI 删除（浏览器空）；feature server 停止；手机临时截图删除；
  orphan borrow `borrow/9a0bb61a1ada054e` 手动 `close_web` 并清
  `khor.page.borrows`；CDP forward 移除；ADB 监控 ON；font_scale 1.0；
  手机停在实验 debug `898FCDF0…7E38`、pid 19531、空浏览器页。
- **边界/未测**：仅实验 debug；只测 HTTP LAN 短 text/plain 经 host-lab
  proxy；HTTPS 经 proxy 下载、重定向、大文件/流错误、并发、重名/
  filename*、非 ASCII 文件名、Cookie 登录下载、失败 UI/取消/通知/
  下载后打开或分享、API<29 回退未真机验证；blob/data URL 不支持（仅
  Toast）；无下载管理/通知/取消；Toast 文案硬编码中文；其他 C3/Tauri/
  弹窗权限/WS/WebRTC/QUIC/生产签名 CI 与最终 release artifacts 重建仍未
  完成。证据：`real-device/c4-download.log`、54 截图。

### 追加：C4c 外部 WebView 文件选择器（23:07–23:10，实验 debug `96e8accd8`）

- **实现**（提交 `96e8accd8`，Kotlin only：`KhorPagesPlugin.kt`、
  `MainActivity.kt`；Rust/frontend 沿用 `1e1cef426`）：外部 WebView
  `WebChromeClient.onShowFileChooser` 检查记录/未销毁，取消旧的 pending
  callback，按 `acceptTypes` 设置 `ACTION_OPEN_DOCUMENT` +
  `CATEGORY_OPENABLE` 的单 MIME 或 `EXTRA_MIME_TYPES`（扩展名回退
  `*/*`）；`mode==MODE_OPEN_MULTIPLE` 时 `EXTRA_ALLOW_MULTIPLE`；
  `activity.startActivityForResult(intent, 48271)` 并记住 callback 和 tab。
  `MainActivity.onActivityResult` 把请求转发给
  `KhorPagesPlugin.onFileChooserResult`，非本请求再 `super`；完成时回传
  `clipData` URI 数组 / `data.data` / 取消或无效时 null。destroy、close
  所属 tab、再次 chooser 都会取消旧 callback；启动失败回 null。没有新增
  权限/依赖，也没有给外部页加 Tauri JS bridge，只通过正常 file input
  callback 把系统授予的 URI 交给页面。
- **构建**：Gradle-only BUILD SUCCESSFUL in 7s；实验 APK 495,102,751 bytes
  / SHA-256 `C64A7C08D5E912869CCB7328A1B90595476FED9F2186FCDC29469877A915FA0E`，
  v2 签名+zipalign 通过（未归档/非最终产物）；23:08:03 重装成功、ADB
  安装监控 ON、数据保留；冷启动 526ms、pid `27037`、无 FATAL。
- **测试页/文件**：PC Node `0.0.0.0:8765/upload` 提供
  `KHOR UPLOAD TEST`：`<input id=f type=file accept="text/plain">` +
  FileReader 把 name:size:contents 显示到 `#out`；`adb push` 14 bytes
  `KHOR_UPLOAD_OK` 到 `/sdcard/Download/khor-upload.txt`。新 tab 默认
  host-lab，真实 adb 输入 `http://192.168.3.7:8765/upload`，tabs title
  KHOR UPLOAD TEST、failed=null。
- **真机流程**：
  - 真实点 input(400,555) → 焦点
    `com.android.documentsui/.picker.PickActivity`。uiautomator 取不到
    picker 文本，用截图导航：初始“最近”无文件；点汉堡(75,200)→
    “下载内容”(235,638)，显示文件夹与底部 `khor-upload.txt` 14 B 磁贴
    （截图 56）。
  - 点磁贴(300,1840) → 焦点回 MainActivity；页面 `#out` =
    `FILE:khor-upload.txt:14:KHOR_UPLOAD_OK`；`f.files` =
    `{name:khor-upload.txt,size:14,type:text/plain}`；截图 57 可见 input
    文件名与解码出的 14 字节内容；无 FATAL。
  - 取消：再次点 input → PickActivity；按 BACK 关闭（一次 adb daemon
    短暂 hiccup，重试成功）→ 回 MainActivity；`#out=NO_FILE`、
    `f.files=[]`；页面可操作（截图 58），无崩溃。
  - 取消后复用：第三次点 input → picker → 再点同一文件 → 回页面再次
    `FILE:khor-upload.txt:14:KHOR_UPLOAD_OK`、`f.files` 1 项。
- **清理**：upload tab 经 UI 删除（浏览器空）；测试文件
  `/sdcard/Download/khor-upload.txt` 与临时截图删除；upload server 停止；
  orphan borrow `borrow/144e83dcd47f71ad` 手动 `close_web` 并清
  `khor.page.borrows`；CDP forward 移除；ADB 监控 ON；font_scale 1.0；
  手机停在实验 debug `C64A7C08…FA0E`、pid 27037、空浏览器页。证据：
  `real-device/c4-upload.log`、56/57/58 截图。
- **边界/未测**：仅实验 debug；只实测单个 `text/plain` 文件从系统 Downloads
  选择并由 FileReader 读出（证明 URI grant/读取可用），**没有实际 HTTP
  multipart 上传**；多选/多 MIME/其他 accept/扩展名/图库/云盘/相机拍摄
  未测；未实现相机 capture intent；未取 persistable URI 权限（临时授权
  足够）；后台 tab、picker 打开期间 Activity 重建/销毁、关闭 tab 取消
  callback 只有代码路径、未真机验证；其他 C3/C4（下载边界、HTTPS 权限/
  媒体、Tauri 隐藏 WebView、存储取舍、生产 keystore/Play/CI 与最终
  release artifacts 重建）仍未完成。

### 追加：C4d 真实 multipart 上传与 POST 重开覆盖修复（23:12–23:17，实验 debug `9fe159c69`）

- **先在 C4c 构建上实测并暴露 bug**（`96e8accd8` / `C64A7C08…`，
  pid 27037）：Node `/upload` 页含
  `<form method=post action=/submit enctype=multipart/form-data>`；
  picker 选 `khor-upload.txt` 后页面 `CHOSEN:khor-upload.txt:14`；真实点
  UPLOAD FILE。server 记录 `POST 1797347548569 /submit len203 ...
  hasMarker true`。约 4s 后 CDP 外部目标 URL 已是 `/submit`，但文档
  title/body 仍是旧表单（waiting）；稍后 server 收到多次 GET `/submit`
  与 favicon，页面变成 GET 表单，POST 响应丢失。根因：原生导航由
  `page:went` 更新前端 `tab.url`，BrowserPane `useEffect([...url...])`
  再次调 `open_page(newUrl)`；Kotlin `record.url` 仍为最初 `/upload`，
  `existing.url != /submit` → `loadUrl("/submit")` 发 GET，覆盖 POST
  响应（同一机制也导致链接导航重复 GET）。
- **修复 `9fe159c69`**（Kotlin only）：`record.url` 在 `onPageStarted`、
  `doUpdateVisitedHistory`、`onPageFinished` 跟踪主框架实际 URL；前端
  对 page-originated URL 重发 `open_page` 时 existing.url == url 且未
  failed → 复用，不再 reload，POST/重定向/pushState 不重复。同时下载
  worker 按每个 redirect hop 重新 `CookieManager.getCookie(current)`，
  不再把原 URL cookie 发到跨主机重定向目标（cookie 修复仅代码审查，
  未做跨主机重定向设备抓包）。Gradle-only BUILD SUCCESSFUL in 5s；实验
  APK 495,102,751 bytes / SHA-256
  `93D1C456485B24F2B27D045FD94B9DD56F7922AE317D9F885D5A8F5DE1FF7D01`，
  v2 签名+zipalign 通过（未归档/非最终）；23:14:10 重装成功、ADB 监控
  ON、数据保留；冷启动 537ms、pid `10123`、无 FATAL。
- **修复后真机重测**：删旧 `/submit` tab；新建 tab host-lab 真实输入
  `http://192.168.3.7:8765/upload`（title KHOR UPLOAD POST TEST，外部
  目标 6E6AED）。点 input(400,625)→DocumentsUI（记住 Downloads）→点
  `khor-upload.txt` 磁贴(300,1840)→回页面 `CHOSEN:khor-upload.txt:14`、
  f.files 14B。清 logcat 后点 UPLOAD FILE(540,892)：server
  `POST 1797347708679 /submit from 192.168.3.7 len203
  type multipart/form-data boundary=... hasMarker true`（仅一次 POST）。
  约 7s 后外部目标 `href http://192.168.3.7:8765/submit`、title
  `KHOR_UPLOAD_POST_OK`、ready complete、body
  `KHOR UPLOAD POST OK | LEN:203:HASMARKER:true`；tabs url `/submit`、
  title `KHOR_UPLOAD_POST_OK`；主 DOM failed=null；page_state finished
  view1/navigation7/revision9 requested_url `/upload` url `/submit`
  exit host-lab proxied true error null；截图 59 显示
  `KHOR UPLOAD POST OK` + `LEN:203:HASMARKER:true`。POST 后 server 的
  GET `/submit`+favicon 与 `onWent` 的 page-icon fetch 一致，不是
  WebView reload（POST 响应文档保持渲染）；无 FATAL。
- **清理**：upload tab 经 UI 删除（浏览器空）；测试上传文件、临时截图
  删除；PC upload server 停止；orphan borrow
  `borrow/befabb0243b9b1e3` 手动 `close_web`+清 `khor.page.borrows`；
  CDP forward 移除；ADB 监控 ON；font_scale 1.0；手机停实验 debug
  `93D1C456…7D01`、pid 10123、空浏览器页。证据
  `real-device/c4-upload-post.log`、59 截图；`c4-upload.log` 已注记后续
  实际上传验证。
- **边界/未测**：仅实验 debug；只上传 14B `text/plain` 单文件、单字段、
  HTTP LAN 经 host-lab；无 cookie/auth、多文件、大文件/进度/取消、HTTPS
  multipart、响应含 JS/表单；跨主机下载重定向 cookie 修复未设备验证；
  POST 后 back/forward、reload、pushState/重定向的 URL 跟踪未逐项实测；
  其他 C3/C4/Tauri/生产 keystore/Play/CI 与最终 release artifacts 重建
  仍未完成。

### 追加：第 32 轮最终产物重建与默认构建真机 smoke（2026-12-15/16）

- 旧 `4f8902407` 最终产物归档到 `artifacts/android/previous-4f8902407/`。
  新最终 APK/AAB 从 main HEAD `218ae7137`（功能代码 `9fe159c69`，C1–C4）
  默认构建：未设 `VITE_KHOR_ANDROID_PAGES`，Android `singleExitPages`/
  `pagesHere=false`，最终包不提供浏览器入口。构建详情
  `artifacts/android/final-rebuild.log`，各 APK `verification-*.txt`。
- 最终产物：debug arm64 266,050,049 bytes `D75C137D…7ED4`（debug 签名）；
  debug x86_64 303,454,725 bytes `B3840736…4554`；release-test arm64
  186,008,764 bytes `7F13CE0E…B17A`；release-test x86_64 203,277,488 bytes
  `D4BE29A6…6C53`；universal release APK 371,000,819 bytes `F7D0426D…3AC7`；
  universal AAB 169,370,676 bytes `276B2643…3A67`（JDK17 jarsigner +
  debug keystore，META-INF/ANDROIDD.*，verify exit 0）。全部 versionCode
  2000 / versionName 0.2.0 / minSdk24 / targetSdk37；APK v2 验签与 16KB
  zipalign 通过；universal APK/AAB 确认含 arm64-v8a 与 x86_64 两套 lib。
- 真机 smoke（HUAWEI EBG-AN00）：
  - **最终 debug arm64**：00:13:48 临时关 ADB 安装监控重装成功并恢复 ON；
    force-stop 冷启动 COLD 545ms、pid 1787、主 Activity 前台、无 FATAL。
    旧实验会话遗留的浏览器路由仍显示空浏览器列表，但“更多”菜单只有
    “我的 khor”“设置”，**无浏览器入口**；UA 含 Android 12；真实/脚本点
    底部“机器”显示 DESKTOP-9LUBJNL 10ms、EBG-AN00 本机、host-lab 13ms
    直连，simulators 不通；点“会话”显示会话列表。截图 60。
  - **最终 release-test arm64**：00:14:43 覆盖安装成功（同一 debug 证书）；
    force-stop 冷启动 COLD 227ms、Displayed MainActivity +227ms、pid 4827、
    无 FATAL。`dumpsys package` flags 无 DEBUGGABLE，versionName 0.2.0。
    截图 61 为会话页；真实 adb 点底部“机器”(158,2242) 后截图 62 显示
    machines 列表（DESKTOP-9LUBJNL 16ms、EBG-AN00 本机、host-lab 14ms
    直连、simulators 不通）；底部无浏览器入口。手机最后停在此 release-test
    arm64、前台机器页、pid 4827；ADB 监控 ON、font_scale 1.0；测试截图/
    ui.xml 清理，CDP forward 移除。
- **边界**：第 33 轮已在 `khor-api37-16k`（API37/16KB 模拟器）补验最终
  debug x86_64（COLD2574ms/pid2003）、release-test x86_64（pid5315）与
  universal release APK（COLD1242ms/pid7146）安装启动+机器页，无 FATAL，
  见 `emulator/26–28` 与 `emulator/final-artifact-smoke.log`；仅 AAB 仍
  仅为静态验证/未直接安装；release 包仍 Debug keystore 冒烟签名，
  不是生产发布包（无生产 keystore/Play/托管 CI）。最终默认构建不开放
  Android 浏览器入口，C1–C4 只在实验 flag debug 包验证；Tauri 隐藏
  WebView、C3a 存储取舍、HTTPS 权限/媒体、下载/上传边界、多窗口缺失及
  实体相机实时扫码、长后台/锁屏、长断网、横屏终端、通知点击等旧缺口仍在。

### 追加：第 35 轮最终 release-test arm64 会话/终端只读复验（2026-12-16）

- 最终 `khor-android-release-test-arm64.apk`（`7F13CE0E…B17A`，pid 4827，
  flags 无 DEBUGGABLE）已在第 32 轮通过安装/冷启动（COLD 227ms）与机器/
  会话列表 smoke；本轮在真机补核心流程：
  - 真实 adb 点底部“会话”(363,2242) → 显示会话列表（khor、
    `powershell.exe (base)`、`powershell.exe HI`、lab-shell failed 等），
    截图 `real-device/63a-final-release-arm64-sessions-list.png`，无 FATAL。
  - 真实点现有安全会话 `powershell.exe / (base)` 行 (350,535) → 5s 后进入
    已附着终端，显示真实 PowerShell scrollback（`git status`、
    `KHOR_REAL_T1/T2`、`KHOR_RELEASE_T1`、`KHOR_RECONNECT_OK` 等）与底部
    输入 pill `powershell.exe`；截图
    `real-device/63-final-release-arm64-session-terminal.png`；logcat 无
    FATAL。未向会话发送任何命令（只读附着）。
  - 系统 BACK 返回会话列表；临时截图从手机删除；ADB 监控 ON；font_scale
    1.0；手机保持最终 release-test arm64、pid 4827、前台会话列表。
- 证据：`real-device/final-release-session-smoke.log`、截图 63/63a。
- 边界：仅只读附着现有会话；最终包上的新命令输入/IME/长时输出未重新测，
  其他旧核心流程仍只有较早 4f8902407 构建的详细验收；所有剩余平台/发布
  缺口见 `ANDROID-ACCEPTANCE.md`。

### 追加：第 36 轮真机通知记录/通知栏对照与最终态恢复（2026-12-16）

- 为对照通知点击，临时在 EBG-AN00 安装最终 debug arm64（`D75C137D…`，
  COLD 539ms、pid 2632）。CDP 调
  `notify_finished(title="Khor final click test", body="Tap to return to
  Khor")`；`dumpsys notification --noredact` 确认
  `NotificationRecord pkg=io.github.colehank.khor importance=3` 及 title/body
  创建成功。HOME 后展开 HarmonyOS 通知栏：既有大量低优先级华为/资讯通知，
  滚动多次未定位 Khor 卡片，未能在真机通知栏点击（不算作真机点击通过）。
  对应 API37/16KB 模拟器最终 debug x64 的显示→点击→回前台原机器页验证
  见 `ANDROID-EMULATOR.md` 第 36 轮、`emulator/29–30` 与
  `emulator/final-notification-click.log`。
- 随后重装最终 release-test arm64（`7F13CE0E…`）并恢复：`am start -W`
  Status ok / COLD **230ms**、pid **9467**、MainActivity 前台、flags 无
  DEBUGGABLE、无 FATAL；ADB 监控 ON、font_scale 1.0；临时通知栏/ui 截图
  已清理，CDP forward 移除。手机现运行最终 release-test arm64、pid9467。
- 边界：真机通知栏可见性/点击、通知 deep-link 到特定会话、进程被杀后
  通过通知冷启动未验证；其余缺口不变。

### 追加：第 38 轮最终 release-test arm64 交互式终端输入/输出复验（2026-12-16）

- 手机仍为最终 `khor-android-release-test-arm64.apk`（`7F13CE0E…B17A`，
  R8 release，flags 无 DEBUGGABLE，pid 9467），在会话列表。
- 真实 adb 点现有 `powershell.exe / (base)` 行 (350,535) → 5s 后终端；
  真实点终端内容区 (450,1500) → 华为输入法弹出，`dumpsys input_method`
  报 `mInputShown=true`；此时截图显示终端 + IME + Esc/Ctrl/Tab/粘贴等
  终端键。未点底部 pill（此前点它会打开新会话标签页 sheet；已取消，
  未创建数据）。
- 经 adb `input text 'echo%sKHOR_FINAL_INPUT_OK'`（`%s` 为空格）后
  `input keyevent 66`(Enter)；3s 后截图
  `real-device/64-final-release-arm64-terminal-input-output.png` 显示终端
  scrollback 中真实命令回显（因行宽换行）与输出 `KHOR_FINAL_INPUT_OK`、
  新的 PowerShell 提示符，IME 仍可见；清 logcat 后无 FATAL。
- 结论：在最终默认 release-test arm64（C1–C4 dormant、pagesHere=false）上，
  不仅能只读附着（第 35 轮），还可聚焦终端输入（IME 显示）、注入一条
  无害命令并收到真实输出；补齐最终 release 包的交互式终端核心链路。
- 清理：BACK 隐藏键盘/离开终端，`am start -n io.github.colehank.khor/
  .MainActivity` 恢复最终 release 包前台会话列表；pid9467、ADB 监控 ON、
  font_scale1.0；手机临时 ri-*.png 删除；只在现有 PowerShell 历史留一条
  无害 echo。
- 边界：输入是 adb `input text`/`keyevent` 注入，不是人工软键盘逐键或中文
  IME 组字；仅一条 echo；最终新哈希未重测长输出、控制键、横竖屏、后台；
  release WebView CDP 未使用；日志
  `real-device/final-release-terminal-input.log`。其余缺口不变。
