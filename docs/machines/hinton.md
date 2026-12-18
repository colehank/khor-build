# hinton

CPU/内存硬限制、低CPU权重和T1软预算守护已部署；真实Actions编译、测试和产物上传通过。

[构建记录](https://github.com/colehank/khor-build/actions/runs/50296619369)（该轮三台Linux成功，Windows检出失败；Windows已在后续轮次通过）。

| 硬件 | 观测 |
| --- | --- |
| 采样时间 | 2026-12-17T19:09:21.845732+00:00 |
| 处理器 | Intel(R) Xeon(R) Platinum 8272CL CPU @ 2.60GHz |
| 物理核 / 逻辑 CPU | 52 / 104 |
| 系统可见内存 | 187.5 GiB |
| 系统 | Ubuntu 20.04.3 LTS |

| 构建约束 | 当前值 |
| --- | --- |
| CPU时间等价上限 | 8 |
| 内存上限 | 24 GiB |
| Cargo jobs / 测试线程 | 6 / 4 |
| 重型并发 | 1 |
| 构建目录 | `/nfs/t1/userhome/zzl-zgh/khor-build/work/hinton` |
| 执行机制 | cgroup-v1 hard CPU/RAM including page cache; swap separate |

空闲时可使用既定CPU上限，竞争时低优先级让步。没有启用超出卡片上限的动态扩容。[资源机制与指标定义](../resource-policy.md)。
