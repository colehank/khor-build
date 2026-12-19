# khor-build-mac

M4真实编译、测试与产物回传闭环已通过；CPU/内核 physical footprint 为监测式软限制。

| 硬件 | 观测 |
| --- | --- |
| 采样时间 | 2026-12-17T19:09:29.949117+00:00 |
| 处理器 | Apple M4 |
| 物理核 / 逻辑 CPU | 10 / 10 |
| 系统可见内存 | 16.0 GiB |
| 系统 | macOS 26.5.1 |

| 构建约束 | 当前值 |
| --- | --- |
| CPU时间等价上限 | 10 |
| 内存上限 | 14 GiB（physical footprint 汇总软限制） |
| Cargo jobs / 测试线程 | 6 / 4 |
| 重型并发 | 1 |
| 构建目录 | `/Users/Shared/KhorBuild/work` |
| 执行机制 | sampled soft CPU/physical-footprint guard; critical host pressure; normal priority |

用户确认这是专用 Actions 机器，已授权使用全部 10 核，并将内存软上限由 6 提升到 14 GiB。一次只运行一个重型任务，编译与模拟器串行。RSS 因模拟器共享映射重复计数只作诊断；约束改用内核 physical footprint 汇总，并监测系统内存压力。14 GiB 仍不是硬隔离或精确的物理内存预留。没有启用动态扩容。[资源机制与指标定义](../resource-policy.md)。

## Native check coverage, 2026-12-19

Actual Actions jobs passed for `mac-icon`, `mac-updates`, macOS session-execution contracts, `ios-native-ui` and `ios-terminal-keyboard` on `khor-fleet-mac`. [Complete execution evidence](https://github.com/colehank/khor-build/actions/runs/50438701061) includes the real simulator clipboard checks. These are automated checks; visual acceptance still requires a person.

An actual supervised WKWebView navigation passed at the original 6 GiB sampled RSS ceiling. CoreSimulator cold startup crossed that ceiling (about 6.4 GiB RSS sum, which repeats shared pages); the guard stopped it. The owner subsequently approved the dedicated-host 10 CPU / 14 GiB budget above. RSS still crossed 14 GiB because of shared mappings, so enforcement now uses kernel physical footprints plus host pressure. Actual CoreSimulator cold boot, bootstatus, screenshot, shutdown and deletion then passed: peak RSS was 23,732,060,160 bytes while peak physical-footprint sum was 4,035,597,264 bytes. The installed Apple SDK ABI was verified with a compiled C probe; native WKWebView navigation passed too.

`KHOR_NATIVE_MACOS_RUNNER` selects the native checks. `KHOR_UI_MACOS_RUNNER` independently selects iOS native UI and terminal-keyboard checks and now routes both checks to this worker after the actual five-job acceptance. Empty selectors retain hosted `macos-26`. One Mac runner still executes one job at a time.

The OS build account remains disabled for login. Job terminals receive `SHELL=/bin/zsh` and the preseeded Python 3.13 baseline. The runner uses direct egress; the optional Turing-to-Mac iroh reverse proxy is disabled by default after connection drops during action preparation. It can only be re-enabled through an administrator-owned `/etc/khor-build/mac-egress-enabled` flag on Turing.

Additional immutable official action code is cached read-only under `tools/action-cache`: setup-node `949feb2413d6458794dcd2491c4babbbce0c15c1`, download-artifact `9000827ccba6bdab643e8b6fd33ac0654aef8333`, rust-cache `d1527c8f67ef9af357290475d4af4b0fab8f12e0`, and rust-toolchain `79536f047a033aa558f358128a1e991ee36b3583`. Their official codeload archives were retained and verified before atomic cache installation; bundled SHA256 is `e492be53b6ed7569c82739ae7c2cfcc7ae5af3659f2353fc1bf0191df6ef6e75`. No action implementation was edited.

As a dedicated Actions host, the M4 uses normal process priority and an Interactive launchd process class. The shared Linux and friend-owned Windows scheduling priorities are unchanged.

Playwright browser downloads use `https://npmmirror.com/mirrors/playwright`. The first private iOS UI run spent over ten minutes waiting for the upstream Chromium archive and reached its 30-minute job timeout before UI assertions began. Browser caches remain inside the build account's home; this setting does not alter browser versions or test expectations.

The cache-space sampler tolerates files disappearing during `du` only when every diagnostic is a missing descendant of a still-existing cache root and the reported allocation is valid. Permission errors, mixed failures and an over-budget total remain failures. This avoids terminating healthy Rust builds while temporary files are removed.

Self-hosted Rust builds retain their supervised persistent cache instead of restoring and re-uploading the hosted Rust cache. Keyboard validation downloads `developer-lab-runtime` without review screenshots; the full `developer-lab-review` artifact is still retained for review. Artifact SHA verification and native clipboard/duplicate-input assertions remain enabled.
