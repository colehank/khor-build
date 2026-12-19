# Android 最终验收摘要（2026-12-16 更新）

> 本页是交付与审计索引，**不是“完整迁移已完成”的声明**。核心应用与
> 最终默认构建已在模拟器/真机通过安装启动 smoke；Android 原生网页
> （C1–C4）只在实验 flag debug 包验证，最终构建未开放；真机长时/边界项
> 与正式分发仍缺，详见末节。

## 当前结论

- **最终产物已重建（第 32 轮）**：6 个 APK/AAB 从 main HEAD
  `218ae7137`（功能代码 `9fe159c69`）以**默认 flag OFF**构建，取代旧的
  `4f8902407` 产物；旧产物归档到
  `artifacts/android/previous-4f8902407/`。构建及验证记录：
  `artifacts/android/final-rebuild.log`、`verification-*.txt` 与
  `artifacts/android/emulator/final-artifact-smoke.log`。
- **最终产物实际运行复验**：真机 HUAWEI EBG-AN00（HarmonyOS 4.2.0 /
  Android 12 API31）安装最终 debug arm64 与 release-test arm64；API 37 /
  16 KB 页 `khor-api37-16k` 模拟器安装最终 debug x86_64、release-test
  x86_64 与 universal release APK。全部启动到机器/会话页，无 FATAL；
  final release-test arm64 还真实打开现有 `powershell.exe` 会话、聚焦终端
  输入（IME 显示）并执行一条无害 echo 收到真实输出（第 35 轮只读附着
  截图 63/63a；第 38 轮交互式输入/输出截图 64）。详见下方验证矩阵。
- **核心应用历史验收**（较早 `4f8902407` 包，代码大多沿用）：模拟器
  API 36/37、真机 debug/release 通过配对与 `host-lab` Direct、会话同步、
  远程终端、SAF 目录/文件/复制进度取消、FileProvider、系统分享、通知
  允许/拒绝、相机权限 guard/预览、百度中文 IME、系统返回/安全区等；
  真机还完成 5m15s 后台存活与真实离线→恢复重连。这些详细项**未在最终
  新哈希上逐项重跑**；最终包已做安装启动/会话/机器页 smoke，release-test
  arm64 另补只读会话/终端附着（截图 63）与 adb 注入终端输入→真实输出
  `KHOR_FINAL_INPUT_OK`（截图 64）。
- **Android 原生网页能力（C1–C4）**：已实现单出口 broker、独立原生
  WebView 插件、loading/failure/retry 与中文错误、系统返回、非 loopback
  与 HTTPS 借网、IME（顶部字段）、跨出口清存储、Activity 重建重绑、
  进程死亡后 borrow 恢复、自动生成下载到 Downloads、JS 对话框/
  same-tab 弹窗、系统文件选择器与真实 multipart 上传、POST 重导航修复。
  全部在 `VITE_KHOR_ANDROID_PAGES=1` 的**实验 debug 包**真机验证；
  默认/最终构建 `singleExitPages`/`pagesHere=false`，Android **不提供
  浏览器入口**，C1–C4 未产品化启用。
- **未达成“完整迁移/真机可用”**：Android 浏览器面未进入最终构建，且有
  Tauri 旧隐藏 WebView 残留、C3a 存储清库取舍、HTTPS 权限/媒体、下载/
  上传边界、多窗口缺失等；旧系统矩阵、真机长时/边界项、生产签名/
  Play/托管 CI 仍未完成。

## 代码与产物

- 分支：`feat/android-app`（未推送）
- 最终功能代码：`9fe159c69`（在 `4f8902407` 的相机权限 guard、分享、
  SAF 进度/取消、R8 扫码修复之上，纳入 C1a–c、C2、C3a–c、C4a–d）
- 文档 HEAD：`15844f3aa`（本页文件更新后以 `git log` 最新为准）
- 工作区：只保留用户原有的未跟踪笔记
  `docs/handoff/history/tauri_调查.txt`

