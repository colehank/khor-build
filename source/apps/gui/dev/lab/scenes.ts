export const independentKhorSession = 'wide/agent-' + 'a'.repeat(64);
export const scenes = {
  khor: {title: 'Khor 会话', session: independentKhorSession, row: 'khor · 网络任务'},
  gui: {title: 'GUI 会话', session: 'gui/ai-elements-review', row: 'AI Elements · 组件总览'},
  codex: {title: 'Codex 会话', session: 'gui/codex-review', row: 'Codex · 工具与补丁'},
  claude: {title: 'Claude Code 会话', session: 'gui/ai-elements-review', row: 'Claude Code · 工具与测试'},
  dsh: {title: 'DeepSeek Harness 会话', session: 'gui/dsh-review', row: 'DeepSeek Harness · 文件校验'},
  terminal: {title: '终端会话', session: 'shell/layout-lab', row: '终端 · 布局试验'},
  stream: {title: '流式消息', session: 'gui/ai-elements-stream', row: 'AI Elements · 流式响应'},
  plan: {title: '计划与确认', session: 'gui/ai-elements-plan', row: 'AI Elements · 计划与确认'},
  content: {title: '会话内文件与浏览器', session: 'gui/ai-elements-review', row: 'AI Elements · 组件总览'},
  page: {title: '会话内网页导航', session: 'gui/ai-elements-review', row: 'AI Elements · 组件总览'},
  list: {title: '会话列表', session: null, row: null},
  live: {title: '隔离的真实后端', session: null, row: null},
  workspace: {title: '移动工作区文件', session: null, row: null},
  workspaces: {title: '工作区列表', session: null, row: null},
  quota: {title: '额度与账户', session: null, row: null},
  devices: {title: '机器列表', session: null, row: null},
  pairing: {title: '扫码加入网络', session: null, row: null},
  browser: {title: '浏览器', session: null, row: null},
} as const;
export type Scene = keyof typeof scenes;
export const sessionIds = ['gui/ai-elements-review', 'gui/ai-elements-plan', 'gui/ai-elements-stream', 'gui/codex-review', 'wide/all', 'shell/layout-lab'];
