# RC43 前端：源码边界与安装验收

B 线基线 `48b46374e`；本机 source-only。以下自动化入口已准备，浏览器、原生构建和物理设备结果由整合主线填写。不得把确定调度检查或模拟器结果计为安装版通过。

## 本批结构与回归

- `use-shell-readings.ts` 独占列表读取状态、轮询队列、前后台心跳及手动刷新；App 保留路由、完成通知策略和展示。切换排序、上锁、卸载撤销刷新所有权，旧错误不污染新诊断；设备回执也按请求顺序接收。最新焦点策略通过提交后的 ref 读取，焦点切换不额外请求列表。刷新命令保持稳定，开始时读取已提交的 active／locked／arrangeBy：较早 mutation 的 then 延迟发起时，锁后／卸载后不再启动 sync，换序后使用当前排序。设备轮询仅在机器页进入／离开时改变节奏；切换其他页不重复读取设备。
- `ShellNavigation`／`use-shell-navigation` 独占整组批准、异步意图及卸载；设置编辑器仍决定能否离开。文件查工作区前取得意图，迟到结果不能盖过后来打开的设置或其他文件；取消仍保留页面与草稿。完整 App 的两处真实命令体另做受控回执检查。
- 更新准备仅允许同一 nonce 的失败释放窗口状态。旧准备结束后迟到的失败不能解除新准备；阻碍原因、匹配 resume、重试和清理保持原协议。
- 未改材质、模糊、ScrollArea、拨盘、ACP 数据／导入或原生后端。macOS 残影是否仍存在须按下表实测，不能从源码收口推断已消失。

## 自动化入口

在仓库根目录，Node 22.19+：

```sh
node apps/gui/scripts/check-shell-readings.mjs
node apps/gui/scripts/check-shell-navigation.mjs
node apps/gui/scripts/check-update-preparation-lifecycle.mjs
```

分别为 13、8、3 项。既有 `node apps/gui/scripts/check-session-link-routing.mjs` 已改为真实 SessionLinkScope→真实 handoff 事件的9项检查；不再从 App 提取已删除的 sessionHome。`--drop-session` 仅在内存去掉源会话参数作负控，必须失败。生产检查使用已声明的 typescript devDependency 做内存 JSX 转换，无产品构建或磁盘产物。读取使用真实生产 hook／pollQueue，控制 React 调度、传输及计时器；导航使用真实控制器和提取的 App 命令体；更新使用真实窗口桥／RestartChecklist，控制原生回复。不访问用户目录、不启动浏览器或 App。`--legacy` 对三个入口读取固定基线 `48b46374e` 的相关生产源码，预期非零退出：读取 8 例失败、导航实际命令 2 例失败、更新 1 例失败。`check-shell-readings.mjs --source-ref=8f2bf96ab` 可复现延迟调用旧 refresh 的3例失败；当前版本13/13通过（其中3项是新增机器列表命令，基线没有该命令时不执行这3项）。新增检查进入 `npm run frontend-async-lifecycle`，既有 `test:unit` 会执行。原有 frontend-async-lifecycle 需要已安装 esbuild；本机不安装依赖。

整合候选在构建机执行 `npm run test:types`、`npm run frontend-async-lifecycle`、`npm run settings-navigation`，以及完整 Quality。正式 App Lab 增补：

```sh
cd apps/gui
LAB_CHECKS=frontend-maturity LAB_REPORT=<私有目录> node dev/lab/check-app.mjs
LAB_CHECKS=frontend-maturity-recheck LAB_REPORT=<私有目录> node dev/lab/check-app.mjs
LAB_CHECKS=session-read-errors LAB_REPORT=<私有目录> node dev/lab/check-app.mjs
LAB_CHECKS=scroll-edge-ground LAB_REPORT=<私有目录> node dev/lab/check-app.mjs
npm run deck-contact-lifecycle
npm run updates-ui
```

Lab 使用已由协调者启动的隔离实例，记录实际 origin／引擎／tree，不把不同构建的前端与宿主混成同源证据。原生 `mac-updates` 的 `cargo test --locked -p khor-gui --lib update -- --test-threads=1`、原生 Busy 构造器 `cargo test --locked -p khor-gui-core async_open_tests` 由已有 CI／构建机执行。物理设备仍须以下步骤。

## 同源安装包验收清单

每组先记录 rc.42／候选的版本、SHA／tree、产物摘要、安装来源、OS、设备和开始结束时间。由主线提供同源候选，使用获授权的可丢弃数据；不得替换用户日常安装。每项记录通过、失败、未复现或未执行及证据路径。

