# RC43 ACP 独立验收入口

2026-12-13。A 线基线 `48b46374e`。本页是操作步骤和通过条件，不是实机通过记录。

## 运行位置与隔离

开发机保持 source-only。Rust、生产 GUI 和平台矩阵在构建机／私有 `khor-build` 执行；已有 `session-import-environment` 保留真实 Rust bridge 和生产前端，不替换 API。新增 `faults` profile 与已有五种环境一起运行。

真实厂商测试使用独立 OS 测试用户和获授权的可丢弃测试账号，分别运行 Codex、Claude 和第三方 ACP。macOS 的 Keychain 不随 HOME 搬迁，单独设置 HOME 不能证明账号隔离。Windows 用独立测试登录、用户 PATH 和 APPDATA；Linux 同样用独立测试用户。不要复制日常账户的凭据、历史或 shell 配置。测试目录、证据和 Khor store 必须独立，证据留在私有机器，不上传真实消息、凭据或个人路径。

先记录候选 SHA、源码树、安装包摘要、实际安装版本、操作系统、厂商和适配器版本、完整启动 argv、本地历史路径。每个厂商创建不同的随机上下文标记和两个精确消息，在原厂宿主生成会话，记录完整 native ID 和绝对目录。退出原宿主须确认实际进程／writer 已退出；关闭窗口可能仍在后台运行。

## 独立 ACP 协议脚本

`apps/gui/scripts/check-acp-independent.mjs` 用绝对程序路径和原始参数数组直接启动 stdio ACP。它不安装程序，不调用 authenticate、新建或 fork；遇到交互请求明确失败。其环境只含测试 HOME、显式 PATH、平台运行必需变量及可选 `vendorEnv` 中的测试 CODEX_HOME／CLAUDE_CONFIG_DIR／DSH_HOME，不继承操作者 API Key 或代理。

在专用测试 OS 用户下建立私有 manifest。下面的值均须替换为实际测试环境；`isolatedOsTestAccount` 是操作者声明，脚本不能核验 OS 用户的身份归属。程序必须可直接执行；Windows `.cmd` 请改填实际 `.exe`／Node 解释器与脚本参数，脚本不会启用 shell 二次解析。

```json
{
  "isolatedOsTestAccount": true,
  "home": "/Users/khor-acp-test",
  "cwd": "/Users/khor-acp-test/disposable/项目 with spaces",
  "command": "/absolute/test-account/bin/third-party-agent",
  "args": ["--acp"],
  "path": "/absolute/test-account/bin:/usr/bin:/bin",
  "evidence": "/Users/khor-acp-test/evidence/rc43/provider-run-01",
  "nativeId": "complete-native-id",
  "expectedHistory": "random-context-marker",
  "ownerReleased": false,
  "prompt": "What was the unique identifier I asked you to remember?",
  "expectedReply": "random-context-marker"
}
```

从候选 `apps/gui` 目录运行，不要求构建前端：

```sh
node scripts/check-acp-independent.mjs /private/test-manifest.json inspect
node scripts/check-acp-independent.mjs /private/test-manifest.json preview
```

`inspect` 只握手、分页列举并核对完整 ID／目录。`preview` 另外要求握手明确声明 `_meta.sessionRead.supported`，调用 `_session/read` 并核对精确历史标记。无只读能力会失败，不能用 load／resume 代替。能力文件保存认证方法的 ID 和名称，广告登录方法本身不代表未登录。认证被拒的返回码及具体失败留在私有 result 中。

原宿主完全退出、人工记录已释放，并确认该次模型调用在授权范围内后，将 manifest 的 `ownerReleased` 改为 `true`，才运行：

```sh
node scripts/check-acp-independent.mjs /private/test-manifest.json continue
```

脚本按广告能力使用 resume 或 load，始终传原始 ID；显式返回另一 ID 时拒绝。后续 prompt 不能含历史标记，回答必须命中 `expectedReply`。不支持恢复、认证被拒、进程退出、交互请求或超时均失败，不回退 new。`ownerReleased` 只是操作前提，不是已验证的跨应用独占协议；此脚本不能在外部宿主仍运行时执行。

每个阶段保存 `*-capabilities.json`、`*-methods.json`、`*-result.json`、`*-stderr.txt`。文件保存在 manifest 的证据目录，默认权限为目录 0700、文件 0600；Windows ACL 由测试用户环境管理。重复运行同一阶段会覆盖同名文件，需为独立尝试配置新的 evidence 目录。脚本不保存原始消息回放；stderr 仍可能含厂商账号信息，保持私有。

这是直接 ACP 证据，不能计作 Khor GUI 导入、权限栅栏或原厂桌面验收。第三方实现至少实际执行一套独立实现；模拟的 `unlisted-tool` 不满足 P1-03。

## Khor GUI 真实原会话验收

对同一个外部原厂会话，依次完成以下步骤，完整保留 native ID 对照和截图／录屏：

