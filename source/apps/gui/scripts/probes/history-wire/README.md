# H3/H4：隔离双节点真实线协议探针

完整 Quality 的 GUI 作业复用同一次构建的 CLI 和 bridge 运行本检查。也可以单独运行。使用两个全新私有 home、实际 CLI/bridge、真实 invite/pair/sync/QUIC、同一 source 的只读会话。它不启动 GUI、不构建产品、不调度 CI。

## 调用

需要 Python 3.10+、支持 `stripTypeScriptTypes` 的 Node（22.13+），以及来源已核实、同候选的 CLI 和 dev bridge。所有参数均为绝对路径；root 必须不存在，父目录放专用外盘证据区。无需另传机器名：脚本在各自 home 使用 `rc44-h3-source` / `rc44-h3-viewer` 初始化独立身份。

```sh
/absolute/python3 -B /absolute/repo/apps/gui/scripts/probes/history-wire/probe.py \
  --root /absolute/evidence/new-run \
  --cli /absolute/candidate/khor --bridge /absolute/candidate/bridge \
  --python /absolute/python3 --native-codex

node /absolute/repo/apps/gui/scripts/probes/history-wire/project.mjs \
  /absolute/evidence/new-run/projection-input.json \
  /absolute/repo/apps/gui/src/lib/acp-view.ts \
  /absolute/evidence/new-run/projection-report.json
```

即使第一步因目录传输失败非零退出，只要保存了 projection-input，仍可独立跑第二步取得分类证据；第一步仍然失败，不能因此放行 H3。轻量协议自检：

```sh
/absolute/python3 -B /absolute/repo/apps/gui/scripts/probes/history-wire/test_provider.py /absolute/evidence
```

不读取调用者 HOME、vendor 配置或凭据；只继承 Windows 系统启动必需变量。provider 只支持 initialize/list/read，其余执行请求明确拒绝。ACP 文件及可选 Codex JSONL 是脚本自己的合成 vendor 数据，不写 Khor 内部日志、身份或信任记录；仅通过正式 API 建身份、导入预览、配对、读取。原生文件使用 Codex 发现所要求的 UUIDv7。没有接管、外部模型、npm 下载或真实账户。只追加本次独占且未接管的 ACP 文件。

## 独立断言

- 设备名字/身份、两个身份不同、两端 sync_now 每一项均 ok；首笔 devices 业务失败不重试。
- 同一 preview ID/locator 在两端正式 resolve；不创建两个不同内容的会话冒充同源。
- 初始 260 工具（可传 `--tools 260..512`），定义顺序与倒序状态更新相反，跨至少三页，正向/反向均核对完整 ID 顺序、状态、总数、最新**原始调用**。不能以最后一条 update 判最新调用。
- 只追加：旧 call 更新、旧 pending 完成、新调用完成、最终答复。原 cursor 的 260 工具快照须不变；新 cursor 为 261、最新新调用。两端实际摘要完全相同才通过，不补造缺失数据。
- 只有协议明确 indexing/building 的有限等待；没有 HTTP 错误重试、刷新抹错或丢弃 presentation 以绕过传输错误。
- H4 以两端真正 history_page 返回的帧进入实际 acp-view.ts：公开摘要、commentary、partial、final、普通第三方 thought、内部/raw/encrypted 隐藏及用户同文引用保留；工具后 partial 不能归档进过程。原生 Codex 文件经实际原生转换器另验，普通 ACP 则验证显式语义元数据的回放。

## 证据与边界

只上传 `report.json` 和 `projection-report.json`：固定数字/布尔/摘要 hash，不含路径、凭据、会话 ID、工具文本。root 中其他文件是私有诊断材料（包括合成输入、bridge 日志、失败正文和身份密钥），**不可整目录上传**。CLI/bridge/projector SHA256 绑定实际输入，不能将脚本通过归给另一个候选。

report 的 phase：1 fixture、2 配对、3 catalog、31 preview、32 resolve、4 append、5 classified replay、6 完成。failure.code：149 路径契约，150 root，151 数量，152 注册，153–155 身份/sync，156–157 ACP发现/resolve，161–162 原生发现/resolve，110–113 bridge/HTTP/身份，120–140 索引/目录/页语义，160 两端目录不一致，199 未分类失败；HTTP 状态另列。每个 directory check 保留两端失败与成功事实，不以整体最后错误覆盖前面的失败。

这不是安装版 GUI/HID/WKWebView 帧率、两台物理设备/手机、弱网/三失败恢复或内建 Codex App Server 实时 delta 证明；同机隔离双节点可证明跨身份真实 QUIC 路径。既有 history-tools UI 是替换 transport 的呈现门，message-semantics 是投影门，不能代替本探针。反过来本探针也不代替 DOM 可读性、展开、复制操作和 30 轮性能门。

工具摘要缺失可选字段时，旧版紧凑编码可能让后面的调用 ID 错位，导致远端无法解码。配套 Rust 用例 `activity_summaries_preserve_optional_fields_across_peer_and_resident_frames` 覆盖稀疏字段组合。这里继续核对真实配对后的初始目录、追加后的旧快照和新目录。
