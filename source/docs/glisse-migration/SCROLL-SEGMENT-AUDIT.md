# 分段控件与滚动所有者检查（2026-12-08）

范围为 `apps/gui/src` 下全部 TSX/CSS 的 SegmentedControl、显式 overflow 与共享 ScrollArea 使用点。本次保持 feature 分支与实时 Lab，不合并 main。

## 分段几何

问题是 SDK 用控件可用宽度计算移动步长，而标签和选中片仍保留固定首选宽度。在430px键盘页，末项中心偏移40.5px；320px时反向偏移42px。

统一适配实际标签、光学标签副本与选中片的等分宽度。自然宽、填充宽、受限宽均使用同一分格；移动仍由 SDK 控制。修正作用于全部 `.lg-segmented`，也覆盖额度单位快捷选项的直接 SDK 使用；其再次选择当前值的业务语义保留。

检查覆盖所有调用族：键盘分组与唤醒、机器内容切换、工作区内容切换、附栏来源、附件面板、头像设置、添加机器、额度与单位、网络视图、文件预览、图表选项。禁用项继续使用既有 RadioGroup 合同。

`LAB_CHECKS=control-geometry` 使用生产封装，组合文字/图标、2/3/4项、自然/填充/受限宽、字号缩放与宽窄屏。实际键盘页另验证320/430px四项点击后的选中片位置。

## 补齐的27处普通阅读区

| 阅读区 | 所有者 |
| --- | --- |
| 存储、最近访问 | StorePage、SideRecent |
| 会话总览、工作区总览、工作区最近文件 | MeshNow、WorkspacesNow、WorkspaceEmpty |
| 新建会话、会话浏览器的位置建议 | NewSessionPage、NewTabPage |
| 机器指标、指标抽屉 | MachineCard（2处，抽屉滚动吸附保留在真实视口） |
| 额度详情 | QuotaLanding（宽窄2处） |
| 机器聊天、委派会话 | MachineChat、DelegatedSessionView |
| 提交详情 | CommitPage |
| Markdown/Notebook历史、文件阅读/文档后备预览 | FileHistory（2处）、FileView（2处） |
| 会话内容总览、会话标签总览 | MobileSessionContent（2处） |
| 终端快捷键面板、无Shell标记的帮助页 | TermKeys、TermHistory |
| 附件待发送列表、输入框确认区 | TermFiles、Composer |
| DSH记录、历史搜索结果 | DshTranscriptDialog、HistorySearch |
| 网络矩阵 | MyKhorPage（纵向阅读交给SDK，内部表格仍可横向滚动） |

这些阅读区使用同一个共享 ScrollArea。新增 `viewportClassName` 仅在固定 SDK 版本边界把原生视口的布局与间距接回真实视口；公开 `className/style` 仍设置外部边缘容器。ref、滚动事件、虚拟行、定位、阅读记忆继续指向同一个原生节点。标题测量仍使用既有 band；顶部留位由 SDK 承担，正文呼吸留白放在内容内。没有新增滚动动画或轮询。

移除 SideWorkspace、手机工作区、网页最近访问与新建页宿主上的多余外层滚动；机器会话列表的横向内边距迁回原生视口。原有 ListPane/FileTree/FilesPane、ChatView、工作区历史/快照及 Sidebar 的 SDK 读区保留。

会话浏览器内只用于包裹 NewTabPage 的旧 mobile-content-places 层已删除，SDK 读区直接填充来源切换宿主。来源切换、保持文件树挂载状态及地址编辑页的布局宿主仍有职责，继续保留，不承担重复滚动。

## 保留的原生/领域滚动

| 使用点 | 保留依据 |
| --- | --- |
| TerminalPane、TermHistory的反向命令列表 | 终端/终止快照引擎及负向scrollTop的反向历史，SDK辅助滚动条假设非负范围 |
| CodeMirror、AI代码块、TermPeek、横向标签/键序列/路径/Markdown表格 | 编辑器或局部双向/横向内容，不再套一层页面读区 |
| PdfPreview、OfficePreview、OfficePanels、WordReview | 文档缩放、平移、页面导航和审阅侧栏由文档模块拥有 |
| Glisse Modal/Sheet/Menu及其兼容内容体，包括JoinMachine和机器连接/版本面板 | 已在SDK浮层内，继续保留浮层的布局与滚动所有者，避免再套独立页面读区 |
| PillNotice、HistoryTurnRail | 药丸手势浮层及消息索引有各自的定位、上下边缘与手势控制，保留既有所有者 |
| textarea、输入框、附件披露浮层 | 输入控件/内容附属披露，保留原生选字、焦点和局部滚动 |

因此仍能搜到原生overflow；上述是已审阅的职责边界，普通页面/列表遗漏已经补齐。

## 验证

`control-geometry` 检查几何与单一真实读区；`reader-unification` 检查真实App的机器、额度、存储、Markdown、短窗口、新会话及会话浏览器的位置建议。工作区既有检查覆盖分支栏/树的对齐、历史/会话切换、短窗口滚动；会话文件检查覆盖四行文本的稳定尺寸及DOCX/PPTX/XLSX。全量原生/多引擎验收仍在批次确认后执行。
