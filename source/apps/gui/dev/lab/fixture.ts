import {accountFixture} from './account-fixture';
import {sessionImportFixture} from './session-import-fixture';
import labMedia from './data/media.generated.json';
import {noticeFixture} from './notice-fixture';
import {longHistoryFrames} from './long-history';
import {projectFixtureTurns} from './history-turns';
// Data-only fixture for the complete production App; never imported by its normal entry.
import {navigationFixture,FixtureRefusal} from './navigation';
import {officeFixturePreview,officeFixtures,visualFixturePreview,visualFixtures} from './preview-fixtures';
import type {AppUpdateStatus} from '../../src/gen/bindings/AppUpdateStatus';
import {pairingFixture} from './pairing';
import {networkSettingsFixture} from './network-settings-fixture';
import type {NetworkPolicy, RelayWant} from '../../src/api';
import {labSessionAttention,labDevices,labModels,labQuota,labRoot,labUsage,labSettings,labAbout,labRoadShare,labDoctor} from './world';
import {canonicalChatFixture} from '../../scripts/fixtures/canonical-chat-routes.mjs';
import type {DeviceRow} from '../../src/gen/bindings/DeviceRow';
import type {SessionRow} from '../../src/gen/bindings/SessionRow';
import type {Waiting} from '../../src/gen/bindings/Waiting';
import providers from '../../../agent/providers.json';

type Frame = Record<string, unknown>;
type NoteFrame = { kind: "note"; update: { update: { sessionUpdate: string; [key: string]: unknown } } };
const update = (sessionUpdate: string, rest: Record<string, unknown>): NoteFrame => ({
  kind: "note", update: { update: { sessionUpdate, ...rest } },
});
const text = (value: string) => ({ content: { type: "text", text: value } });
const defaultIds = ["gui/ai-elements-review", "gui/ai-elements-plan", "gui/ai-elements-stream", "gui/codex-review", "wide/all"];
const titles = ["AI Elements · 组件总览", "AI Elements · 计划与确认", "AI Elements · 流式响应", "Codex · 工具与补丁", "khor · 网络任务"];
const device: DeviceRow = {
  id: "e".repeat(64), name: "验收环境", shown: "验收环境", label: null,
  me: true, paused: false, face: null, pinned: false, vitals: null,
  hop: null, heard_ms: null, rtt_ms: null, down_ms: null, last_rtt_ms: null,
  since_ms: null, last_hop: null, relay: null, via: null, sponsor: null, ssh_jump: null,
  roads: [], watch: [], watched: null, seat: {left: 50, top: 50}, hosts: true,
  receive_dir: null, receive_at: "/preview/khor-drop", receive_for: null, receive_why: null,
};
const boot = (): Frame => ({ kind: "agent", name: "Claude", replays: true, needs_login: false, images: false, embeds: false, lists: false });
const editorSource = (updated: boolean) => [
  'import { EditorState } from "@codemirror/state";',
  'import { keymap } from "@codemirror/view";',
  'import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";',
  "", "const preferences = {", "  lineNumbers: true,", "  lineWrapping: true,", "  tabSize: 2,", "  autoSave: true,", "};", "",
  "const extensions = [", ...(updated ? ["  history(),", "  keymap.of([...historyKeymap, ...defaultKeymap]),"] : ["  keymap.of(defaultKeymap),"]),
  "  languageSupport,", "];", "", "export function createEditor(doc: string) {", "  return EditorState.create({", "    doc,", "    extensions,", "  });", "}", "",
].join("\n");
type Provider = "codex" | "claude";
const editorPath = "/preview/project/src/CodeEditor.tsx";
const output = (value: string) => ({ type: "content", ...text(value) });

// Replay synthetic ACP frames in the shape published by each adapter. Khor's normal reader
// pairs the starts and results and groups them around intermediate messages.
function providerTurn(provider: Provider, prefix: string, streamText = false): NoteFrame[] {
  function codexTool(
    id: string, title: string, kind: string, item: { type: string; [key: string]: unknown },
    rawInput: unknown, result: string, failed = false,
  ): NoteFrame[] {
    const toolCallId = prefix + id;
    const command = item.type === "commandExecution";
    const fileChange = item.type === "fileChange";
    const mcp = item.type === "mcpToolCall";
    const locations = fileChange ? [{ path: editorPath }] : [];
    const common = { toolCallId, title, kind, rawInput, locations };
    const raw = { id: toolCallId, ...item, ...(item.type !== "webSearch" ? { status: "inProgress" } : {}) };
    const resultFields = command ? { exitCode: failed ? 1 : 0, aggregatedOutput: result }
      : mcp ? { result: { content: [text(result).content] } } : {};
    const status = failed ? "failed" : "completed";
    return [
      update("tool_call", { ...common, status: "in_progress", rawOutput: raw, content: [] }),
      update("tool_call_update", { ...common, status,
        rawOutput: { ...raw, ...(item.type !== "webSearch" ? { status } : {}), ...resultFields },
        content: result ? [output(result)] : [] }),
    ];
  }

  function command(id: string, name: string, action: object, result: string, failed = false) {
    const rawInput = { command: name, cwd: "/preview/project" };
    return codexTool(id, name, "execute",
      { type: "commandExecution", ...rawInput, commandActions: [action] }, rawInput, result, failed);
  }

  function claudeTool(
    id: string, title: string, kind: string, rawInput: { file_path?: string; [key: string]: unknown },
    result: string, {failed = false, diff}: {failed?: boolean; diff?: {oldText: string; newText: string}} = {},
  ): NoteFrame[] {
    const toolCallId = prefix + id;
    return [
      update("tool_call", { toolCallId, title, kind, rawInput, status: "in_progress",
        ...(rawInput.file_path ? { locations: [{ path: rawInput.file_path }] } : {}),
        ...(diff ? { content: [{ type: "diff", path: rawInput.file_path, ...diff }] } : {}) }),
      update("tool_call_update", { toolCallId, status: failed ? "failed" : "completed", content: [output(result)] }),
    ];
  }

  const reply = (value: string) => (streamText ? value.match(/[\s\S]{1,6}/gu) ?? [] : [value])
    .map(chunk => update("agent_message_chunk", text(chunk)));
  const outline = reply("我先找出编辑器文件，再检查撤销快捷键的注册方式。");
  const progress = reply("定位到快捷键配置了。接下来更新历史扩展并运行检查。");
  const followUp = reply("浏览器测试通过，原生窗口检查缺少运行环境。我再查询编辑器文档和工作区记录。");
  const final = reply("撤销和重做的浏览器测试已通过。原生窗口检查仍待运行。");
  const check = "npm run editor-history";
  const nativeCheck = "npm run editor-history-native";
  const failure = "Native window harness is unavailable.";
  const docQuery = "CodeMirror historyKeymap";
  const issueInput = { query: "editor undo" };
  const issueResult = "EDITOR-24: keep undo history when switching files.";
  const oldText = "  keymap.of(defaultKeymap),";
  const newText = "  history(),\n  keymap.of([...historyKeymap, ...defaultKeymap]),";
  const code = "const extensions = [keymap.of(defaultKeymap), languageSupport];";

  if (provider === "codex") {
    return [...outline,
      ...command("list", "rg --files src", { type: "listFiles", path: "src" }, "src/CodeEditor.tsx\nsrc/EditorPanel.tsx"),
      ...command("read", "sed -n '1,80p' src/CodeEditor.tsx", { type: "read", name: "CodeEditor.tsx", path: editorPath }, code),
      ...command("search", "rg historyKeymap src", { type: "search", query: "historyKeymap", path: "src" }, "src/CodeEditor.tsx:3:import { historyKeymap } from \"@codemirror/commands\";"),
      ...progress,
      ...codexTool("patch", "fileChange", "edit", { type: "fileChange", changes: [{
        path: editorPath, kind: { type: "update" },
        diff: "@@ -12,4 +12,5 @@\n const extensions = [\n-" + oldText + "\n+" + newText.replace("\n", "\n+") + "\n   languageSupport,\n ];",
      }] }, null, ""),
      ...command("command", check, { type: "unknown", command: check }, "3 checks passed"),
      ...command("native", nativeCheck, { type: "unknown", command: nativeCheck }, failure, true),
      ...followUp,
      ...codexTool("web", "webSearch", "search", { type: "webSearch", query: docQuery, action: { type: "search", query: docQuery } }, null, ""),
      ...codexTool("mcp", "lookup_issue", "other", { type: "mcpToolCall", server: "workspace", tool: "lookup_issue", arguments: issueInput }, issueInput, issueResult),
      ...final,
    ];
  }

  return [
    ...(streamText ? [
      update("agent_thought_chunk", text("先检查编辑器的快捷键，")),
      update("agent_thought_chunk", text("再确认切换文件时历史记录有没有被重置。")),
    ] : []),
    ...outline,
    ...claudeTool("tool-search", "ToolSearch workspace", "search", { query: "workspace" }, "Found mcp__workspace__lookup_issue."),
    ...claudeTool("glob", "Glob src/**/*.tsx", "search", { pattern: "src/**/*.tsx" }, "src/CodeEditor.tsx\nsrc/EditorPanel.tsx"),
    ...claudeTool("read", "Read src/CodeEditor.tsx", "read", { file_path: editorPath }, code),
    ...claudeTool("grep", "Grep historyKeymap", "search", { pattern: "historyKeymap", path: "src" }, "src/CodeEditor.tsx:3:import { historyKeymap } from \"@codemirror/commands\";"),
    ...progress,
    ...claudeTool("edit", "Edit src/CodeEditor.tsx", "edit", { file_path: editorPath, old_string: oldText, new_string: newText },
      "Updated src/CodeEditor.tsx.", { diff: { oldText, newText } }),
    ...claudeTool("bash", "Bash " + check, "execute", { command: check }, "3 checks passed"),
    ...claudeTool("native", "Bash " + nativeCheck, "execute", { command: nativeCheck }, failure, { failed: true }),
    ...followUp,
    ...claudeTool("web", "WebSearch " + docQuery, "search", { query: docQuery }, "https://codemirror.net/docs/ref/#commands.historyKeymap"),
    ...(streamText ? claudeTool("fetch", "WebFetch CodeMirror", "fetch", { url: "https://codemirror.net/docs/ref/#commands.historyKeymap" },
      "Use the history extension and historyKeymap together.") : []),
    ...claudeTool("mcp", "mcp__workspace__lookup_issue", "other", issueInput, issueResult),
    ...final,
  ];
}
function providerSample(provider: Provider): Frame[] {
  const completedAt = Date.now();
  return [
    { ...boot(), name: provider === "codex" ? "Codex" : "Claude" },
    {...update("user_message_chunk", text("检查编辑器的撤销快捷键，修复后验证。")), at_ms: completedAt - 38_000},
    ...providerTurn(provider, provider + "-"),
    ...(provider === "claude" ? ["读取编辑器源码", "修改快捷键配置", "运行浏览器测试", "查询工作区记录"].flatMap((title, i) => [
      { kind: "ask", ask: 300 + i, title, options: [["allow", "允许"], ["deny", "拒绝"]] },
      { kind: "answered", ask: 300 + i, option: "allow" },
    ]) : []),
    { kind: "turn", stop: "EndTurn", at_ms: completedAt },
  ];
}