| 产物 | 大小 (bytes) | SHA-256 |
|---|---:|---|
| `khor-android-debug-x86_64.apk` | 303,454,725 | `B38407363A6293B133F30D98874F58FA63A74AA6E6FBB28FF3BB3BFCD3634554` |
| `khor-android-debug-arm64.apk` | 266,050,049 | `D75C137DD6B86DE965D92D259F186FDC04ED315CC00EA028E7914067B1E87ED4` |
| `khor-android-release-test-x86_64.apk` | 203,277,488 | `D4BE29A685F9D9747BCF3C6DDC34132468FAD642F273918D5E510EC172B36C53` |
| `khor-android-release-test-arm64.apk` | 186,008,764 | `7F13CE0EBBBA967D7E7C74425F9AD7FBDDAD4458FAE2FCCE77D5ECF3C3E8B17A` |
| `khor-android-release-test-universal.apk` | 371,000,819 | `F7D0426D9ABDCEDAC4BE69CF3E690617E44C2A2C7FC102B9279B03D374933AC7` |
| `khor-android-release-test-universal.aab` | 169,370,676 | `276B264373E89489A3DE54B4AA6DD6038BD0FB414414717E3F0101E93CC23A67` |

所有产物在 `artifacts/android/`，含 `verification-*.txt` 与 `.sha256`。
全部 `versionCode 2000 / versionName 0.2.0 / minSdk24 / targetSdk37`；每个
APK 通过 `apksigner` v2 与 `zipalign -c -P 16`；universal APK/AAB 确认含
arm64-v8a 与 x86_64 两套 native 库；AAB 用 JDK17 `jarsigner` + 同一 debug
keystore 签名，`META-INF/ANDROIDD.SF/.RSA`，verify exit 0。release-test
全部是 **Android Debug keystore 冒烟签名，不是生产发布包**。

## 最终产物运行验证矩阵

| 产物 | 环境 | 实际验证 |
|---|---|---|
| debug arm64 `D75C137D…` | EBG-AN00 真机 | 安装成功；冷启动 COLD 545ms、pid1787、无 FATAL；会话/机器页正常，更多菜单无浏览器入口；截图 `real-device/60` |
| release-test arm64 `7F13CE0E…` | EBG-AN00 真机 | 覆盖安装成功；冷启动 COLD 227ms、pid4827、flags 无 DEBUGGABLE、无 FATAL；会话页 + 真实点“机器”显示 live 机器列表；第 35 轮真实点现有 `powershell.exe (base)` 会话并只读附着终端显示真实 scrollback；第 38 轮真实点终端内容区→IME 显示→adb 输入 `echo KHOR_FINAL_INPUT_OK`+Enter→真实输出与新提示符（截图 `real-device/61–64`；当前 pid9467）；手机现运行此包 |
| debug x86_64 `B3840736…` | API37/16KB 模拟器 | 安装成功；force-stop 后 COLD 2574ms、pid2003、无 FATAL；约 20s UI 加载完成后机器页 host-lab 8ms Direct；截图 `emulator/26`。第 36 轮同包 CDP 发 `notify_finished`→HOME→通知栏真实点 Khor 通知→同 pid2857 回前台并恢复原机器页（截图 `emulator/29/30`） |
| release-test x86_64 `D4BE29A6…` | API37/16KB 模拟器 | 安装成功；启动 pid5315、KhorPages loaded、无 FATAL；约 22s 后机器页 host-lab 11ms Direct；截图 `emulator/27` |
| universal release APK `F7D0426D…` | API37/16KB 模拟器 | 安装成功；COLD 1242ms、Displayed +1s242ms、pid7146、无 FATAL；约 22s 后机器页 host-lab 5ms Direct；截图 `emulator/28` |
| universal AAB `276B2643…` | bundletool 1.18.3 → API37/16KB 模拟器 | `jar tf` 双 ABI native libs、META-INF/ANDROIDD.*、`jarsigner -verify` exit0。第 37 轮：`build-apks --mode=universal`（debug cert）生成 universal APK 370,956,852 bytes `4866C063…3CCE`，v2+16KB 对齐通过，`adb install -r` Success、COLD 972ms/pid2785、无 DEBUGGABLE、无 FATAL、机器页 host-lab 6ms（截图 `emulator/31`）。第 39 轮：默认 split 模式生成 1,118,040,484 bytes APKs，`install-apks` exit0 安装 4 个 splits（base/en/x86_64/xxhdpi），COLD1171ms/pid3184、无 FATAL、机器页 host-lab 6ms（截图 `emulator/32`） |

更早的详细模拟器/真机验收（终端/SAF/分享/通知/相机预览/相册 QR 等）
属于旧哈希，不能直接当作最终包逐项通过；最终包本轮只覆盖安装启动与
机器/会话页 smoke。

## Android 浏览器 C1–C4（实验 flag debug 真机证据）

