# Khor

> 坛城（Kyil-khor），意为连接。

p2p 组成用户自己的设备网络：在任意设备同步信息、发起任务、监控状态。
当前聚焦设备上的智能体任务（Claude Code、Codex 等）的交互。

- [SHIP.md](SHIP.md)：开发期怎么打包到 Mac / iPhone / 集群五台，每步的验法和坑

## 三条地基

- **一张网，无中心。** 每台机器既是客户端也是服务器。配对任意一台即入网，
  设备信息全网自动同步。数据只在设备间流动，中继只转发不存内容
  （现状见 NET.md「中继」，去处见 CONNECT.md）。
- **Session 是一等原语。** shell、智能体 TUI、对话、文件传输——
  同一个列表、同一套身份、状态词、事件流（形式参考 WeChat）。
  统一的是呈现与协议，不是实现：对话是 CRDT（离线可写）、终端是活进程、
  传输是有终点的任务，硬统一实现会毁掉第一个。
- **CLI 与 GUI 等价。** 同一个 Rust 后端，app 能做的 CLI 都能做。

## 核心功能

- 监控：机器状态（CPU/GPU/内存/磁盘）、session 状态
  （六词：忙碌/待批/完成/中断/失败/空闲，全网全端一词）
- 发起：在任意设备开 session、传文件、借网访问
- 会话式操控：khor 主对话中给智能体派任务、发文件，或用 `/命令` 调用公开 CLI 能力；
  命令、设备、session 和路径都有补全，执行结果同步为记录（见 [CONSOLE.md](CONSOLE.md)）
- 入网：配对一台 = 同步全网
- 网页脸：任一台机器出一张网页，手机或别人的电脑打开即达整个网
  （`khor web` 发链接；**无中心版的 remote control**——没有枢纽，
  你连的就是你自己那台机器）
- Khor 智能体：基于 Pi 的主对话已接入；本机／远程智能体的 A2A HTTP 与 ACP 委派见 [A2A.md](A2A.md)

## 实现

Rust 后端 + Tauri v2 前端，一套代码五端：macOS、Linux、Windows、iOS、Android
（iOS 起得来了，现状见 [IOS.md](IOS.md)）。
网页脸是同一份前端：vite 产物编进那一个二进制（`crates/web`），
落地的机器上仍然什么都不用装——浏览器每台设备本来就有。
UI 用 shadcn/ui，参考 Apple。没有技术壁垒，体验就是壁垒。

## 规范

工程约定与格式入口统一见 [ENGINEERING](code-quality/ENGINEERING.md)。

- 最小字节，文档、代码、注释一体适用：省读者的时间，不是字符数。
- 一个事实一个出处；抄第二遍的那份必漂移。
- 注释英文，只写代码说不出的：为什么不、不变量、坑。做什么由代码说。

## 文档

本页是导航，细节各归其所：

| 文档 | 内容 |
|---|---|
| [运行架构与迁移规划](architecture/runtime.md) | 设计提案。节点、会话宿主、Web、GUI 和 CLI 的职责，性能预算与分阶段兼容迁移 |
| [SESSION.md](SESSION.md) | session 原语：五问、六词映射、开放 kind、离线语义 |
| [NET.md](NET.md) | 网（现状）：身份、配对、中继三档、同步什么与冲突规则 |
| [CONNECT.md](CONNECT.md) | 连接模型（去处）：只凭钥匙连上所有设备——根钥匙、签名位置记录、路径、中继平面、分期 |
| [UX.md](UX.md) | 界面判据：姿势、状态呈现、语料库、设置纪律 |
| [WORKSPACE.md](WORKSPACE.md) | 工作区：人立的 (机器,目录)、行的四个角、同步表、`khor ws` |
| [HOOKS.md](HOOKS.md) | 进程接入：钩子怎么交状态词、Claude Code 怎么挂 |
| [CONSOLE.md](CONSOLE.md) | khor 频道、共享命令执行器、回执与后续智能体入口 |
| [PI-TOOLS.md](PI-TOOLS.md) | pi 官方接口核对与工具适配约束 |
| [AGENT.md](AGENT.md) | Khor 智能体：Pi 接入、执行位置、账户、审批和恢复 |
| [A2A.md](A2A.md) | 智能体协作：原生 A2A HTTP、ACP 委派、任务与 session 边界 |
| [IOS.md](IOS.md) | iOS：怎么构建、在模拟器里跑；手机上哪些事只有桌面能做、今天怎样；下一步 |
| [NEWAPI.md](NEWAPI.md) | new-api 两个端点的形状：字段、哨兵、上限——**一份会过期的快照** |