function sample(index: number): Frame[] {
  if (index === 3) return providerSample("codex");
  if (index === 2) return [boot(), update("user_message_chunk", text("修复撤销快捷键，验证切换文件时编辑历史也能保留。"))];
  if (index === 1) return [boot(),
    update("user_message_chunk", text("检查这次改动，并在发布前让我确认。")),
    update("agent_message_chunk", text("代码检查已经完成，正在等待最后一项确认。")),
    update("plan", { entries: [{ content: "读取改动和影响范围", status: "completed" }, { content: "运行前端检查", status: "completed" }, { content: "确认后执行下一步", status: "in_progress" }] }), { kind: "ask", ask: 201, title: "运行独立的原生 App 验收？这个示例只改变预览状态。", options: [["allow-once", "本次允许"], ["deny", "暂不运行"]] },
  ];
  return [boot(),
    update("user_message_chunk", text("修一下编辑器的撤销快捷键，切换文件后也要保留历史。")),
    update("agent_message_chunk", text("我先检查快捷键和文件切换时的状态保存。")),
    update("agent_thought_chunk", text("撤销应交给当前编辑器。先排查系统菜单是否截获了快捷键，再检查每个文件的历史是否独立。")),
    update("tool_call", { toolCallId: "preview-read", title: "Read CodeEditor.tsx", kind: "read", status: "completed", rawInput: { file_path: "/preview/project/src/CodeEditor.tsx" }, content: [{ type: "content", content: { type: "text", text: "Found editor extensions and per-file history state." } }] }),
    update("tool_call", { toolCallId: "preview-edit", title: "Edit CodeEditor.tsx", kind: "edit", status: "completed", content: [{ type: "diff", path: "/preview/project/src/CodeEditor.tsx", oldText: editorSource(false), newText: editorSource(true) }] }),
    update("tool_call", { toolCallId: "preview-test", title: "Run npm run editor-history", kind: "execute", status: "completed", rawInput: { command: "npm run editor-history" }, content: [{ type: "content", content: { type: "text", text: "✓ undo / redo\n✓ switch files\n✓ return from preview\n3 checks passed" } }] }),
    update("tool_call", { toolCallId: "preview-error", title: "Run native window check", kind: "execute", status: "failed", rawInput: { command: "npm run editor-history-native" }, content: [{ type: "content", content: { type: "text", text: "This preview does not start native applications.\nOpen the confirmation below to inspect the approval UI." } }] }),
    update("agent_message_chunk", text("快捷键和编辑历史已接好。\n\n- **⌘Z / ⇧⌘Z** 交给当前编辑器\n- 每个文件保留自己的撤销历史\n- 源码与预览切换不会重置历史\n\n浏览器检查已通过，原生窗口检查需要另行确认。")),
  ];
}

