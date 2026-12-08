# Storage UI 评估（2026-12-08）

建议先借鉴其多视图文件浏览与渐进加载交互，保留 Khor 的文件访问、Git 和预览所有者；本轮未安装、替换或部署 Storage UI。

项目是完整的 Next.js 应用，而非一个可直接替换现有 FileTree 的组件包。当前提供图标、列表、分栏、图库视图，排序／搜索／懒加载目录，以及 PDF、DOCX、XLSX、图像和代码预览；Apache-2.0。它的连接模型支持 S3 兼容服务（含 OSS、R2 等）与 WebDAV，操作层建立在 files-sdk 上。源码把文件展示、分页列目录与连接模型分离，这一点值得参考。

Khor 的现有浏览语义包含设备身份、绝对路径、本机／远端权限、文件监控、Git 工作区、终端位置、编辑历史和会话附件。直接嵌入整套界面仍需重新映射这些能力，还会引入第二套导航、主题与预览操作。先把多视图能力接在现有文件来源之后，更容易保持这些语义和统一 Glisse 外壳。

若之后要做对象存储连接，可以进一步评估它的 provider-neutral 操作接口或 files-sdk；不将浏览器保存云端凭据的方案直接套用到 Khor 的机器信任与凭据管理。若抽取源码，保留对应 Apache 版权和许可说明。

建议的下一步是独立 Lab 原型：同一目录和选择状态切换「列表／分栏／图库」，验证长目录性能、窄屏手势与已有预览／附件流程。用户接受后再讨论抽取展示层或自行实现，避免现在连带更换已接好的 Office 与标注编辑器。

来源：

- [项目与功能、许可](https://github.com/hahahumble/storageui)
- [应用依赖与 Next.js 构建](https://github.com/hahahumble/storageui/blob/main/package.json)
- [连接模型](https://github.com/hahahumble/storageui/blob/main/lib/storage/connections.ts)
- [FilesClient](https://github.com/hahahumble/storageui/blob/main/lib/storage/files-client.ts)
- [文件操作与分页](https://github.com/hahahumble/storageui/blob/main/lib/storage/file-operations.ts)
