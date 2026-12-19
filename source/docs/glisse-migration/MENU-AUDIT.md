# 菜单巡查与修订 · 2026-12-05

本轮按负责人提供的 Apple Preview 截图复核。菜单从局部操作组展开，保留标题、返回和页面上下文；上一轮整条页头覆盖范围过大，现已撤回。

参考：[Apple HIG · Menus](https://developer.apple.com/design/human-interface-guidelines/menus)、[Toolbars](https://developer.apple.com/design/human-interface-guidelines/toolbars)。HIG建议按功能分组、保留清晰的导航区域，并在平台间保持一致；没有要求菜单铺满整条标题栏。Khor继续使用Glisse材质与动效、Radix富菜单语义，通过公共适配协调。

| 范围 | 巡查与修正 | 验证入口 |
| --- | --- | --- |
| 机器、会话、工作区、额度页头 | 操作组取代整条header来源，保留标题；常规／说明宽档受视口限制 | `menu-expansion`、`menu-interaction`的实际App多页面检查 |
| 新建、更多、筛选、固定选项 | SDK默认14px／32px与Khor规格不一致；统一字体、行高、内边距和圆角，保留SDK选中板与弹簧 | `menu-interaction`指针／触屏规格 |
| 工作区新建与下方导航栏 | 两条band和玻璃各自形成堆叠上下文，新建第二项被遮挡；只在有活动菜单时提高所属局部组和band层级，不扩大覆盖面积 | `menu-expansion`逐项真实命中检查；旧版窄屏先红 |
| 根菜单切换 | SDK退出动画仍盖住新菜单；公共所有权协调立即退出画面并交还入口，原控制器完成关闭 | `menu-interaction`逐帧统计根菜单叠绘 |
| 快速切回 | 复用SDK退出中的卡片会残留隐藏标记和丢失焦点；清理退场标记，恢复活跃菜单焦点；旧菜单关闭时不能抢新菜单焦点 | 实际坐标再次点击、重新进入后Escape与焦点检查 |
| 顶部／底部导航 | 顶部更多原先绕过公共门面；底部更多仅对自身重按保留切换，点其他导航直接关闭且不抢焦点；虚拟锚点由可见导航所有者控制，不套用真实锚点的detached隐藏 | `check-glisse-navigation.mjs`双引擎、真实／原生导航材质路径 |
| 行右键、网络面板、历史搜索 | SDK与富右键菜单加入同一根菜单协调；保留原生任务弹层内的门户位置与子菜单语义 | `check-glisse-overlays.mjs`双引擎、原生dialog顶层与SDK／富右键切换 |
| 会话权限／模型、分支、文件／浏览器入口 | 保留独立来源、原有值／草稿、二级菜单与焦点；检查宽度、安全边界和输入区不被接管 | `menu-placement`、`glisse-hierarchy`、原生overlay |
| 搜索与胶囊宿主 | 新增局部分组后搜索应查找公共栏取得输入焦点；胶囊默认按内容定宽，避免普通容器中被拉成整栏 | `search-layout`、SeatBar胶囊包含与目标焦点检查 |
| 菜单文字可读性 | 恢复既有较实`glass-menu`染色，避免后方标题与菜单项叠读；输入框／返回等浮动控件仍用均衡材质 | 实际App截图复核与共用token；未关闭折射 |

源码巡查覆盖生产DropdownMenu、PopupButton、AppMenu、富／SDK ContextMenu及顶部导航入口。补全候选、信息Popover与任务Sheet保留各自的呈现和任务语义。测试覆盖共享组件和上述实际路由，不将代码巡查当作每个业务动作的完整端到端验收。

旧2833c59ea在局部范围和SDK规格／退出叠绘检查中先红。后续快速重开、逐项命中和搜索焦点回归也保留了红色证据。最终产品SHA及通过记录见STATE.md；私有证据位于既有`glisse-app-assessment`目录。iPhone原生光学／性能验收的限制仍见WEBKIT.md，本轮没有声称修复Safari折射问题。
