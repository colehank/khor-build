# Windows 文件浏览与桌面会话发现：2026-12-12

本批承接 PR47，处理用户在 Windows 安装版报告的三个问题：长分支菜单文字重叠、机器文件页的 Windows 路径报错，以及已安装智能体未出现在会话导入中。主仓和真实 App／会话未改写；不包含合并、安装或发布。

## 原因与边界

| 问题 | 原因 | 最终行为 |
| --- | --- | --- |
| 分支菜单行互相覆盖 | 受限高度的菜单是 flex column，公共菜单项允许收缩到换行文字以下 | 公共项不收缩，按内容和原有最小高度排版；长菜单由容器滚动，保留 Glisse 的定位、覆盖和高亮所有者 |
| `\\?\C:\Users/admin/anaconda3` 报 os123 | 前端在 verbatim 路径上继续拼接 `/`；该命名空间关闭 Win32 斜线转换 | FilesPane 的进入、返回、改名及标题统一使用已有路径帮助函数，按来源路径保留分隔符；Windows list_dir 也修复旧客户端的混合斜线输入 |
| Claude 明明存在但未识别 | GUI 的旧 PATH 不含用户安装目录 | PATH 优先，补查 Windows `.local/bin`、`AppData/Roaming/npm`；检测与本地启动副本使用同一解析器，保留复制／默认 AgentSpec 的原始身份 |
| 已列出 Copilot 却说没有该 agent | 注册表的 `github-copilot-cli` 和库存 ID `copilot` 没有在查询时统一 | 接受精确注册别名，与原 ID 解析到同一启动规范 |
| 桌面版 Codex／DSH 没有 CLI 时不出现 | 导入界面把可启动 CLI 作为来源前提 | 可读原生历史也是来源证据；确切的内置 Claude／Codex／DSH 规范在缺少启动链时走本地历史目录，支持只读预览和导入 |

用户的 PowerShell 截图只查到 `C:\Users\admin\.local\bin\claude.exe`，随后确认 Codex／DeepSeek 是官方下载的桌面应用。程序入口与本地历史是两种事实；本批不将未注册 CLI 等同于未安装桌面应用，也不从目录存在推断可启动或可控制。

本地目录分支复用现有原生解析器、完整来源 ID 和 Observation 读取链。只读目录不提供 load／resume／fork／archive，不能通过 Apply 取得控制权。它不启动桌面应用、CLI 或登录流程，不修改源历史；DSH 的目录发现与正文读取使用相同的目标 home。文件扫描放在 blocking worker，原有每来源锁、快照原子发布和 4MiB 预算保留。

Codex 标题读取其 append-only `session_index.jsonl` 的最多 4MiB 尾部，后出现的完整有效名称覆盖旧名称；Claude 复用原有有限行标题读取器；DSH 读取源记录标题。更新时间来自文件修改时间，不伪造“该运行状态持续多久”。自定义同名但不同命令的 agent 不进入此本地回退。

## 验证与来源

- [Windows 原生回归 48983766530](https://github.com/colehank/khor/actions/runs/48983766530)：旧代码的 verbatim 混合路径用例真实失败；修复后 fleet 8、files 4 和默认 DSH 身份 1 项通过。覆盖用户目录中的 Claude.exe、npm 的 codex.cmd／dsh.cmd／npx.cmd 和 PATH 优先级。
- [界面旧红新绿 48985054747](https://github.com/colehank/khor/actions/runs/48985054747)：旧代码 Chromium 8 例全部因实际路径或行文字溢出失败；修复后的生产 FilesPane／PopupButton 在 Chromium／WebKit、390／1200、深／浅主题下 16 例通过。类型、设计门、导入和路径单元检查及双引擎会话取消检查通过。运行时对应 `dd7a19aea`；这份证据不覆盖后加的桌面历史目录。
- 桌面来源回归使用独立子进程和私有 home，清空 CLI 路径与账户环境；生成三类真实格式的本地历史，检查 Refresh、Preview、拒绝可写 Apply、Observe、身份保持和源文件字节不变。[Windows 原生 job](https://github.com/colehank/khor/actions/runs/48987267405/job/150673527190) 全部通过：fleet 9、import 10、native readers 126／1 ignored、DSH 5／1 ignored；运行时对应 `53eed88c7`。
- 同次 Ubuntu 的 fleet 8 和 import 10 通过，但扩大到整个 `adaptor::` 批次后有 10 个 tmux 用例失败（其余 121 passed、2 ignored），因此整条 run 并非全绿。[分进程原生验证 48988408248](https://github.com/colehank/khor/actions/runs/48988408248) 随后通过：fleet 8、import 10、Codex 30／1 ignored、Claude 22、vendor paths 1、DSH 5／1 ignored。同一额外 tmux 用例在旧、新代码上都真实失败，均为 `unmapped: left 3, right 0`；日志分别保留，证明该用例的问题在本批修改前已存在，不把它算作通过，也未在本批修改 tmux。
- 后加的可读来源过滤与后台发现所有者由 [48986966471](https://github.com/colehank/khor/actions/runs/48986966471) 重跑类型、设计门、来源／路径单元、16 例界面和双引擎取消检查，全部通过；UI 运行时对应 `3c8603480`。

验证中发现并修正了两个检查问题：Vite alias 后的 API 替换没有命中，已改为准确的已解析模块；Codex 最初生成的是 UUID v4，现按原生 rollout 合约生成 UUID v7。旧红必须来自指定行为断言，不能用编译失败、零条测试或错误 fixture 作为证据。重命名发现帮助函数遗漏的后台 import 已由类型检查发现并补齐。

公共界面回归已接入正常 Quality GUI interaction group；`agent_fleet::`、`files::tests` 和 `session_import::stored::` 已接入正常三平台 native matrix。临时诊断 workflow 仅存在于 verify 分支；产品分支保留正常 Quality，并增加上述持久入口。

图审查先于源码探索，但当前任务图仅覆盖部分文件；“0 affected flows”不是安全结论。人工复核重点包括 Windows／POSIX 根路径、注册规范身份、本地与远端来源边界、只读能力和 UI／后台发现的一致性。

## 验收限制

远端原生验证使用私有 fixture，并非用户 Windows 已安装包和真实数据的验收。只覆盖当前已实现的本地 Claude／Codex／DSH 格式；任意桌面聊天应用、网页历史、自定义安装位置或仅位于 WSL 内的 store 不因此自动获得支持。没有可读的受支持本地历史时，不能凭“装了桌面应用”虚构可导入条目。实际安装版仍需在后续 RC 使用用户机器复验。