export function createLabFixture(terminal = true, options: {deviceRows?:DeviceRow[];origin?: string; content?: boolean; items?:number; machines?:number; page?:boolean;pageSize?:number;settings?:boolean;notices?:boolean;noticeBurst?:boolean;longHistory?:boolean;khorSession?:string;dsh?:boolean;claudeCode?:boolean;codexAcp?:boolean;relayPaths?:boolean} = {}) {
  const ids = defaultIds.map((id,index)=>index===4 ? options.khorSession??id : index===3&&options.dsh?'gui/dsh-review':id);
  const devices = options.deviceRows?structuredClone(options.deviceRows):labDevices(device,options.machines ?? 3);
  if (options.relayPaths) {
    if (devices[2]) devices[2].relay = "shared-relay.example.org";
    if (devices[4]) Object.assign(devices[4], {hop:"relay", relay:"peer-advertised.example.org", rtt_ms:82});
    if (devices[5]) Object.assign(devices[5], {hop:"forwarded", via:devices[1].shown, paused:false, rtt_ms:33});
  }
  // Sidebar creation stays isolated: receipts and rows are synthetic; no CLI runs.
  const createdSessions=new Map<string,{id:string;kind:'shell'|'gui';title:string;cwd:string;home:DeviceRow;agent:string;at_ms:number}>();
  const creationReceipts=new Map<string,string>();
  const creationCalls:Record<string,unknown>[]=[];
  const savedLaunches=new Map<string,{id:string;name:string;command:string}>();
  const importFrames=new Map<string,Frame[]>();
  const snapshotReaders=new Map<string,ReturnType<typeof canonicalChatFixture>>();
  const imports = sessionImportFixture(devices.map(device=>device.id));
  const pairing = pairingFixture(devices, labDevices(device, 6));
  const navigation = navigationFixture(devices, options.origin ?? 'http://127.0.0.1:23776', options.content ?? false, options.items ?? 3, options.page ?? false);
  const quota = labQuota(devices);
  let network = networkSettingsFixture();
  // Only Lab browser storage is touched; metadata comes from the native key table.
  const settingsKey = 'khor.lab.settings-values';
  const readSetting = (key:string) => { try { return localStorage.getItem(key); } catch { return null; } };
  // Match the synthetic review profile seeded by bootstrap, rather than
  // replacing its language/theme with the browser runner's environment.
  const settingsProfile = {lang:readSetting('khor.lang') ?? 'zh',theme:readSetting('khor.theme') ?? 'auto'};
  let settingsValues: Record<string,string> = {...settingsProfile};
  try { settingsValues = {...settingsProfile,...JSON.parse(readSetting(settingsKey) ?? '{}')}; } catch { /* Fresh isolated defaults. */ }
  const settingsRows = () => {
    // Component harnesses keep their existing minimal config answer. Only the
    // complete App Lab opts into rows generated for its source revision.
    if(!options.settings)return [];
    const lang = settingsValues.lang ?? 'auto';
    const language = lang === 'zh' || (lang === 'auto' && typeof navigator !== 'undefined' && navigator.language.startsWith('zh')) ? 'zh' : 'en';
    return labSettings[language].map(row => ({...row, value:settingsValues[row.name] ?? row.value}));
  };
  const terminalLeases = new Set<string>();
  let terminalLeaseNumber = 0;
  const preferences=ids.map((_,i)=>({
    correlatedSettings:true,
    model:i===3?'gpt-5.4':'claude-sonnet-4-6',
    modes:{currentModeId:'default',availableModes:[
      {id:'default',name:'逐次询问',description:'执行操作前向你确认'},
      {id:i===3?'workspace':'auto',name:i===3?'工作区内自动':'由 Claude 判断',description:i===3?'工作区内自动执行，超出范围仍需确认':'由 Claude 判断操作是否需要确认'},
      {id:'plan',name:'仅规划',description:'讨论和制定计划，不修改文件'},
    ]},
    options:[
      {id:'model',name:'模型',category:'model',type:'select',currentValue:i===3?'gpt-5.4':'claude-sonnet-4-6',options:i===3?[
        {value:'gpt-5.4',name:'GPT-5.4'},{value:'gpt-5.4-mini',name:'GPT-5.4 mini'},
      ]:[{value:'claude-sonnet-4-6',name:'Sonnet 4.6'},{value:'claude-opus-4-6',name:'Opus 4.6'}]},
      {id:'reasoning',name:'思考方式',category:'thought_level',type:'select',currentValue:'standard',options:[{value:'standard',name:'标准'},{value:'deep',name:'深入'}]},
    ],
  }));
  // These two scenes follow the external adapters' v1 settings shape. Model
  // lists are short samples; permission IDs and dependent option IDs are real.
  const select=(id:string,name:string,category:string,currentValue:string,choices:string[][])=>({
    id,name,category,type:'select',currentValue,options:choices.map(([value,label])=>({value,name:label??value})),
  });
  const providerMode=(index:number,current:string,choices:string[][])=>{
    preferences[index].modes={currentModeId:current,availableModes:choices.map(([id,name])=>({id,name,description:''}))};
    return select('mode','Mode','mode',current,choices);
  };
  const effortChoices=(levels:string[])=>levels.map(value=>[value,value]);
  const codexModelOptions=(model:string)=>model==='gpt-6.1-terra'?[
    select('reasoning_effort','Reasoning effort','thought_level','xhigh',effortChoices(['low','medium','high','xhigh','max','ultra'])),
    select('fast-mode','Fast mode','model_config','off',[['off','Off'],['on','On']]),
  ]:[];
  if(options.codexAcp){
    preferences[3].model='gpt-6.2-astra';
    preferences[3].options=[
      providerMode(3,'agent',[['read-only','Read-only'],['workspace-write','Workspace access'],['agent','Auto review'],['agent-full-access','Full access']]),
      select('collaboration_mode','Collaboration mode','collaboration_mode','default',[['default','Default'],['plan','Plan']]),
      select('model','Model','model',preferences[3].model,[['gpt-6.2-astra','6.2 Astra'],['gpt-6.1-terra','6.1 Terra']]),
    ];
  }
  if(options.claudeCode){
    preferences[0].model='opus';
    preferences[0].options=[
      providerMode(0,'default',[['default','Manual'],['acceptEdits','Accept edits'],['plan','Plan'],['auto','Auto'],['bypassPermissions','Bypass permissions']]),
      select('model','Model','model','opus',[['default','Default (recommended)'],['opus','Opus'],['sonnet','Sonnet']]),
      select('effort','Effort','thought_level','default',effortChoices(['default','low','medium','high','xhigh','max'])),
      select('fast','Fast mode','model_config','off',[['off','Off'],['on','On']]),
    ];
  }
  if(options.dsh){
    preferences[3].model='["deepseek-official","deepseek-flash"]';
    preferences[3].options=[
      {id:'model',name:'Model',category:'model',type:'select',currentValue:preferences[3].model,options:[
        {value:preferences[3].model,name:'DeepSeek-V4.1-Flash'},
        {value:'["deepseek-official","deepseek-v4-pro"]',name:'DeepSeek-V4-Pro'},
      ]},
      {id:'reasoning_effort',name:'Reasoning effort',category:'thought_level',type:'select',currentValue:'off',options:[{value:'off',name:'Off'},{value:'high',name:'High'}]},
    ];
  }
  const applyOption=(index:number,id:string,value:string|boolean)=>{
    const state=preferences[index], option=state.options.find(o=>o.id===id);
    if(!option)return;
    (option as {currentValue:unknown}).currentValue=value;
    if(option.category==='mode')state.modes.currentModeId=String(value);
    if(option.category!=='model')return;
    state.model=String(value);
    if(options.codexAcp && index===3){
      state.options=state.options.filter(o=>o.id!=='reasoning_effort' && o.id!=='fast-mode').concat(codexModelOptions(state.model));
    }
    if(options.claudeCode && index===0){
      state.options=state.options.filter(o=>o.id!=='fast');
      if(state.model==='opus')state.options.push(select('fast','Fast mode','model_config','off',[['off','Off'],['on','On']]));
    }
  };
  const initialPreferences=structuredClone(preferences);
  const sessionSettings=(i:number)=>options.dsh&&i===3?{...preferences[i],modes:null}:preferences[i];
  const sampleWithSettings=(i:number): Frame[]=>{
    if(options.dsh&&i===3)return [
      {...boot(),name:'deepseek-harness-acp',replays:false,lists:true},
      {kind:'settings',settings:sessionSettings(i)},
      update('user_message_chunk',text('读取校验文件并返回其中的内容。')),
      update('tool_call',{toolCallId:'dsh-read',title:'read',kind:'other',status:'in_progress'}),
      update('tool_call_update',{toolCallId:'dsh-read',status:'completed'}),
      update('agent_message_chunk',text('KHOR_DSH_PREVIEW_VERIFIED')),
      {kind:'turn',stop:'EndTurn'},
    ];
    const claudeCode=options.claudeCode&&i===0;
    const source=claudeCode?providerSample("claude"):sample(i);if(options.longHistory&&i===0)return [source[0],{kind:'settings',settings:preferences[i]},...longHistoryFrames(240,labMedia.image)];return [source[0],...(i===0&&!claudeCode?[update('user_message_chunk',{content:{type:'image',mimeType:'image/png',name:'设备协作示例.png',data:labMedia.image}})]:[]),{kind:'settings',settings:preferences[i]},...source.slice(1), ...(options.content ? [update('agent_message_chunk', text('Open Lab file: /preview/project/README.md\n\n[Open Lab page](' + options.origin + '/lab/example' + (options.page ? '' : '?from=message') + ')'))] : [])];};
  const runtimeCapability=()=>({kind:'capabilities',capabilities:{protocolVersion:1,khor:{inputDelivery:true,steering:true}}} as Frame);
  // Synthetic announcements, not a cross-agent command catalog. Replay the last
  // complete publication on attachment, just as the real GUI host does.
  const initialCommandUpdates=ids.map((_,i)=>update('available_commands_update',{availableCommands:
    options.dsh&&i===3?[]:i===3?[
      {name:'review',description:'示例：审阅代码'},
      {name:'$build',description:'示例：构建技能'},
      {name:'$deploy',description:'示例：部署技能'},
    ]:[
      {name:'compact',description:'示例：压缩上下文',input:{hint:'可选说明'}},
      {name:'review',description:'示例：审阅代码',input:{hint:'文件或范围'}},
    ]}));
  let commandUpdates=structuredClone(initialCommandUpdates);
  let frames = ids.map((_, i) => [runtimeCapability(),...sampleWithSettings(i)]);
  type RuntimeInput={token:string;text:string;images?:unknown[];files?:unknown[]};
  const runtimeQueues=new Map<number,RuntimeInput[]>();
  let holdRuntime=false;
  let runtimeOutcome='injected';
  let clampSettings=false;
  const inputReceipt=(index:number,token:string,status:string)=>frames[index].push({kind:'control_result',token,operation:'input',data:{status},error:null});
  const inputSnapshot=(index:number)=>frames[index].push({kind:'control_result',token:'',operation:'input_queue',data:(runtimeQueues.get(index)??[]).map(input=>({token:input.token,text:input.text,attachments:(input.images?.length??0)+(input.files?.length??0)})),error:null});
  const insertRuntime=(index:number,input:RuntimeInput,status:string)=>{frames[index].push(update('user_message_chunk',text(input.text)));inputReceipt(index,input.token,status);};

  const historyStats={turnPages:0,pages:0,backward:0,forward:0,last:[] as {cursor:unknown;newer:boolean}[]};
  const makeCanonical = () => canonicalChatFixture({projectTurns:projectFixtureTurns,pageSize:options.pageSize??128,ids: ids.slice(0, 4),
    takeFrames: (id: string) => {
      const index = ids.indexOf(id);
      return frames[index].splice(0).filter(frame => frame.kind !== 'turning' || streaming.has(index))
        .map(frame => frame.kind === "note" && frame.at_ms === undefined ? { ...frame, at_ms: Date.now() } : frame);
    },
    onOpen: (id: string) => {const index = ids.indexOf(id);frames[index].push(runtimeCapability(),structuredClone(commandUpdates[index]));inputSnapshot(index);if (index === 2 && generation[index] === 0) run(index, "claude");},
  });
  let canonical = makeCanonical();
  const streaming = new Set<number>();
  const generation = ids.map(() => 0);
  const timers = new Set<ReturnType<typeof setTimeout>>();
  const khorReplay = [
    { sessionUpdate: "agent_thought_chunk", ...text("先查看网络中的设备，再读取目标机器的会话。") },
    { sessionUpdate: "tool_call", toolCallId: "khor-devices", title: "mcp__khor__devices", kind: "read", status: "in_progress", rawInput: {} },
    { sessionUpdate: "tool_call_update", toolCallId: "khor-devices", status: "completed", content: [output("验收环境 · online\n临时测试设备 · online")] },
    { sessionUpdate: "tool_call", toolCallId: "khor-sessions", title: "mcp__khor__sessions", kind: "read", status: "in_progress", rawInput: { machine: "临时测试设备" } },
    { sessionUpdate: "tool_call_update", toolCallId: "khor-sessions", status: "completed", content: [output("fixture-session · idle")] },
    { sessionUpdate: "agent_message_chunk", ...text("**网络检查完成**。两台设备在线，目标机器有一个空闲会话。") },
    { sessionUpdate: "agent_message_chunk", ...text("\n\n这是隔离示例，不连接实际设备或执行命令。") },
  ].map(event => JSON.stringify(event));
  let khorUpdates = [...khorReplay];
  const accountWorld=accountFixture(devices,quota),modelAccounts=accountWorld.models;
  const account=modelAccounts.find(account=>account.id==='fixture')??{id:'fixture',name:'Khor',home:device.id,home_name:device.name,provider:'anthropic',base_url:null,auth_type:null,default_model:'',configured:false};
  let modelConfig = { home: device.id, account: account.id, model: account.default_model, options:{thought_level:"medium",auto_compaction:true} };
  let khorRunning=false,khorPrompt='看看网络里的设备与会话。';
  let khorEpoch=0,khorStartedAt=Date.now()-2000,khorEndedAt=Date.now(),khorModel=modelConfig.model;
  let khorApproval:{id:string;tool:string;arguments:string}|null=null;
  const khorAnswers:unknown[]=[];
  let jobCounter = 0;
  const jobs = new Map<string, any>();
  let failAcpSetup = false;
  const acpSetupCalls: {agent:string;machine:string;operation:string}[] = [];
  const interactionAnswers:unknown[]=[];
  const view = (data: unknown = null) => ({ config: modelConfig, accounts: modelAccounts, run: null, data });
  const childTasks = [
    {agent:'codex-acp', machine:'MacLab', state:'completed', result:'3 checks passed'},
    {agent:'claude-acp', machine:'HPC-Linux', state:'waiting', result:null},
    {agent:'a2a:review', machine:'Mac mini 构建机', state:'failed', result:'The review did not finish'},
  ].map((task,i)=>({...task,home:devices[i]?.id,run:'fixture-run',key:'fixture-child-'+i,task:'task-'+i,context:'context-'+i,
    can_cancel:task.state==='waiting',can_retry:task.state==='failed'}));
  const editorDiskKey = 'khor.lab.editor-server';
  const savedEditors = (() => { try { return JSON.parse(readSetting(editorDiskKey) ?? '{}'); } catch { return {}; } })();
  const editorRevisions = new Map<string, {id:string;key:string;text:string;at_ms:number}>(savedEditors.rows ?? []);
  const editorReceipts = new Set<string>(savedEditors.receipts ?? []);
  const readVersions = new Map<string,number>((() => { try { return JSON.parse(readSetting('khor.lab.read-server') ?? '[]'); } catch { return []; } })());
  const sessionOverrides = new Map<string, {word:string;at_ms:number}>();
  function agentAction(body: Record<string, any>) {
    if (body.action === "catalog") return view(providers);
    if(body.action==='put_paths'){
      const payload=body.payload??{};attachmentEvents.push({operation:'khor_put_paths',...payload,machine:modelConfig.home});
      if(uploadMode==='fail')throw new FixtureRefusal('Controlled Khor attachment delivery failure');
      return view((payload.paths??[]).map((path:string)=>String(payload.into??'/preview/khor-drop')+'/'+path.split('/').pop()));
    }
    const p = body.payload ?? {};
    const models = labModels(modelAccounts.find(account=>account.id===(p.account??modelConfig.account))?.provider??'anthropic');
    if(body.action==='history'&&p.run==='khor-preview-run'){
      const id=`gui/lab-khor-history-${khorEpoch}-${khorUpdates.length}`;
      if(!snapshotReaders.has(id)){
        const snapshot: Frame[] = [
          {...update('user_message_chunk',text(khorPrompt)),at_ms:khorStartedAt},
          ...khorUpdates.map(receipt=>({kind:'note',update:{update:JSON.parse(receipt)}})),
          ...(!khorRunning ? [{kind:'turn',stop:'EndTurn',at_ms:khorEndedAt}] : []),
        ];
        snapshotReaders.set(id,canonicalChatFixture({projectTurns:projectFixtureTurns,ids:[id],bindingPrefix:'import-fixture',takeFrames:()=>snapshot.splice(0)}));
      }
      return view({id,binding:'import-fixture:'+id});
    }
    if(body.action==='prompt'){
      attachmentEvents.push({operation:'khor_prompt',session:p.session,text:p.text,machine:body.machine});
      const epoch=++khorEpoch;
      khorStartedAt=Date.now();khorRunning=true;khorModel=modelConfig.model;khorPrompt=String(p.text);khorUpdates=[];
      khorReplay.forEach((event,index)=>later(()=>{
        if(epoch===khorEpoch)khorUpdates.push(event);
      },200+index*850));
      later(()=>{if(epoch===khorEpoch){khorRunning=false;khorEndedAt=Date.now();}},200+khorReplay.length*850);
      return view();
    }
    if(body.action==='stop'){khorEpoch++;khorRunning=false;khorEndedAt=Date.now();khorApproval=null;return view();}
    if(body.action==='answer'&&p.run==='khor-preview-run'&&p.ask===khorApproval?.id){khorAnswers.push({ask:p.ask,allow:p.allow});khorApproval=null;khorRunning=false;khorEndedAt=Date.now();return view();}
    if (body.action === "configure") { modelConfig = { home: body.machine, account: p.account, model: p.model,options:{thought_level:"medium",auto_compaction:true} }; return view(); }
    if (body.action !== "manage") return view();
    if (p.operation === "children") {
      if (p.detail) {
        if (p.action) throw new FixtureRefusal('A child transcript is read-only');
        if(p.detail.kind==='command') {
          if(p.detail.run!=='fixture-run'||p.detail.key!=='fixture-command')throw new FixtureRefusal('Command does not belong to this conversation');
          return view({kind:'command',agent:'git status',machine:devices[0]?.name??'MacLab',home:devices[0]?.id,
            state:'completed',result:'Working tree clean',run:'fixture-run',key:'fixture-command',task:null,context:null,
            can_cancel:false,can_retry:false,exit:0,truncated:false,stdout:'Working tree clean\n',stderr:'',terminal:true,messages:[]});
        }
        const task=childTasks.find(child=>child.run===p.detail.run&&child.key===p.detail.key);
        if (!task) throw new FixtureRefusal('Child does not belong to this conversation');
        return view({...task,cwd:'/preview/project',terminal:['completed','failed','canceled'].includes(task.state),messages:[
          {id:task.task+'-input',role:'user',parts:[{text:'检查编辑器快捷键，保留每个文件的撤销历史。'}]},
          {id:task.task+'-reply',role:'agent',parts:[{text:task.result??'正在检查快捷键和文件切换。'}],updates:[
            JSON.stringify({sessionUpdate:'agent_thought_chunk',...text('检查每个文件的历史是否独立。')}),
            JSON.stringify({sessionUpdate:'tool_call',toolCallId:'child-check',title:'npm run editor-history',kind:'execute',status:'completed',rawInput:{command:'npm run editor-history'},content:[{type:'content',content:{type:'text',text:'3 checks passed'}}]}),
          ]},
        ],artifacts:[{artifactId:task.task+'-report',name:'检查记录',parts:[{text:'已验证撤销、重做与文件切换。'}]}]});
      }
      if (p.summary_only && !p.action) return view({count:childTasks.length,at_least:false});
      const task = childTasks.find(child=>child.run===p.run&&child.key===p.key);
      if (p.action==="cancel" && task?.can_cancel) {
        task.state="canceled";task.can_cancel=false;task.can_retry=true;
      } else if (p.action==="retry" && task?.can_retry) {
        task.state="working";task.can_cancel=true;task.can_retry=false;task.result=null;
      }
      const commands=[{agent:'git status',machine:'MacLab',state:'completed',result:'Working tree clean',
        run:'fixture-run',key:'fixture-command',task:null,context:null,can_cancel:false,can_retry:false}];
      const word: Record<string,string>={waiting:'blocked',submitted:'busy',working:'busy',completed:'done',failed:'failed',canceled:'idle'};
      const ranked=[...childTasks,...commands].sort((a,b)=>labSessionAttention[word[a.state]??'unknown']-labSessionAttention[word[b.state]??'unknown']||a.key.localeCompare(b.key));
      const order=new Map(ranked.map((row,index)=>[row.key,index]));
      return view({children:childTasks.map(row=>({...row,attention_order:order.get(row.key)})),commands:commands.map(row=>({...row,attention_order:order.get(row.key)}))});
    }
    if (p.operation === 'acp_initialize' || p.operation === 'acp_authenticate') {
      acpSetupCalls.push({agent:String(p.agent),machine:String(body.machine),operation:p.operation});
      const id=`acp-${++jobCounter}`;
      jobs.set(id,failAcpSetup?{status:'failed',error:'Incoming transport closed: initialize',reason:'npm_cache_unavailable'}:
        {status:'done',result:{agentInfo:{name:p.agent==='dsh'?'deepseek-harness-acp':String(p.agent).startsWith('codex')?'Codex':String(p.agent).startsWith('claude')?'Claude':String(p.agent),version:'lab'},capabilities:{},authMethods:[]}});
      return view({job:id,status:'running'});
    }
    if (p.operation === 'acp_poll') return view(jobs.get(p.job)??{status:'failed',error:'示例已结束'});
    if (p.operation === 'acp_cancel') {jobs.delete(p.job);return view({status:'cancelled'});}
    if(p.operation==='session_settings'||p.operation==='session_set_option'){
      if(p.operation==='session_set_option'){
        if(p.configId==='model'){modelConfig.model=p.value;modelConfig.options.thought_level='medium';}
        else (modelConfig.options as Record<string,unknown>)[p.configId]=p.value;
      }
      const id=`session-${++jobCounter}`;
      jobs.set(id,{status:'done',result:{model:modelConfig.model,options:modelConfig.options,configOptions:[
        {id:'model',name:'模型',category:'model',type:'select',currentValue:modelConfig.model,options:models.map(model=>({value:model.id,name:model.name}))},
        {id:'thought_level',name:'思考强度',category:'thought_level',type:'select',currentValue:modelConfig.options.thought_level,options:['off','minimal','low','medium','high'].map(value=>({value,name:value}))},
        {id:'auto_compaction',name:'自动压缩',category:'model_config',type:'boolean',currentValue:modelConfig.options.auto_compaction},
      ]}});return view({job:id,status:'running'});
    }
    if (p.operation === "models") {
      const id = `models-${++jobCounter}`;
      jobs.set(id, { status: "done", result: { models } });
      return view({ job: id, status: "running" });
    }
    if (p.operation === "usage_configure") return view(accountWorld.configure(body.machine??device.id,p));
    if (p.operation === "login") {
      const id = `login-${++jobCounter}`;
      jobs.set(id, { setup: {...p,home:body.machine??device.id}, status: "waiting", ask: 1, prompt: { type: p.authType === "oauth" ? "manual_code" : "secret", message: "隔离示例：请输入任意测试文字，不要输入真实凭据" } });
      return view({ job: id, status: "running" });
    }
    if (p.operation === "poll") { const { setup, ...safe } = jobs.get(p.job) ?? { status: "failed", error: "示例已结束" }; return view(safe); }
    if (p.operation === "reply") {
      const job = jobs.get(p.job); if (!job) return view({ status: "failed", error: "示例已结束" });
      const setup=job.setup,next=accountWorld.login(setup.home??device.id,setup),id=next.id;
      // Submitted values are deliberately discarded by this isolated boundary.
      jobs.set(p.job, { status: "done", account: id, accountInfo: next }); return view({ status: "running" });
    }
    if (p.operation === "cancel") { jobs.delete(p.job); return view({ status: "cancelled" }); }
    if (p.operation === "default") { const target = modelAccounts.find((a) => a.id === p.account); if (target) target.default_model = p.model; return view({ status: "done", account: p.account, accountInfo: target }); }
    return view();
  }
  const previewAt = Date.now();
  const notices=noticeFixture({normal:!!options.notices,burst:!!options.noticeBurst},{now:()=>Date.now(),
    active:()=>{try{return JSON.parse(readSetting('khor.sessions.tabs')??'{}').active??null;}catch{return null;}},
    enabled:row=>{try{return JSON.parse(readSetting('khor.notification-preferences')??'{}').preferences?.[JSON.stringify([row.execution_home,row.id])]!==false;}catch{return true;}},
  });
  const khorReceipt = () => ({ id: "khor-preview-run", at_ms: previewAt, from: device.name, from_me: true, to: [], text: null, files: null, note: null, unknown: null, retracted: false,
    command: { id: "khor-preview-run", line: khorPrompt, owner: device.id, owner_name: device.name, status: khorApproval ? "blocked" : khorRunning ? "running" : "done", started_at_ms: khorStartedAt, ended_at_ms: khorRunning ? null : khorEndedAt, stdout: "", stderr: "", data_json: null, session: null, error: null,
      agent: { model: khorModel, approval: khorApproval, updated_at_ms: 100, updates: khorUpdates, updates_truncated: false } } });
  const later = (fn: () => void, ms: number) => {
    const timer = setTimeout(() => { timers.delete(timer); fn(); }, ms); timers.add(timer);
  };
  function finishRuntime(index:number,provider?:Provider){
    frames[index].push({ kind: 'turn', stop: 'EndTurn', at_ms: Date.now() });streaming.delete(index);
    const next=runtimeQueues.get(index)?.shift();
    if(next){insertRuntime(index,next,'sent');inputSnapshot(index);run(index,provider);}
  }
  function run(index: number, provider?: Provider) {
    if (streaming.has(index)) return;
    streaming.add(index); frames[index].push({ kind: "turning" });
    const revision = ++generation[index];
    const publish = (frame: Frame) => { if (generation[index] === revision) frames[index].push(frame); };
    const finish = () => {
      if (generation[index] !== revision||holdRuntime) return;
      finishRuntime(index,provider);
    };
    if (provider) {
      const streamText = index === 2;
      const steps = providerTurn(provider, `${provider}-${revision}-`, streamText);
      let at = 300;
      for (const frame of steps) {
        later(() => publish(frame), at);
        const type = frame.update.update.sessionUpdate;
        // Give each running tool a visible interval between streamed text chunks.
        at += streamText && type === "tool_call" ? 850 : streamText && type === "agent_message_chunk" ? 180 : 420;
      }
      later(finish, at);
      return;
    }
    const thought = ["先检查输入。", "\n确认消息、思考与工具调用各自的状态。", "\n使用上游的文字与展开方式，不替换成应用诊断图标。"];
    thought.forEach((part, i) => later(() => publish(update("agent_thought_chunk", text(part))), 300 + i * 650));
    const message = "收到。这是验收环境的示例回复，没有调用模型或执行命令。你可以展开上面的工具调用，检查输出与复制按钮。";
    const chunks = message.match(/.{1,5}/gu) ?? [];
    chunks.forEach((part, i) => later(() => publish(update("agent_message_chunk", text(part))), 2500 + i * 180));
    later(finish, 2800 + chunks.length * 180);
  }
  const appUpdate: Omit<AppUpdateStatus, "received" | "total"> & {received:number;total:number|null} = {source:'direct',phase:'idle',current:'0.2.0',built_from:null,source_commit:null,available:null,
    notes:'',received:0,total:null,checked_at:null,failure:null,retry:undefined,blocked:[],companions:[],restart_required:false,
    preferences:{channel:'beta',automatic_check:true,automatic_download:true,install_on_start:false}};
  const resourcePreviews=new Map<string,string>();let resourceSequence=0;
  let updateMode='current';
  const attachmentEvents:Record<string,unknown>[]=[];
  const fileTransfers=new Map<string,{owner:string;into:string;state:string;progress:number;paths:string[]}>();let holdTransfers=false;
  const terminalSizes:Record<string,unknown>[]=[];
  let pollMode='ok';let uploadMode='ok';const sentPrompts:unknown[]=[];
  const controlCalls:Record<string,unknown>[]=[];
  let holdSettings=false,refuseSetting=false;const pendingSettings:(()=>void)[]=[];
  const applySetting=(apply:()=>void)=>{if(holdSettings)pendingSettings.push(apply);else apply();};
  return {
    dispose() { for(const url of resourcePreviews.values())URL.revokeObjectURL(url);resourcePreviews.clear();for (const timer of timers) clearTimeout(timer); timers.clear(); },
    request(path: string, body: Record<string, any> = {}): unknown {
      if(path==='__ai_preview/transfer-hold'){holdTransfers=body.hold===true;return true;}
      if(path==='__ai_preview/transfer-progress'){for(const job of fileTransfers.values())if(job.state==='transferring')job.progress=Number(body.fraction);return true;}
      if(path==='file_transfer'){
        const request=body.request,owner=String(request.kind)+':'+String(request.id),token=String(request.token);
        attachmentEvents.push({operation:'file_transfer',...request});
        if(request.operation==='begin'){
          if(fileTransfers.has(token)&&fileTransfers.get(token)!.owner!==owner)throw new Error('Fixture transfer owner mismatch');
          fileTransfers.set(token,{owner,into:request.into??'/preview/khor-drop',state:'queued',progress:0,paths:[]});return null;
        }
        const job=fileTransfers.get(token);if(!job||job.owner!==owner)throw new Error('Unknown fixture file transfer');
        if(request.operation==='cancel'){job.state='cancelled';return null;}
        if(request.operation==='progress')return {state:job.state,progress:job.progress};
        if(request.operation==='run'){
          if(job.state==='cancelled')throw new Error('Fixture transfer cancelled');
          job.state='transferring';job.paths=request.items.map((item:{path:string})=>job.into+'/'+item.path.split(/[\\/]/).pop());
          return new Promise((resolve,reject)=>{
            const tick=()=>{if(job.state==='cancelled'){reject(new Error('Fixture transfer cancelled'));return;}if(!holdTransfers)job.progress=Math.min(1,job.progress+.25);if(job.progress>=1){job.state='completed';resolve(job.paths);return;}const timer=setTimeout(()=>{timers.delete(timer);tick();},250);timers.add(timer);};tick();
          });
        }
        throw new Error('Unknown fixture transfer operation');
      }
      if(path==='__ai_preview/new-session-calls')return structuredClone(creationCalls);
      if(path==='open_shell'||path==='open_session'){
        creationCalls.push({operation:path,...structuredClone(body)});
        const receipt=body.token&&creationReceipts.get(String(body.token));if(receipt)return receipt;
        const home=devices.find(device=>device.name===body.machine||device.id===body.machine)||(!body.machine?devices.find(device=>device.me):undefined);
        if(!home?.hosts||home.paused)throw new FixtureRefusal('Machine unavailable');
        const cwd=String(path==='open_shell'?body.cwd:body.dir);if(!cwd||cwd==='undefined')throw new FixtureRefusal('Directory required');
        const kind=path==='open_shell'?'shell':'gui',id=kind+'/lab-created-'+(createdSessions.size+1);
        createdSessions.set(id,{id,kind,title:String(body.title||cwd.split(/[\\/]/).filter(Boolean).pop()||'Shell'),cwd,home,agent:String(body.agent||'shell'),at_ms:Date.now()});
        if(body.token)creationReceipts.set(String(body.token),id);
        if(kind==='gui'){
          importFrames.set(id,[boot()]);
          snapshotReaders.set(id,canonicalChatFixture({projectTurns:projectFixtureTurns,ids:[id],bindingPrefix:'import-fixture',takeFrames:()=>importFrames.get(id)?.splice(0)??[]}));
        }
        return id;
      }
      if(path==='session_content'&&String(body.id).startsWith('observe/lab-watch-legacy-')&&!snapshotReaders.has(String(body.id))){
        const id=String(body.id);importFrames.set(id,[boot(),update('agent_message_chunk',text('正在检查后台任务的执行结果。'))]);
        snapshotReaders.set(id,canonicalChatFixture({projectTurns:projectFixtureTurns,ids:[id],bindingPrefix:'import-fixture',takeFrames:()=>importFrames.get(id)?.splice(0)??[]}));
      }
      if(path==='follow_observation')return imports.request(imports.rows().find(row=>row.id===String(body.id))?.home??device.id,{kind:'follow',id:String(body.id)});
      if(path==='session_import'){
        const reply=imports.request(String(body.home),body.action);
        if((reply.kind==='imported'||reply.kind==='observed'||reply.kind==='previewed')&&!snapshotReaders.has(reply.id)){
          const id=reply.id;
          const messages:Record<string,string>={'original-a':'撤销和重做的浏览器测试已通过。','original-b':'准备整理另一个项目的目录。','external-running':'正在检查后台任务的执行结果。','legacy-readonly':'正在检查后台任务的执行结果。'};
          importFrames.set(id,[boot(),update('user_message_chunk',text('保留已有的项目上下文。')),update('agent_message_chunk',text(messages[body.action.native_id]??'已加载自定义智能体上下文。'))]);
          snapshotReaders.set(id,canonicalChatFixture({projectTurns:projectFixtureTurns,ids:[id],bindingPrefix:'import-fixture',takeFrames:()=>importFrames.get(id)?.splice(0)??[]}));
        }
        return reply;
      }
      if(snapshotReaders.has(String(body.id))){
        const id=String(body.id);
        if(path==='session_content'){const observing=imports.rows().some(row=>row.id===id&&row.intent==='observe');return {kind:'available',binding:'import-fixture:'+id,following:observing,read_refresh:observing||undefined,capture:null};}
        if(path==='chat_say'){importFrames.get(id)?.push(update('user_message_chunk',text(String(body.text))),update('agent_message_chunk',text('此回复只属于新分支。')));return null;}
        const projected=snapshotReaders.get(id)!.answer(path,body);
        if(projected){try{return structuredClone(projected.value);}finally{projected.finish?.();}}
      }
      const accountAnswer=accountWorld.route(path,body);if(accountAnswer)return accountAnswer.answer;
      if(path==='__ai_preview/import-calls')return imports.calls;
      if (path === '__ai_preview/reset') {
          // Server-backed Lab uses one fixture across isolated browser contexts.
          // Reset the synthetic backend as well as the client-facing settings.
          for(const id of createdSessions.keys()){importFrames.delete(id);snapshotReaders.delete(id);}
          createdSessions.clear();creationReceipts.clear();creationCalls.length=0;savedLaunches.clear();
          editorRevisions.clear();
          editorReceipts.clear();
          readVersions.clear();
          sessionOverrides.clear();
          try {
            localStorage.removeItem(editorDiskKey);
            localStorage.removeItem('khor.lab.read-server');
          } catch { /* Server fixture has no browser storage. */ }
          accountWorld.reset();jobs.clear();
          network = networkSettingsFixture();
          settingsValues={...settingsProfile};try { localStorage.removeItem(settingsKey); } catch { /* Server fixture has no browser storage. */ }
          holdSettings=false;refuseSetting=false;pendingSettings.length=0;
          failAcpSetup=false;acpSetupCalls.length=0;
          controlCalls.length=0;
          for (const timer of timers) clearTimeout(timer); timers.clear(); streaming.clear(); khorRunning=false; khorApproval=null; khorAnswers.length=0; generation.fill(0);
          preferences.splice(0,preferences.length,...structuredClone(initialPreferences));
          commandUpdates=structuredClone(initialCommandUpdates);
          modelConfig={home:device.id,account:account.id,model:account.default_model,options:{thought_level:"medium",auto_compaction:true}};
          frames = ids.map((_, i) => sampleWithSettings(i));
          canonical = makeCanonical();
          khorStartedAt=Date.now()-2000;khorEndedAt=Date.now();khorModel=modelConfig.model;khorUpdates = [...khorReplay];
        return true;
      }
      if(path==='__ai_preview/poll-mode'){pollMode=String(body.mode??'ok');return pollMode;}
      if(path==='__ai_preview/poll-state')return pollMode;
      if(path==='__ai_preview/upload-mode'){uploadMode=String(body.mode??'ok');return uploadMode;}
      if(path==='__ai_preview/upload-state')return uploadMode;
      if(path==='__ai_preview/runtime-hold'){holdRuntime=body.hold===true;return true;}
      if(path==='__ai_preview/settings-clamp'){clampSettings=body.clamp===true;return true;}
      if(path==='__ai_preview/runtime-finish'){const index=ids.indexOf(String(body.id));generation[index]++;finishRuntime(index);return true;}
      if(path==='__ai_preview/input-outcome'){runtimeOutcome=String(body.outcome);return true;}
      if(path==='__ai_preview/says')return structuredClone(sentPrompts);
      if(path==='__ai_preview/control-calls')return structuredClone(controlCalls);
      if(path==='__ai_preview/settings-hold'){
        holdSettings=body.hold===true;
        if(!holdSettings)for(const apply of pendingSettings.splice(0))apply();
        return {pending:pendingSettings.length};
      }
      if(path==='__ai_preview/settings-pending')return pendingSettings.length;
      if(path==='__ai_preview/settings-refuse'){refuseSetting=body.refuse===true;return true;}
      if(path==='__ai_preview/attachment-events')return structuredClone(attachmentEvents);
      if(path==='__ai_preview/terminal-sizes')return structuredClone(terminalSizes);
      if(['chat_put','upload','term_drop_stage','term_drop_stage_into'].includes(path)){
        attachmentEvents.push({operation:path,...body});
        const base=path==='term_drop_stage_into'?String(body.folder)+'/':path.startsWith('term_drop_')?'/preview/staging/':String(body.into??'/preview/khor-drop')+'/';
        return base+String(body.name??body.path??'attachment');
      }
      if(path==='term_drop_folder'){attachmentEvents.push({operation:path,...body});return '/preview/staging/'+String(body.name);}
      if(path==='term_drop_forget'){attachmentEvents.push({operation:path,...body});return null;}
      if(path==='chat_put_paths'){
        attachmentEvents.push({operation:path,...body});
        return body.paths.map((path:string)=>String(body.into??'/preview/khor-drop')+'/'+path.split('/').pop());
      }
      if (path === '__ai_preview/acp-setup') {failAcpSetup=body.fail===true;return true;}
      if (path === '__ai_preview/acp-setup-calls') return structuredClone(acpSetupCalls);
      if (pairing.handles(path)) return structuredClone(pairing.request(path, body));
      if(path==='__ai_preview/resource-state')return {active:resourcePreviews.size};
      if(path==='file_resource_open') {
        // This fixture is also constructed by the Node quality preview bridge.
        // DOM/blob resources belong to the browser-side App Lab only.
        if(typeof document==='undefined')throw new FixtureRefusal('Open media in the frontend App Lab browser');
        const version=document.querySelector<HTMLMetaElement>('meta[name="khor-lab-version"]')?.content;
        const resourceBase=location.origin+(version?'/versions/'+version:'')+'/assets/preview-fixtures/media/';
        const name=String(body.path).split('/').pop();
        if(!['preview.html','clip.mp4','audio.wav'].includes(name??''))throw new FixtureRefusal('No browser resource fixture for this file');
        const id='lab-resource-'+ ++resourceSequence;
        let url=resourceBase+name;
        if(typeof body.html==='string'){
          const document=new DOMParser().parseFromString(body.html,'text/html');
          const base=document.createElement('base');base.href=resourceBase;document.head.prepend(base);
          url=URL.createObjectURL(new Blob(['<!doctype html>'+document.documentElement.outerHTML],{type:'text/html'}));
        }
        resourcePreviews.set(id,url);return {id,url};
      }
      if(path==='file_resource_touch'){if(!resourcePreviews.has(String(body.id)))throw new FixtureRefusal('File preview has closed');return null;}
      if(path==='file_resource_close'){const url=resourcePreviews.get(String(body.id));if(url)URL.revokeObjectURL(url);resourcePreviews.delete(String(body.id));return null;}
      if(path==='preview' && typeof document!=='undefined'){
        const file=officeFixtures.find(file=>String(body.path).endsWith('/'+file));
        if(file)return officeFixturePreview(file,body.officeBytes===true);
        const visual=visualFixtures.find(file=>String(body.path).endsWith('/'+file));
        if(visual)return visualFixturePreview(visual);
      }
      if (navigation.handles(path)) return structuredClone(navigation.request(path, body));
      if (path === 'face_note') return null;
      if (terminal && (body.id === 'shell/layout-lab'||createdSessions.get(String(body.id))?.kind==='shell') && path === 'attachment_begin' && body.kind === 'terminal') {
        const lease = 'terminal-fixture-' + ++terminalLeaseNumber;
        terminalLeases.add(lease);
        return lease;
      }
      if (terminal && (body.id === 'shell/layout-lab'||createdSessions.get(String(body.id))?.kind==='shell') && path.startsWith('term_')) {
        if (path === 'term_ended') return null;
        if (!terminalLeases.has(body.lease)) throw new Error('Unknown fixture terminal attachment');
        if (path === 'term_leave') terminalLeases.delete(body.lease);
        if(path==='term_drop'||path==='term_drop_items'){
          attachmentEvents.push({operation:path,...body});
          const paths=body.paths??body.items.map((item:{path:string})=>item.path);
          return {landed:paths.map((path:string)=>String(body.into??'/preview/khor-drop')+'/'+path.split('/').pop()),miss:null};
        }
        if(path==='term_drop_progress')return 1;
        if(path==='term_resize')terminalSizes.push({...body});
        const screen = '\x1b[2J\x1b[Hkhor / layout-lab\r\n\r\n$ git status --short\r\n  clean working tree\r\n\r\nIsolated terminal: input is not executed.\r\npreview % ';
        return path === 'term_attach' ? {bytes: btoa(screen), seq: 1}
          : ['term_stream', 'term_wait'].includes(path) ? {bytes: '', seq: 1, gone: false, reset: false, stall: null} : null;
      }
      if(path==='history_turns')historyStats.turnPages++;
      if(path==='history_page'){
        historyStats.pages++;if(body.newer)historyStats.forward++;else historyStats.backward++;
        historyStats.last=[...historyStats.last,{cursor:body.cursor,newer:!!body.newer}].slice(-16);
      }
      const projected = canonical.answer(path, body);
      if (projected !== null) {
        try { return structuredClone(projected.value); } finally { projected.finish?.(); }
      }
        const index = Math.max(0, ids.indexOf(String(body.id)));
        let answer: unknown = null;
        switch (path) {
          case "__ai_preview/history-stats":answer=historyStats;break;
          case "__ai_preview/notification-ready":answer=notices.ready;break;
          case "__ai_preview/notification":answer=notices.trigger(body.burst===true);break;
          case "__ai_preview/khor-approval":khorEpoch++;khorRunning=body.pending!==false;khorApproval=body.pending===false?null:{id:`approval-${++jobCounter}`,tool:"close",arguments:JSON.stringify({session:"fixture-session",machine:"临时测试设备"})};answer=khorApproval;break;
          case "__ai_preview/khor-long": khorUpdates = [...khorReplay, JSON.stringify({ sessionUpdate: "agent_message_chunk", ...text(String(body.text ?? "")) })]; answer = true; break;
          case "__ai_preview/khor-answers":answer=khorAnswers;break;
          case "__ai_preview/acp": {
            const incoming=Array.isArray(body.frames)?body.frames:[];
            for(const frame of incoming)if(frame.kind==='note'&&frame.update?.update?.sessionUpdate==='available_commands_update')commandUpdates[index]=structuredClone(frame);
            frames[index].push(...incoming);answer=true;break;
          }
          case "__ai_preview/answers":answer=interactionAnswers;break;
          case "chat_respond":interactionAnswers.push(body);frames[index].push({kind:'elicit_answered',ask:body.ask,response:{action:'accept'}});break;
          case "chat_control":{
            controlCalls.push(structuredClone(body));
            if(body.operation==='input_capabilities'){frames[index].push({kind:'control_result',token:body.token,operation:body.operation,data:{inputDelivery:true,steering:true},error:null});}
            else if(body.operation==='input_cancel'||body.operation==='input_edit'){
              const queue=runtimeQueues.get(index)??[],at=queue.findIndex(input=>input.token===body.payload?.token);
              if(at>=0){const [input]=queue.splice(at,1);inputReceipt(index,input.token,body.operation==='input_edit'?'editing':'discarded');inputSnapshot(index);}
              else frames[index].push({kind:'control_result',token:body.token,operation:body.operation,data:null,error:'This input is no longer queued'});
            }else if(body.operation==='set_option'||body.operation==='set_mode'){
              const refused=refuseSetting;
              applySetting(()=>{
                if(!refused){const payload=body.payload??{};
                  if(body.operation==='set_mode')preferences[index].modes.currentModeId=String(payload.mode);
                  else if(!clampSettings)applyOption(index,payload.option,payload.value);
                  frames[index].push({kind:'settings',settings:structuredClone(sessionSettings(index))});
                }
                frames[index].push({kind:'control_result',token:body.token,operation:body.operation,data:null,error:refused?'setting-refused':null});
              });
            }else frames[index].push({kind:'control_result',token:body.token,operation:body.operation,data:{},error:null});break;
          }
          case '__ai_preview/session-state': {
            const before = sessionOverrides.get(String(body.id));
            if (before?.word !== body.word) sessionOverrides.set(String(body.id), {word:String(body.word),at_ms:Date.now()});
            answer = true; break;
          }
          case 'session_drafts': answer = [...editorRevisions.values()]; break;
          case 'session_draft_edit': {
            const revision = body.revision;
            if (!editorReceipts.has(revision.id)) {
              for (const parent of body.parents) editorRevisions.delete(parent);
              if (revision.text) editorRevisions.set(revision.id, revision);
              editorReceipts.add(revision.id);
              try { localStorage.setItem(editorDiskKey, JSON.stringify({rows:[...editorRevisions],receipts:[...editorReceipts]})); } catch { /* Server fixture retains its own memory. */ }
            }
            answer = [...editorRevisions.values()]; break;
          }
          case "sessions": {
            const rows: SessionRow[] = ids.map((id, i) => ({id, kind: i === 4 ? 'broadcast' : 'gui', title: options.longHistory&&i===0?'长对话历史 · 240轮':options.dsh&&i===3?'DeepSeek Harness · 文件校验':options.claudeCode&&i===0?'Claude Code · 工具与测试':titles[i],
              activity: [], observation_owner: options.notices||options.noticeBurst?null:device.id, content_locator: null, imported: false, quiet: false,
              word: streaming.has(i) ? 'busy' : i===1 ? 'blocked' : 'idle', at_ms: previewAt-i*45_000, unread:i===1 ? 3 : 0, source: null, pinned:i===0,
              stale: false, category: i === 4 ? 'khor' : i === 3 ? options.dsh?'dsh':'codex' : 'claude', group: '', face: devices[i%Math.max(1,devices.length)]?.face??null,
              hosted: true, can_control: true, attachable: false, dead: false, last: '隔离示例 · 不连接真实智能体',
              via: null, via_face: null, home: devices[i%Math.max(1,devices.length)]?.name??device.name, execution_home: devices[i%Math.max(1,devices.length)]?.id??device.id, place:labRoot(devices[i%Math.max(1,devices.length)])+'/project', doing: null, mux: false, ended: null}));
            if (terminal) rows.push({...rows[0], id: 'shell/layout-lab', kind: 'shell', title: '终端 · 布局试验',
              category: 'shell', activity:[], pinned:false, attachable: true, last: '隔离终端示例'});
            for(const imported of imports.rows())rows.push({...rows[0],id:imported.id,title:imported.title,kind:imported.intent==='observe'?'observe':'gui',category:imported.agent,content_locator:'import-locator:'+imported.id,observation_owner:imported.home,imported:imported.intent==='import',can_control:imported.intent!=='observe',hosted:imported.intent!=='observe',pinned:false,unread:0,last:'导入的历史会话',execution_home:imported.home});
            for(const session of createdSessions.values())rows.push({...rows[0],id:session.id,title:session.title,kind:session.kind,category:session.agent,place:session.cwd,home:session.home.name,execution_home:session.home.id,face:session.home.face,at_ms:session.at_ms,pinned:false,unread:0,word:'idle',attachable:session.kind==='shell',last:'隔离新建会话 · 不执行命令'});
            const visible = notices.snapshot(devices.length ? rows : []);
            for (const row of visible) {
              Object.assign(row, sessionOverrides.get(row.id) ?? {});
              const prefix = row.id.startsWith('wide/') ? 'khor:' : 'gui:';
              const draft = [...editorRevisions.values()].filter(revision => revision.key === prefix + row.id).sort((a,b) => b.at_ms-a.at_ms)[0];
              if (draft) row.draft = draft.text;
              if ((readVersions.get(row.id) ?? -1) >= row.at_ms) row.unread = 0;
              row.group = row.pinned ? 'pin' : body.by === 'category' ? 'cat:'+(row.category??'') : body.by === 'device' ? 'dev:'+row.home : body.by === 'state' ? 'state:'+(row.word??'') : body.by === 'place' ? 'at:'+(row.place??'') : '';
            }
            const rank = (row: SessionRow) => Math.min(labSessionAttention[row.word??'unknown'], row.draft ? labSessionAttention.draft : Infinity);
            const attentionAt = (row: SessionRow) => Math.max(row.at_ms,...[...editorRevisions.values()].filter(revision => revision.key.endsWith(':'+row.id)).map(revision => revision.at_ms));
            visible.sort((a,b) => Number(b.pinned)-Number(a.pinned) || rank(a)-rank(b) || attentionAt(b)-attentionAt(a) || a.id.localeCompare(b.id));
            visible.forEach((row,index) => row.attention_order=index);
            const groupOrder = new Map<string,number>();
            for(const row of visible)if(!groupOrder.has(row.group))groupOrder.set(row.group,groupOrder.size);
            answer = visible.sort((a,b) => groupOrder.get(a.group)!-groupOrder.get(b.group)!);

            break;
          }
          case 'session_recovery': answer = {id: body.id, home: device.id, current_run: 'fixture-live', next_attempt_epoch: null,
            execution: 'live', action: 'join', native: null, previous: null, reason: null}; break;
          case 'sync_now': answer = []; break;
          case 'day_strips': case 'page_icons': answer = {}; break;
          case 'face_here': break;
          case "devices": answer = [...devices].sort((a, b) => Number(b.pinned) - Number(a.pinned)); break;
          case "pin_device": {
            const row = devices.find(device => device.name === body.machine);
            if (!row) throw new FixtureRefusal('Machine not found');
            row.pinned = body.on === true;
            break;
          }
          case "pending_list": answer = {rows:[],holds:false} satisfies Waiting; break;
          case "machine_log": answer = { messages: [khorReceipt()], broken: 0 }; break;
          case "khor_agent": answer = agentAction(body); break;
          case "console_catalog": answer = []; break;
          case "launch_presets": answer = [...savedLaunches.values()]; break;
          case "launch_preset_save": savedLaunches.set(body.preset.id,structuredClone(body.preset));answer=[...savedLaunches.values()];break;
          case "launch_preset_delete": savedLaunches.delete(body.id);answer=[...savedLaunches.values()];break;
          case "chat_set_mode": applySetting(()=>{preferences[index].modes.currentModeId=String(body.mode);frames[index].push({kind:'settings',settings:structuredClone(preferences[index])});});break;
          case "chat_set_option": {
            applySetting(()=>{
            applyOption(index,body.option,body.value);
            frames[index].push({kind:'settings',settings:structuredClone(preferences[index])});});break;
          }
          case "chat_answer": later(() => frames[index].push({ kind: "answered", ask: body.ask, option: body.option }, update("agent_message_chunk", text(body.option === "deny" ? "已取消。这次预览没有执行任何系统操作。" : "已确认。此处仅演示确认状态，不执行系统操作。"))), 900); break;
          case "chat_say": {
            sentPrompts.push(structuredClone(body));
            if(body.delivery){
              if(typeof body.token!=='string'||typeof body.text!=='string')throw new FixtureRefusal('Runtime input requires a token and text');
              const input:RuntimeInput={...structuredClone(body),token:body.token,text:body.text};
              if(body.delivery==='steer'&&runtimeOutcome==='unconfirmed'){inputReceipt(index,body.token,'unconfirmed');break;}
              if(body.delivery==='steer'&&runtimeOutcome==='injected'&&streaming.has(index)&&!String(body.text).trimStart().startsWith('/'))insertRuntime(index,input,'injected');
              else {const queue=runtimeQueues.get(index)??[];queue.push(input);runtimeQueues.set(index,queue);inputReceipt(index,body.token,'queued');inputSnapshot(index);}
              break;
            }
            const provider = index === 3 && !options.dsh ? "codex"
              : index === 2 || (index === 0 && options.claudeCode) ? "claude" : undefined;
            if (provider && !streaming.has(index)) {
              const prompt = String(body.text ?? "");
              frames[index].push(update("user_message_chunk", text(prompt)));
              for (const [mimeType, data] of body.images ?? []) {
                frames[index].push(update("user_message_chunk", { content: { type: "image", mimeType, data } }));
              }
              for (const [name, content] of body.files ?? []) {
                frames[index].push(update("user_message_chunk", { content: { type: "resource", resource: { uri: `file://${name}`, text: content } } }));
              }
              if (typeof body.token === "string") frames[index].push({
                kind: "prompt_recorded", turn: `${provider}-${generation[index] + 1}`, token: body.token,
                start: 0, end: new TextEncoder().encode(prompt).length,
              });
            }
            if (typeof body.token === "string") frames[index].push({ kind: "send_committed", token: body.token });
            run(index, provider);
            break;
          }
          case "chat_stop": generation[index]++; streaming.delete(index);for(const input of runtimeQueues.get(index)??[])inputReceipt(index,input.token,'cancelled');runtimeQueues.delete(index);inputSnapshot(index);frames[index].push({ kind: "turn", stop: "Cancelled" }); break;
          // Explicit no-PIN fixture facts; a failed read never unlocks production.
          case "lock_state": answer = {on: false, has_pin: false, timeout_min: 0, timeouts: [0, 1, 5, 15, 60], pin_min: 6, system_door: false}; break;
          case "quota_board": answer = quota; break;
          case "usage": answer = typeof body.home === "string"
            ? {home: body.home, usage: labUsage(), age_ms: 0}
            : labUsage(); break;
          case "quota": answer = { quota:quota[0] ? {windows:quota[0].reading.windows,as_of:null,plan:'Max 20x',credits:null,fill:.36,source:'lab',limit_reached:false} : null,trouble:null }; break;
          case "agent_fleet": answer = { runner: null, agents: [] }; break;
          case "agents": answer = [{name:'codex-acp',command:'npx -y @agentclientprotocol/codex-acp@2.2.2',registered:false},
            {name:'dsh',command:'dsh --profile acp',registered:false},
            {name:'claude-acp',command:'npx -y @agentclientprotocol/claude-agent-acp@0.94.0',registered:false},
            {name:'reviewer-acp',command:'reviewer',registered:true}];break;
          case "about": answer=labAbout;break;
          case '__ai_preview/update-mode': updateMode=String(body.mode??'current');answer=true;break;
          case 'app_update_status': answer=appUpdate;break;
          case 'app_update_check':
            if(updateMode==='offline')throw new FixtureRefusal('Lab: update service is unavailable');
            appUpdate.checked_at=new Date().toISOString();appUpdate.failure=null;appUpdate.retry=undefined;
            appUpdate.phase=updateMode==='available'?'available':'idle';
            appUpdate.available=updateMode==='available'?'v0.2.1':null;answer=appUpdate;break;
          case 'app_update_preferences': appUpdate.preferences={...appUpdate.preferences,...body.preferences};answer=appUpdate;break;
          case 'app_update_download': appUpdate.phase='ready';answer=appUpdate;break;
          case 'app_update_companions': answer=appUpdate;break;
          case 'app_update_install': throw new FixtureRefusal('Lab does not install applications');
          case "relays": answer=network.relays();break;
          case "network_settings": answer=network.settings();break;
          case "set_network_policy": answer=network.setPolicy(body.policy as NetworkPolicy);break;
          case "set_relays": answer=network.setRelays(body.relays as RelayWant[]);break;
          case "set_preferred_relay": answer=network.setPreferred(typeof body.url === "string" ? body.url : null);break;
          case "import_network_profile": answer=network.importProfile(String(body.input));break;
          case "road_share": answer=labRoadShare;break;
          case "doctor": answer=labDoctor;break;
          case "config": answer = settingsRows(); break;
          case "set_config": {
            const row = settingsRows().find(row => row.name === body.name);
            if(!row?.choices.some(choice => choice.value === body.value))throw new Error('Invalid Lab setting');
            settingsValues[body.name] = body.value;
            try { localStorage.setItem(settingsKey,JSON.stringify(settingsValues)); } catch { /* Server fixture keeps its values in memory. */ }
            answer=settingsRows();break;
          }
          case "dir_pins": case "web_pins": answer = []; break;
          case "seen_snapshot": break;
          case "seen": case "session_seen":
            readVersions.set(String(body.id), Math.max(readVersions.get(String(body.id)) ?? -1, Number(body.at_ms)));
            try { localStorage.setItem('khor.lab.read-server',JSON.stringify([...readVersions])); } catch { /* In-memory server. */ }
            break;
          default: throw new Error(`Lab fixture does not implement ${path}`);
        }
      return structuredClone(answer);
    },
  };
}
