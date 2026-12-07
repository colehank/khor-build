# Button

普通按钮为中性填充、`ink` 文字和完整胶囊圆角。三档可见高度：`ctl-sm` 22 给密排的行，`ctl-md` 28 是默认，`ctl-lg` 32 给任务操作。指针是手指时热区至少 `touch` 44，视觉面与热区分开。

2026-12-04 HIG修订：`ghost` 是无独立材质的操作；用于复制、收藏、展开、标签新建及玻璃容器内的子操作。`default`／`secondary` 是内容层的标准填充按钮。明确的`glass`、`primary`／`filled`与破坏性确认才有SDK独立控制面。原生按钮保留refs、表单、loading与焦点，SDK保留适用组件的材质、spinner和弹簧。共享GlassCapsule只有一个材质所有者，组内GlassItem不创建折射层。

2026-11-17：手机任务顶部的提交按钮统一使用 `Button compactTouch`，可见胶囊为 `ctl-lg` 32，实际按钮热区至少 `touch` 44，外侧留白仍可提交。`TaskOverlay` 的主操作和附件发送共用此呈现；桌面仍用原来的 `ctl-md` 28。可见面跟随普通／品牌变体、禁用与忙碌状态，焦点与按压仍由真实按钮持有。

三种变体，用途是排他的：

- **push**（默认）——设置里的动作行、页面级操作。
- **primary**——`brand-strong` 的底、`on-brand` 的字。**一个对话框里最多一个**，而且只在对话框里。列表行里、板里都不许出现。**唯一的例外**：新标签页上的「创建」（`data-new-session-create`，2026-10-07 负责人定）——那一页就是原来的新建会话对话框，`check-face` 第十七轮 b 只放过这一颗。
- **destructive**——`destructive` 的底、`on-destructive` 的字。**只在确认窗里**，别处的删除走右键菜单。

## 用

```jsx
<Button>管理</Button>
<Button kind="primary" size="lg">删除</Button>
<Button kind="plain" icon="plus" aria-label="新建" />
```

消费方负责：文案、`onClick`、以及只有图标时的 `aria-label`。

## Do / Don't

- 动作名称统一不加尾部省略号：`管理`、`生成邀请`、`清除`。开对话框也一样（2026-10-18，负责人）；「连接中…」等进行状态与输入提示保留。
- **一个动作一个家**（D9，2026-09-30）：打开的那一样东西的动词放 R0 右端，会让新东西出现的动作只在 L0 的 ＋，行的动作在右键菜单；不要在板里摆一排按钮，也不要让一个动作在两处都有。R0 的文字按钮是默认的 `ctl-md` 28、`body` 13，不是 `sm`——`sm` 只给密排的行（见 `Toolbar`）。
- 按下时 `scale(--press)` 0.97，`dur-120` `ease-out`；开了「减弱动态效果」就没有。
- 别给按钮加阴影。`float` 只给浮起来的东西。
