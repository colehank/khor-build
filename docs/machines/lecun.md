# lecun

CPU/内存硬限制、低CPU权重和T1软预算守护已部署；真实Actions构建验证待完成。

| 硬件 | 观测 |
| --- | --- |
| 采样时间 | 2026-12-17T18:59:34.706623+00:00 |
| 处理器 | Intel(R) Xeon(R) CPU E5-2678 v3 @ 2.50GHz |
| 物理核 / 逻辑 CPU | 24 / 48 |
| 系统可见内存 | 125.8 GiB |
| 系统 | Ubuntu 20.04.5 LTS |

| 构建约束 | 当前值 |
| --- | --- |
| CPU时间等价上限 | 4 |
| 内存上限 | 12 GiB |
| Cargo jobs / 测试线程 | 3 / 2 |
| 重型并发 | 1 |
| 构建目录 | `/nfs/t1/userhome/zzl-zgh/khor-build/work/lecun` |
| 执行机制 | cgroup-v1 hard CPU/RAM including page cache; swap separate |

空闲时可使用既定CPU上限，竞争时低优先级让步。没有启用超出卡片上限的动态扩容。[资源机制与指标定义](../resource-policy.md)。
