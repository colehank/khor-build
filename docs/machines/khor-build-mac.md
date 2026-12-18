# khor-build-mac

M4真实编译、测试与产物回传闭环已通过；CPU/RSS为监测式软限制。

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
| 内存上限 | 14 GiB（RSS 汇总软限制） |
| Cargo jobs / 测试线程 | 6 / 4 |
| 重型并发 | 1 |
| 构建目录 | `/Users/Shared/KhorBuild/work` |
| 执行机制 | sampled soft CPU/RSS guard; nice10 |

用户确认这是专用 Actions 机器，已授权使用全部 10 核，并将 RSS 汇总软上限由 6 提升到 14 GiB。一次只运行一个重型任务，编译与模拟器串行。RSS 会重复计入共享页，14 GiB 不是精确的物理内存分配或预留。没有启用动态扩容。[资源机制与指标定义](../resource-policy.md)。

## Native check expansion, 2026-12-18

Native Mac routing is being validated for `mac-icon`, `mac-updates` and the macOS session-execution contracts. An actual supervised WKWebView navigation passed at the original 6 GiB sampled RSS ceiling. CoreSimulator cold startup crossed that ceiling (about 6.4 GiB RSS sum, which repeats shared pages); the guard stopped it. The owner subsequently approved the dedicated-host 10 CPU / 14 GiB budget above; simulator acceptance under that budget is being verified.

`KHOR_NATIVE_MACOS_RUNNER` selects the native checks. `KHOR_UI_MACOS_RUNNER` independently selects iOS native UI and terminal-keyboard checks and remains unset until the approved budget supports actual simulator acceptance. Empty selectors retain hosted `macos-26`. One Mac runner still executes one job at a time.
