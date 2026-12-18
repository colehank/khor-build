# khor-build-win

新专用非管理员账户KhorBuildWorker已注册；完整用户配置固定E盘，内核CPU/内存/后代继承/禁止逃逸验证已通过，真实Actions编译、测试及产物上传已通过。

[Windows构建记录](https://github.com/colehank/khor-build/actions/runs/50298442895)。

| 硬件 | 观测 |
| --- | --- |
| 采样时间 | 2026-12-17T19:21:32.4984360Z |
| 处理器 | Intel(R) Core(TM) i7-14700KF |
| 物理核 / 逻辑 CPU | 20 / 28 |
| 系统可见内存 | 127.8 GiB |
| 系统 | 10.0.26200 |

| 构建约束 | 当前值 |
| --- | --- |
| CPU时间等价上限 | 6 |
| 内存上限 | 16 GiB |
| Cargo jobs / 测试线程 | 4 / 2 |
| 重型并发 | 1 |
| 构建目录 | `E:\KhorBuild\volume\work` |
| 执行机制 | Windows Job Object hard CPU/private-commit; below-normal priority |

空闲时可使用既定CPU上限，竞争时低优先级让步。没有启用超出卡片上限的动态扩容。[资源机制与指标定义](../resource-policy.md)。