> 以下能力均只在 `VITE_KHOR_ANDROID_PAGES=1` 的实验 debug 包验证，最终
> 默认包不开放 Android 浏览器；详见
> `ANDROID-NATIVE-PAGES-PLAN.md`、`ANDROID-ROADMAP.md` 与
> `artifacts/android/real-device/` 日志。

- C1：单出口 broker、旧出口失效、tab 重定向、单 borrow、host-lab↔本机
  切换（截图 34–36）。
- C2：原生 WebView 独立覆盖层、open/show/move/hide/close、direct 与
  borrowed proxy、页面标题/URL/历史前进后退、loading/failure/failed 状态
  与 retry 恢复、关闭/重开跨代单调 ID、系统返回历史消费、非 loopback
  LAN 与 `https://example.com/` 经 host-lab、原生 IME 顶部字段输入、
  中文失败文案与隐藏 Chromium 错误页（截图 37–50）。
- C3：实测跨出口 cookie/localStorage 泄漏并实现清库+主应用 prefs 延迟
  恢复（`khor.page.borrows` 持久化旧 borrow、启动 drop、hop 探测等待）
  （C3a–C3c，日志 + 51）；Activity 重建重绑（50）；进程死亡恢复（51）；
  `page_state` 在失败/恢复时正确。
- C4：下载附件经 activeProxy → MediaStore Downloads（17B
  `khor-download.txt`，54 截图）；JS alert/confirm 默认对话框；target=
  _blank/window.open 合并同 tab；Android 文件选择器选择 14B 文本并
  FileReader 读取；真实 multipart 表单 POST 经 proxy 上传（server 收到
  len203 hasMarker true）并修复重开 GET 覆盖 POST（59）；各步证据 52–59。

## 最终审计

| 检查 | 结果 |
|---|---|
| 6 个最终产物哈希与 `artifacts/android/README.md` / `.sha256` | 第 32 轮生成后逐项比对一致 |
| 5 个 APK `apksigner verify` / `zipalign -c -P 16 4` | 全部通过 |
| AAB `jarsigner -verify` / META-INF/ANDROIDD.* / 双 ABI native libs | exit0 / 存在 / 存在；第 37 轮 bundletool universal APK 与第 39 轮 device-specific splits 均实际安装启动成功（见矩阵） |
| `tsc --noEmit`、`check-page-exit.mjs`、`check-page-retention.mjs`（10/10） | 2026-12-16 最终复跑全部通过（`artifacts/android/final-checks.log`） |
| `node scripts/check-mobile.mjs --static-only` | 2026-12-16 最终复跑通过：source contracts passed（同上日志） |
| 旧最终产物归档 `previous-4f8902407/` | 17 个文件保留 |
| 模拟器 | API37/16KB 已停止；`adb devices` 只剩真机 |
| 真机现态 | 最终 release-test arm64，第 36 轮重装恢复后 pid9467、MainActivity 前台（COLD 230ms、无 DEBUGGABLE）；ADB 安装监控 ON、font_scale 1.0；测试截图/ui.xml 清理 |
| 用户原有未跟踪笔记 | 保留、未提交、未删除 |

## 仍未完成 / 阻塞

1. **Android 浏览器 C1–C4 未进入正式构建**：最终默认 `pagesHere=false`，
   不提供浏览器入口。当前缺口：Tauri 在 Activity 重建后保留旧隐藏主
   WebView（框架级泄漏，本插件未修）；C3a 清库方案会登出同进程其他
   WebView、主 prefs 恢复非事务（~850ms 窗口）、同出口关最后页再开也清、
   IndexedDB/SW/HTTP cache 未独立断言；HTTPS 权限/geolocation/相机
   麦克风未测；下载仅 HTTP LAN 短 text/plain（HTTPS/重定向/大文件/失败
   取消/通知/打开/非 ASCII/API<29/blob URL 未测；跨 hop cookie 修复未
   设备验证）；上传仅单文件 text/plain（多选/MIME/图库/云盘/相机
   capture/persistable URI/HTTPS/多文件未测）；`window.open` 合并同 tab
   非多窗口；WebRTC/QUIC/WS 泄漏、多 tab 同出口共享语义、其他未声明
   config change/Activity 销毁清理、孤儿 borrow hint 等未覆盖。