| 项目 | 执行与通过条件 | 待填证据 |
| --- | --- | --- |
| P0-06 Mac Busy 与导航 | 同一机器先 rc.42 后候选；冷启动、只开不发消息 2 分钟、至少 8 会话、一次合成文件传输。按固定顺序会话→机器→工作区→额度→设置往返至少 24 次，包含缩放、前后台。每次记录点击→目的页可交互耗时，汇总 p50/p95/max；Busy 按次数、持续时间、来源对象记录。真实锁忙只提示会话读取，真实断连仍提示连接失败；旧列表与草稿保留。统计不得将预热／缓存和冷启动混算。 | 未执行 |
| P0-06 Mac 残影与玻璃 | 相同浅／深主题、实色／半透明／毛玻璃、相同透明度与纯色桌面，录制导航、快速缩放、前后台及持续终端输出。逐次截图停稳前后，检查旧文字／旧页残影、双层玻璃与内容色块；标注 macOS 15 与26，真实失败设备优先。浏览器或 WK fixture 不能代替安装包结果。 | 未执行 |
| P1-06 异步导航／读取 | 设置快捷键编辑一份草稿，文件 lookup 在途时另开设置或另一个文件，释放先发／后发请求两种顺序；当前页与草稿不能被旧请求替换。取消离开不写标签、不改选择。切排序／上锁／离开窗口期间释放刷新，确认无旧列表回写；重新进入能继续刷新，间隔不成倍。 | 确定调度通过；完整 App 未执行 |
| P1-01 iPhone | 物理设备安装候选；长按会话菜单复制 ID，检查剪贴板正确且底层会话不打开。拨盘逐项正常松手、控件外松手、多指、移出、系统中断、切后台返回；候选／模糊立即收起，最多提交一次，长按不被任意计时打断。浅深主题让头像滚过标题，最上缘融入背景；中文输入、候选、长草稿、键盘连续开关及返回后导航／底部留白正确。 | 未执行，模拟器另记 |
| P1-02 多窗口更新 | 记录发起更新的版本。主窗口＋独立设置＋独立 code:* 编辑器，编辑器持有未保存内容。发起更新须显示具体窗口 label 与关闭原因，不能丢内容或自动关窗。关闭指定编辑器；设置内制造未保存／输入中阻碍再试，显示对应原因；解除后重试成功。另做隔离窗口不回复／发送失败，检查明确超时／发送原因及失败后的解除锁定。旧轮回复迟到不得解锁新轮。完成后重开核对草稿、会话、版本与安装指纹。 | 确定调度通过；安装更新未执行 |

若候选由 rc.42 发起升级，rc.42 自身无法补上候选的新诊断；其行为单列。候选自身的多窗口诊断须再从隔离候选安装发起下一轮可丢弃演练验证。没有可安装目标或原生调度条件时，保留未执行，不能改为源码通过。

机器新增回调通过 hook 的 refreshDevices 立即刷新机器列表，避免将旧 setDevices 写入者留在 App；它不等待 peer sync，也受提交策略／生命周期／设备回执顺序约束。`node apps/gui/scripts/check-shell-bindings.mjs`（既有typescript依赖）对五个拆分相关源文件做 noEmit+noResolve 的语法与未声明标识符检查，包括 JSX、嵌套闭包和传给 then 的回调；它纳入 frontend-async-lifecycle，不能代替完整 types。`--source-ref=e90c6621b` 能准确复现遗漏的 setDevices/TS2552。

## P0-05 空白与明确认证失败 GUI 回归

`cd apps/gui && npm run acp -- --startup-only` 运行既有正常 `acp` 门的启动部分，包含完整生产 App、ChatView 与会话设置菜单。新增1482／390宽的同一连续流程：初始空白、虽有authMethods和旧needs_login仍无误提示／启动记录／原始导出；先输入精确草稿，从实际菜单登录，接收带具体错误的authenticate control_result并显示alert，原草稿不变且没有发送；同一菜单明确重试登录成功后，错误清除、草稿仍在；发送后同一session获得send_committed和规范历史中的唯一用户消息／回复，输入清空且没有残留失败草稿。完整`npm run acp`也执行它，无需新package入口或workflow。

fixture为`apps/gui/scripts/fixtures/authentication-retry.mjs`，仅代替传输／智能体，不替换组件、hook或草稿逻辑。首次命令入队的HTTP null不冒充认证成功，测试必须看到明确失败结果；未登录就发送和额外自动重试均由fixture拒绝。它证明GUI对认证结果的处理，不证明厂商真实账号能登录。开发机仅执行该fixture与真实canonical-chat fixture的协议状态/历史轻量检查及脚本语法；未启动浏览器，GUI结果待CI，不计为P0-05实机已通过。

## P1-02 原生多 webview 窗口收口

Tauri2.11.5的get_webview_window/webview_windows只返回单webview窗口；主窗口挂上浏览子视图后不再属于该集合。更新准入现以app.windows枚举main/settings/code:原生内容窗口，设置定位也使用get_window(main)，原阻碍、成员变化、超时、nonce与释放防护保持。设置仍在主窗口打开，旧独立settings仅作兼容。

macos26 GUI runner执行：`python3 apps/gui/scripts/native-update-admission-probe/run.py --out "$RUNNER_TEMP/update-admission"`。独立Tauri/Wry主线程程序含真实WK浏览子视图，编译原生产UpdateAdmission、native-main helper与gui-core类型，覆盖主窗口不漏、旧settings、未关闭code编辑器、main未保存、实际5秒超时及失败/成功许可释放后的重试。无产品安装、签名、升级下载或账号；WK文档内的checkpoint数组是受控状态，不冒充生产React lifecycle或真实安装更新。反例、依赖、结果边界见该probe目录README。

本机仅Rustfmt解析／格式、Python语法与Tauri2.11.5源码API核对；未编译或执行原生程序，必须由构建机运行。旧查找与枚举可各用负控开关在证据目录的源码副本恢复，预期失败；不改产品checkout或已安装App。

## 接管时首次 Enter 的复核

未收到agent握手时禁发保持原样：Enter仍表示发送意图，阻止换行后say在任何草稿提交／清空前返回false；不会排队或在ready时自动发送。`npm run acp -- --startup-only`新增1482/390受控迟到握手：精确草稿与空白保留、0写入且不画成已发送，握手后仍0写入，只有再次明确Enter才向同一session发送一次。没有产品键盘／自动发送改动。既有replicated-drafts检查再补失败后显式retry及旧回执不消费较新输入的断言。

私有Codex失败截图中草稿仍在编辑器，接管完成后按钮已可用；该现象不能归类为输入数据丢失。早期历史缺口由首次导入的replay/load边界负责，与键盘是否接收发送意图分开验证；9865176e4的修复仍须真实候选构建确认，本批没有改ACP恢复／数据路径。