1. 原宿主仍运行时刷新发现。未知或运行中只读；预览不能发 new／load／resume／prompt，不产生正式行或改变源历史。Khor 自身终端／GUI 已有会话应显示已存在，不能误报外部占用或重复导入。
2. 原宿主完全退出后刷新。核对来源机器、注册 ID、完整 native ID、绝对目录与精确消息。勾选仍不持久化；确认后才加入，重复确认只产生同一行。
3. 重启 Khor，从保存的正式行读到相同内容。明确执行继续原会话，确认可编辑且后台恢复使用原始 ID。首次继续失败必须保留历史、选中来源和未发送草稿，不能暗中新建。
4. 发送不含旧标记的新问题，回答应引用旧上下文；从厂商源记录核对同一个 native ID 增加这轮消息，GUI 不重复旧消息。再次重启复读，记录新增精确消息和总行数。
5. 分别拒绝认证、在恢复响应前中断进程、制造另一宿主占用及重试。另一宿主保持工作，不收到 Khor 的停止／接管请求；失败显示明确状态，解除原因后的显式重试继续同一原始 ID。

仅 `load/resume` 能力、未归档、进程扫描不在，都不足以产生可信 Ended。已有正向结束入口仍为 `LiveKind::observed_execution_ended` → `recovery_attempt::observed_alias_ended`；任意明确未结束／未知的别名或 cleanup barrier 仍能阻止恢复。不能给测试手工写入 ended／Journal 或将只读通过记作继续成功。

RC43 为两个当前精确审计启动项增加外部宿主证据：`npx -y @agentclientprotocol/codex-acp@2.13.0` 与 `npx -y @agentclientprotocol/claude-agent-acp@0.115.0`，且必须使用对应内置注册 ID。实时成功 list 才能使用已审计的默认排除归档语义；旧 pin、自定义 ID、参数变体和仅本地历史不继承此事实。

必须在原宿主仍占用时先刷新一次，退出后再刷新。Codex 要求曾观察同一完整 ID 的真实 writer 锁持有，随后在同一协调文件的共享锁保护下确认释放；从未看到持锁、只剩协调锁、协调锁忙或目录身份变化均不能产生资格。Claude 要求当前格式的 `kind=interactive`／`entrypoint=sdk-cli` 注册、同 ID 单一注册、匹配原厂进程名／启动时间／目录；先捕获 OS birth+PGID，再核对进程表和相同 birth，避免 PID 复用借用旧进程信息。只有进程为自身组长，原 leader 与完整组确切退出、原注册删除且没有新注册时才结束。ACP 子进程不是组长时保持未知，不为通过测试放宽。

这些本地证据存于现有来源快照，不能独自授予执行权。每次发现、导入确认、恢复和最终 Journal 预留前重新核对当前注册／原厂证据；失败、过期、元数据损坏、home／workspace／注册目录／协调文件身份变化、新宿主出现或多注册均保留只读。预览与未明确导入的旧观察记录不自动升级。Windows 尚无本轮要求的等价精确身份实现，外部原会话保持只读。

Claude 的非合作外部宿主没有可供 Khor 持有的跨应用原子写入锁。严格观察到退出、用户明确选择导入和最后一刻重验，可避免接管已知活跃者；无法承诺另一个非合作宿主恰在最后检查之后重新启动时的原子互斥。该限制必须单列。Khor 自身仍使用 Journal／epoch／来源栅栏，绝不停止外部任务，恢复拒绝绝不回退新建。

## 模拟回归与边界

已有入口的同源构建继续执行，不在本机编译：

```sh
cargo test --locked -p khor-acp --test session_catalog
cargo test --locked -p khor-node --lib recovery_attempt::tests -- --test-threads=1
cargo test --locked -p khor-node --lib session_import -- --test-threads=1
```

在已构建 GUI 与 debug `bridge`／`khor` 的 `apps/gui` 目录：

```sh
npm run session-import-environment
IMPORT_ENGINE=webkit npm run session-import-environment
```

Windows 用相应 PowerShell 环境变量语法。Chromium 覆盖 macOS／Windows／Linux；WebKit 覆盖可用 Linux 环境。私有矩阵记录候选 SHA、工具链、浏览器版本和实际运行用例数，不能把语法检查记成执行通过。

新增 Rust 用例在真实 stdio 子进程上覆盖 load／resume 的认证拒绝、普通拒绝、断开与随后成功重试；所有恢复和 prompt 核对完整原始 ID，任何 new 都失败。GUI `faults` profile 覆盖 list 认证拒绝／断开、observe 认证拒绝／断开、选择保留、同源预览争用、解除故障重试、重启和去重；fixture 广告认证方法，但正常只读表面不能产生登录／原始消息导出噪声。预览争用测试不是跨宿主写入权测试，后者由真实恢复栅栏回归和实机项承担。

本轮 A 在 source-only 开发机仅运行 JavaScript 语法、Rust 格式、diff 检查及独立 runner 的合成 stdio 轻量验证。新增 Rust／真实 GUI 矩阵、真实账户与安装版验证尚待主线执行。