2. **真实 arm64 设备长时/边界**：实体摄像头对真实二维码实时扫描（相册
   QR 解码通过）、锁屏恢复、30 分钟后台、长断网/网络漫游、横屏下终端
   重载/状态保持、后台传输、SAF in-app 进度 UI/拒绝通知权限时的取消/
   低磁盘失败路径；最终新哈希未逐项重跑这些旧用例。通知点击：第 36 轮在
   API37/16KB 模拟器最终 debug x64 上验证“已有任务通知显示→真实点击→
   回前台并恢复原屏幕”；真机最终 debug arm64 的 `dumpsys notification`
   确认记录创建（title/body/importance3）但 HarmonyOS 通知栏中未定位到
   卡片、未点击；真机通知栏可见性/点击、deep-link 到特定会话、进程被杀
   后的通知冷启动仍未验证。
3. **旧系统/旧 WebView**：API29 stock WebView 74 只显示“需要更新
   Android System WebView”提示页（Tailwind 4 CSS 不支持）；API24 镜像
   启动失败；实际基线更接近 Android 12+。
4. **正式分发**：无生产 keystore/正式 release 签名、无 Play/GitHub
   Release 上传；`.github/workflows/android.yml` 未在托管 runner 实际
   运行；AAB 已通过官方 bundletool 1.18.3 的 universal APK（第 37 轮）
   与 device-specific split APK（第 39 轮，install-apks 4 splits）生成+
   模拟器安装运行；但 **Google Play 分发/Play 签名上传、真机 HarmonyOS
   split 安装与生产签名仍未验证**；release-test 均为 debug cert。
5. **其他**：手机本地 Khor Agent/MCP worker 当前禁用；`cargo test`/
   Windows 宿主回归未跑通（MSVC 链接器/环境错误），Android 目标构建与
   模拟器/真机执行是主要验证依据。

## 证据索引

- [ANDROID.md](ANDROID.md)：构建入口、已知限制、历史完整验证记录
- [ANDROID-EMULATOR.md](ANDROID-EMULATOR.md)：模拟器环境/逐场景/第 33 轮最终复验
- [ANDROID-REAL-DEVICE.md](ANDROID-REAL-DEVICE.md)：真机多轮记录 + 最终构建 smoke
- [ANDROID-NATIVE-PAGES-PLAN.md](ANDROID-NATIVE-PAGES-PLAN.md)：C1–C4 实施进展与边界
- [ANDROID-ROADMAP.md](ANDROID-ROADMAP.md)：阶段进展与发布状态
- [ANDROID-NEXT.md](ANDROID-NEXT.md)：更早的下一阶段计划（部分已被 C1–C4 取代）
- `artifacts/android/final-rebuild.log`、`artifacts/android/README.md`
- `artifacts/android/emulator/final-artifact-smoke.log`、`26–28` 截图
- `artifacts/android/emulator/final-notification-click.log`、`29–30` 截图
- `artifacts/android/emulator/final-aab-bundletool-smoke.log`、`31` 截图、
  `artifacts/android/verification-aab-bundletool.txt`
- `artifacts/android/emulator/final-aab-split-smoke.log`、`32` 截图、
  `artifacts/android/verification-aab-splits.txt`
- `artifacts/android/real-device/60–62` 截图、`c2-*`/`c3-*`/`c4-*` 日志与 28–59 截图
- `artifacts/android/real-device/63–63a` 截图、`final-release-session-smoke.log`
- `artifacts/android/real-device/64` 截图、`final-release-terminal-input.log`
- `artifacts/android/previous-4f8902407/`（旧最终产物与验证文件）

## 第 40 轮最终交付审计（2026-12-16）

- 分支 `feat/android-app`（未推送），功能代码 `9fe159c69`；最终 6 个产物
  逐一复核 SHA-256/大小，与 `artifacts/android/README.md` 及 `.sha256`
  sidecar **全部一致**；构建基线/旧产物归档/运行验证矩阵见本文上方；
  完整审计记录：`artifacts/android/final-delivery-audit.log`。
- 最终证据计数：`emulator/26–32` 共 7 张最终截图；`real-device/60–64`
  共 6 张最终截图（含 63a）；日志含 `final-artifact-smoke.log`、
  `final-notification-click.log`、`final-aab-bundletool-smoke.log`、
  `final-aab-split-smoke.log`、`final-release-session-smoke.log`、
  `final-release-terminal-input.log`、`final-rebuild.log`、
  `verification-aab-bundletool.txt`、`verification-aab-splits.txt`、
  `final-checks.log`。
- 最后一轮静态复跑（代码未变）：`check-mobile.mjs --static-only` 通过、
  `tsc --noEmit` exit0、`check-page-exit` 全部通过、
  `check-page-retention` 10/10 通过。
- 当前环境：`adb devices` 仅真机 EBG-AN00；真机 pid `9467` 前台
  final release-test arm64、ADB 监控 ON、font_scale 1.0；模拟器已停止、
  无残留 qemu/emulator、无 adb forwards、8765 无监听；手机临时截图/
  ui.xml 已清理；仓库仅保留用户原有未跟踪笔记。
- **审计结论**：交付物与证据齐全，核心应用最终默认包在真机与
  API37/16KB 模拟器实际安装/运行并通过相应 smoke；但上方“仍未完成/
  阻塞”各项真实存在，**“完整迁移/真机可用”目标未完成**，保持 active，
  不作 completed 声明。

## GitHub PR #51 与 CI 修复记录（2026-12-16）

- 分支 `feat/android-app` 已推送至 fork `GongZhengxin/khor`；向上游
  `colehank/khor:main` 创建 Draft PR <https://github.com/colehank/khor/pull/51>
  （145 files，基于 `93fa599a3`，PR 上最终提交见 GitHub）。
- 第一次运行 checks 后修复的真实失败项：
  - `scripts`（pre-commit）：`apps/gui/native-pages/src/lib.rs`、`apps/gui/src-tauri/src/lib.rs`
    未通过 first-party rustfmt → 用仓库固定 rustfmt 1.9.0-stable 格式化。
  - `windows-agent-process`：`crates/node/tests/windows-process-harness/Cargo.lock`
    未含新工作区依赖 `khor-fslock`，`cargo --locked` 拒绝更新锁文件 →
    在 harness 锁文件补入 `khor-fslock` 包及 `khor-runtime` 依赖（本地
    `cargo metadata --locked` 可解析，Windows 实跑因本地 TEMP 写入权限
    受限未完成；CI Windows runner 通过）。
  - `gui`（test:unit）：`src/main.tsx` 旧 WebView 提示页内联样式含 px
    字面量，设计系统 px gate 失败 → 改为 React 数值 fallback（旧 WebView
    不依赖现代 CSS tokens），`check-px`/`check-type`/tsc 本地通过。
  - `gui`（interaction groups）：`page-retention-ui`、`browser-yield`
    的 `@/api` stub 缺少 `BrowserPane` 新增传递依赖 `fetchTabs`/`goTab`
    → 补齐 stub 导出；`native-events`/`native-helpers` 的 Tauri 2.11
    快照/哈希合同与升级后的 `@tauri-apps/api 2.12.5` + `tauri 2.12.7`
    不一致 → 更新 `scripts/fixtures/native-events/tauri-2.12.7` 快照、
    runtime 版本/哈希断言、gate 指纹与 `check-rust-format.py` 第三方清单；
    刷新 README。相关 gate 在最新运行中通过。
  - `gui`（gates）：新增 `npm run page-exit` 未登记在
    `docs/design-system/guidelines/50-gates.md` → 补充该门说明；
    `check-gates.mjs` 本地通过。
  - `debug APK (arm64/x86_64)`：Gradle `rustBuild*` 调 `cargo tauri
    android android-studio-script`，CI 仅装 npm CLI 导致 `no such command:
    tauri` → workflow 增加 `cargo install tauri-cli --version 2.12.4 --locked`；
    随后 Maven Central 对 Kotlin 2.3.21 解析返回 HTTP 429 → workflow 设为
    单 ABI 串行（`max-parallel: 1`）并对仅 429/Too Many Requests 的失败
    最多重试 4 次（30/60/90 秒退避），真实编译/配置错误仍立即失败；
    持续 429 的 runner 仍失败后，在 hosted runner 中配置 Google 官方
    Maven Central 镜像（`~/.gradle/init.d` 与 `buildSrc/settings.gradle.kts`）
    优先解析 Maven Central 产物，保留 Google/Gradle Plugin Portal/Maven
    Central 回退，重试仅作额外保护。
  - `developer-lab`：`office-preview-webkit-1280` 的 WebKit UI 超时为
    一次非确定性失败；下一次运行通过（该分支未改 office 预览/WebKit）。
  - `ios-terminal-keyboard`：一次 `Wrong UIKit keyboard state: True` 为
    iOS 模拟器键盘状态时序失败；未见该分支修改相关原生路径，等待重跑。
  - 最终确认以 GitHub PR #51 最新提交的 checks 为准。
