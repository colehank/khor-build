import {routeCanonicalChat} from './fixtures/canonical-chat-routes.mjs';
// Production App / ChatView, with only the bridge replaced. No test UI.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { StringDecoder } from "node:string_decoder";
import { mkdirSync, writeFileSync } from "node:fs";
import { fileURLToPath, pathToFileURL } from "node:url";
import { build } from "esbuild";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { checkRelationalStyles } from "./fixtures/relational-styles.mjs";
import { chromium } from "playwright-core";

const gui = fileURLToPath(new URL("..", import.meta.url));
const port = Number(process.env.AI_ELEMENTS_PORT ?? 23772);
const out = process.env.AI_ELEMENTS_OUT ?? join(tmpdir(), `khor-ai-elements-${process.pid}`);
mkdirSync(out, { recursive: true });
const modelFile = join(out, "agent-diff.mjs");
await build({ entryPoints: [join(gui, "src/lib/agent-diff.ts")], outfile: modelFile, bundle: true, platform: "node", format: "esm", logLevel: "silent" });
const { agentDiff, agentDiffContext, agentPatch } = await import(pathToFileURL(modelFile).href);
const patch = agentPatch("@@ -12,2 +20,2 @@\n shared\n-old\n+new\n\\ No newline at end of file\n");
assert.equal(patch.find((r) => r.kind === "removed").before, 13);
assert.equal(patch.find((r) => r.kind === "added").after, 21);
assert.equal(patch.find((r) => r.kind === "added").noNewline, true);
const projectorFile = join(out, "acp-view.mjs");
await build({ entryPoints: [join(gui, "src/lib/acp-view.ts")], outfile: projectorFile, bundle: true, platform: "node", format: "esm", logLevel: "silent" });
const { projectAcp } = await import(pathToFileURL(projectorFile).href);
const encoded = (values) => values.map(JSON.stringify);
const editStart = { sessionUpdate: "tool_call", toolCallId: "edit", title: "Edit file", kind: "edit", status: "in_progress", content: [{ type: "diff", path: "/work/file", oldText: "old", newText: "new" }] };
const projected = projectAcp(encoded([editStart, { sessionUpdate: "tool_call_update", toolCallId: "edit", status: "completed", content: [{ type: "content", content: { type: "text", text: "done" } }, { type: "content", content: { type: "text", text: "second result" } }] }]));
assert.equal(projected.items[0].diff.next, "new", "Claude's reported edit remains a transcript artifact with its result");
assert.equal(projected.items[0].out, "done\nsecond result", "all result text blocks survive");
assert.equal(projectAcp(encoded([editStart, { sessionUpdate: "tool_call_update", toolCallId: "edit", content: [] }])).items[0].diff, null, "explicit ACP clear removes earlier content artifacts");
const toolMedia=projectAcp(encoded([editStart,{sessionUpdate:'tool_call_update',toolCallId:'edit',status:'completed',content:[{type:'content',content:{type:'image',mimeType:'image/png',data:'aW1hZ2U='}},{type:'content',content:{type:'resource',resource:{uri:'attachment:document',mimeType:'application/pdf',blob:'cGRm'}}}]}])).items[0];
assert.equal(toolMedia.status,'completed');assert.equal(toolMedia.media.length,2);
assert.equal(toolMedia.media[0].data,'aW1hZ2U=');assert.equal(toolMedia.media[1].mime,'application/pdf');
const clearedMedia=projectAcp(encoded([editStart,{sessionUpdate:'tool_call_update',toolCallId:'edit',content:[{type:'content',content:{type:'image',mimeType:'image/png',data:'aW1hZ2U='}}]},{sessionUpdate:'tool_call_update',toolCallId:'edit',content:[]}])).items[0];
assert.equal(clearedMedia.media.length,0,'Explicit clears retire tool media with the same owner');
const codexPatch = { path: "/work/file", diff: "@@ -12 +12 @@\n-old\n+new" };
const native = projectAcp(encoded([{ ...editStart, content: [] }, { sessionUpdate: "tool_call_update", toolCallId: "edit", status: "completed", rawOutput: { changes: [codexPatch] }, locations: [{ path: "/work/file" }] }]));
assert.equal(native.items[0].patches[0].text, codexPatch.diff);
assert.equal(native.items[0].diff, null, "a Codex patch is not a fabricated complete file");
assert.equal(native.items[0].where[0], "/work/file");
const codexShell = (actions, kind = "execute") => ({
  sessionUpdate: "tool_call", toolCallId: "command", title: "bash", kind,
  rawInput: { command: "sed -n '1,8p' README.md" },
  rawOutput: { type: "commandExecution", commandActions: actions },
});
const [codexRead] = projectAcp(encoded([
  codexShell([{ type: "read", name: "README.md" }]),
  { sessionUpdate: "tool_call_update", toolCallId: "command", content: [] },
])).items;
assert.deepEqual(codexRead.commandAction, { type: "read", subject: "README.md" });
assert.equal(codexRead.raw.command, "sed -n '1,8p' README.md", "the underlying shell command remains in the details");
for (const action of [{ type: "listFiles", path: "src" }, { type: "search", query: "history" }]) {
  assert.equal(projectAcp(encoded([codexShell([action])])).items[0].commandAction.type, action.type);
}
assert.equal(projectAcp(encoded([codexShell([{ type: "read" }, { type: "unknown" }])])).items[0].commandAction, undefined);
assert.equal(projectAcp(encoded([codexShell([{ type: "search" }], "edit")])).items[0].commandAction, undefined);
assert.deepEqual(projectAcp(["bad-json", "null", "{}"]), { items: [], plan: [] });
for (const [before, after] of [
  ["a\nx\nz\n", "a\ny\nz\n"], ["a\n", "a\nx\n"], [null, "new file\n"], ["old\n", ""],
  ["same\n", "same\n"], ["a", "a\n"], ["a\n", "a"], ["a\r\nb\r\n", "a\nb\n"],
  ["a\na\nb\na", "a\nb\na\na"], ["\n\n", "\n"],
]) {
  const rows = agentDiff(before, after);
  const normalized = (s) => (s ?? "").replace(/\r\n/g, "\n").replace(/\n$/, "");
  assert.equal(rows.filter((r) => r.kind !== "added").map((r) => r.text).join("\n"), normalized(before), "diff reconstructs original lines");
  assert.equal(rows.filter((r) => r.kind !== "removed").map((r) => r.text).join("\n"), normalized(after), "diff reconstructs resulting lines");
  for (const kind of ["before", "after"]) assert.deepEqual(rows.map((r) => r[kind]).filter((n) => n !== null), Array.from({ length: rows.filter((r) => r[kind] !== null).length }, (_, n) => n + 1), "old and new line numbers are independently continuous");
}
const shared = Array.from({ length: 40 }, (_, n) => `const value${n} = ${n};`);
const contextual = agentDiff(shared.join("\n"), shared.map((s, n) => n === 18 ? "const value18 = 99;" : s).join("\n"));
assert.equal(contextual.filter((r) => r.kind === "removed").length, 1);
assert.equal(contextual.filter((r) => r.kind === "added").length, 1);
const gaps = agentDiffContext(contextual, new Set()).filter((r) => r.kind === "gap");
assert.equal(gaps.length, 2, "long unchanged runs collapse around real changes");
assert.deepEqual(agentDiffContext(contextual, new Set(gaps.map((r) => r.at))), contextual, "revealing gaps recovers every line");
assert.deepEqual(agentDiffContext(contextual, new Set(), true), contextual, "full view preserves all lines");
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const note = (sessionUpdate, rest) => ({ kind: "note", update: { update: { sessionUpdate, ...rest } } });
const thought = (text) => note("agent_thought_chunk", { content: { type: "text", text } });
const longPath = `/work/${"nested-project/".repeat(12)}src/session.ts`;
const messageTime = Date.UTC(2026, 10, 28, 9, 14);
const history = (sessionUpdate, rest) => ({ ...note(sessionUpdate, rest), at_ms: messageTime });
const commentary = { "io.khor.message": { source: "codex-app-server", kind: "commentary" } };
const reviewFrames = () => [
  history("user_message_chunk", { content: { type: "text", text: "修一下工作区里的撤销快捷键，切换文件后也要保留编辑状态。" } }),
  history("agent_message_chunk", { _meta: commentary, content: { type: "text", text: "我先检查编辑器的快捷键绑定和文件切换时的状态保存。" } }),
  history("agent_thought_chunk", { content: { type: "text", text: "撤销应当由当前编辑器处理。先确认系统快捷键有没有被全局菜单截获，再检查每个文件的历史是否独立保存。" } }),
  history("tool_call", { toolCallId: "review-read", title: "Read /work/khor/apps/gui/src/components/CodeEditor.tsx", kind: "read", status: "completed", rawInput: { file_path: "/work/khor/apps/gui/src/components/CodeEditor.tsx" } }),
  history("tool_call", { toolCallId: "review-search", title: "检查全局快捷键与编辑器焦点", kind: "search", status: "completed", rawInput: { pattern: "Mod-z|historyKeymap", path: "/work/khor/apps/gui/src" }, content: [{ type: "content", content: { type: "text", text: "CodeEditor.tsx: historyKeymap\nnative_edit.rs: focused editor dispatch" } }] }),
  history("tool_call", { toolCallId: "review-edit", title: "Edit /work/khor/apps/gui/src/components/CodeEditor.tsx", kind: "edit", status: "completed", rawInput: { file_path: "/work/khor/apps/gui/src/components/CodeEditor.tsx" }, content: [{ type: "diff", path: "/work/khor/apps/gui/src/components/CodeEditor.tsx", oldText: "const extensions = [\n  defaultKeymap,\n  languageSupport,\n];", newText: "const extensions = [\n  history(),\n  keymap.of([...historyKeymap, ...defaultKeymap]),\n  languageSupport,\n];" }] }),
  history("tool_call", { toolCallId: "review-test", title: "编辑历史回归通过", kind: "execute", status: "completed", rawInput: { command: "npm run editor-history" }, content: [{ type: "content", content: { type: "text", text: "Undo / redo passed\nHistory retained across file switches\nNo cross-file history changes" } }] }),
  history("agent_message_chunk", { content: { type: "text", text: "快捷键和编辑历史已经接好。\n\n- **⌘Z / ⇧⌘Z** 交给当前编辑器处理\n- 切换文件后，撤销和重做历史各自保留\n- 预览与源码切换不会重置历史\n\n浏览器回归已通过，接下来检查 Mac 原生窗口中的系统菜单。" } }),
  { kind: "ask", ask: 99, title: "打开独立的 Mac 测试窗口，验证系统菜单的撤销与重做？", options: [["allow-once", "本次允许"], ["deny", "暂不运行"]] },
];
const results = [];
// Reduced-motion-only coverage previously hid a two-second disclosure animation.
async function checkDisclosureMotion(page, trigger) {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  if (await trigger.getAttribute("aria-expanded") !== "true") await trigger.click();
  // The button can commit before Radix mounts the controlled content.
  // Require both states on this trigger within the existing transition budget.
  const expanded = trigger.and(page.locator('[aria-expanded="true"][aria-controls]'));
  await expanded.waitFor({ timeout: 700 });
  const id = await expanded.getAttribute("aria-controls");
  assert(id, "expanded disclosure exposes its content relationship");
  const content = page.locator(`[id="${id}"]`);
  const checkDuration = async () => {
    const timing = await content.evaluate((el) => {
      const s = getComputedStyle(el);
      return { name: s.animationName, durations: s.animationDuration.split(",").map((v) => Number.parseFloat(v) * (v.trim().endsWith("ms") ? 1 : 1000)) };
    });
    assert(timing.durations.every((ms) => ms <= 200), `disclosure must finish within 200 ms: ${JSON.stringify(timing)}`);
  };
  if (await trigger.getAttribute("aria-expanded") === "true") {
    await trigger.click();
    if (await content.count()) await checkDuration();
    await content.waitFor({ state: "hidden", timeout: 700 });
  }
  await trigger.click();
  await content.waitFor();
  await checkDuration();
  await page.waitForFunction((id) => {
    const el = document.getElementById(id);
    return el && el.getAnimations().every((a) => a.playState === "finished");
  }, id, { timeout: 700 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  assert.equal(await content.evaluate((el) => getComputedStyle(el).animationName), "none", "reduced motion disables the height animation");
}
// Diagnostic text stays bounded independently of the original assertions.
const utf8Prefix = (text, limit) => {
  let result = "", bytes = 0;
  for (const character of text) {
    bytes += Buffer.byteLength(character);
    if (bytes > limit) break;
    result += character;
  }
  return result;
};
const utf8Tail = (text, limit) => {
  const bytes = Buffer.from(text);
  let start = Math.max(0, bytes.length - limit);
  while (start < bytes.length && (bytes[start] & 0xc0) === 0x80) start++;
  return bytes.subarray(start).toString("utf8");
};
let browser, vite, currentPage, currentTrace, viteStdoutTail = "";
try {
  const mode = process.env.KHOR_TEST_FRONTEND === "dist" ? ["preview"] : [];
  vite = spawn("node_modules/.bin/vite", [...mode, "--host", "127.0.0.1", "--port", String(port), "--strictPort"], {
    cwd: gui, env: { ...process.env, KHOR_FACE_GATE: "1" }, stdio: ["ignore", "pipe", "pipe"],
  });
  let ready = false, log = "";
  const stdoutDecoder = new StringDecoder("utf8");
  vite.stdout.on("data", (b) => {
    ready ||= String(b).includes(`:${port}`);
    viteStdoutTail = utf8Tail(viteStdoutTail + stdoutDecoder.write(b), 4096);
  });
  vite.stderr.on("data", (b) => { log += b; });
  for (let i = 0; i < 150 && !ready && vite.exitCode === null; i++) {
    ready = await fetch(`http://127.0.0.1:${port}/`, { signal: AbortSignal.timeout(500) }).then(r => r.ok, () => false);
    if (!ready) await sleep(100);
  }
  assert(ready, `Vite did not start (exit ${vite.exitCode}): ${log}\n${viteStdoutTail}`);
  browser = await chromium.launch({ channel: (process.env.PLAYWRIGHT_CHROMIUM_CHANNEL ?? "chrome") || undefined, headless: process.env.AI_ELEMENTS_HEADED !== "1" });
  for (const [name, width, scheme] of [["desktop-light", 1280, "light"], ["desktop-dark", 1280, "dark"], ["mobile-light", 390, "light"], ["mobile-dark", 390, "dark"]]) {
    const context = await browser.newContext({ viewport: { width, height: 844 }, locale: "zh-CN", colorScheme: scheme, reducedMotion: "reduce", hasTouch: width < 600, isMobile: width < 600 });
    const page = await context.newPage(), errors = [], requests = [], openedLeases = new Map();
    await page.addInitScript(() => {
      window.__chatScrollTrace = [];
      for (const type of ['scroll', 'pointerdown', 'wheel', 'keydown']) document.addEventListener(type, event => {
        const el = event.target instanceof Element ? event.target.closest('[data-chat-scroll]') : null;
        if (!el) return;
        window.__chatScrollTrace.push({type,at:performance.now(),top:el.scrollTop,height:el.scrollHeight,view:el.clientHeight,focus:document.activeElement?.tagName});
        if (window.__chatScrollTrace.length > 80) window.__chatScrollTrace.shift();
      }, {capture:true,passive:true});
    });
    currentPage = page;
    currentTrace = {requests: [], failed: [], http: [], count: 0, commandCounts: {}, opened: [], openCount: 0, navigation: [], viteConsole: []};
    const trace = currentTrace;
    const relevant = new Set(['attachment_begin','chat_open','chat_capture','chat_poll','chat_wait','chat_leave','history_begin','history_page','history_cancel']);
    // These fixed commands have cumulative counts even after the request tail rolls over.
    trace.commandCounts = Object.fromEntries([...relevant].map(command => [command, 0]));
    const navigation = kind => {
      trace.navigation.push({kind, at: Date.now(), requestSeq: trace.count, url: utf8Prefix(page.url(), 512)});
      if (trace.navigation.length > 8) trace.navigation.shift();
    };
    page.on('framenavigated', frame => {if (frame === page.mainFrame()) navigation('main-frame');});
    page.on('domcontentloaded', () => navigation('document-ready'));
    page.on('console', message => {
      const text = message.text();
      if (!/\[vite\]|optimized dependencies|dependencies.*(?:optimized|reloading)|vite.*(?:reload|connect|error)/i.test(text)) return;
      trace.viteConsole.push({at: Date.now(), type: message.type(), text: utf8Prefix(text, 256)});
      // Console JSON <=4KiB plus the separate stdout tail <=4KiB in failure.json.
      while (trace.viteConsole.length > 16 || Buffer.byteLength(JSON.stringify(trace.viteConsole)) > 4096) trace.viteConsole.shift();
    });
    page.on('request', request => {
      const command = new URL(request.url()).pathname.split('/').at(-1);
      if (!relevant.has(command)) return;
      trace.commandCounts[command]++;
      let args;
      try { args = request.postDataJSON() ?? {}; } catch { args = {}; }
      const summary = {seq: ++trace.count, command, at: Date.now()};
      for (const key of ['id','lease','token','requestKey','cursor','newer']) {
        const value = args[key];
        if (value === null || typeof value === 'boolean') summary[key] = value;
        else if (typeof value === 'string') summary[key] = value.slice(0,256);
      }
      trace.requests.push(summary);
      if (trace.requests.length > 32) trace.requests.shift();
    });
    page.on('requestfailed', request => {
      trace.failed.push({url: request.url().slice(0,512), error: request.failure()?.errorText?.slice(0,256)});
      if (trace.failed.length > 16) trace.failed.shift();
    });
    page.on('response', response => {
      if (response.status() < 400) return;
      trace.http.push({url: response.url().slice(0,512), status: response.status()});
      if (trace.http.length > 16) trace.http.shift();
    });
    page.on("pageerror", (error) => { errors.push(error.message); console.error(error.message); });
    const reply = (value) => (route) => route.fulfill({ contentType: "application/json", body: JSON.stringify(value) });
    const row = (id, title) => ({ id, kind: "gui", title, word: "idle", at_ms: Date.now(), unread: 0, source: null, pinned: false, stale: false, category: "claude", group: "", face: null, hosted: true, can_control: true, attachable: false, last: null, via: null, via_face: null, home: "gate" });
    // This private rendering fixture has no app PIN; failed lock reads must
    // never be used to make the production shell open.
    await page.route("**/lock_state", reply({on: false, has_pin: false, timeout_min: 0,
      timeouts: [0, 1, 5, 15, 60], pin_min: 6, system_door: false}));
    await page.route("**/sessions", reply([row("gui/elements-a", "Elements A"), row("gui/elements-b", "Elements B")]));
    await page.route("**/devices", reply([{ id: "e".repeat(64), name: "gate", me: true, face: null, pinned: false, vitals: null, hop: null, sponsor: null, watch: [], watched: null, seat: { left: 50, top: 50 }, hosts: true }]));
    for (const path of ["dir_pins", "web_pins", "recents"]) await page.route(`**/${path}`, reply([]));
    for (const path of ["chat_say", "chat_stop"]) await page.route(`**/${path}`, reply(null));
    await page.route("**/quota", reply({ quota: null, trouble: null }));
    let reviewPending = false;
    await page.route("**/tabs_list", reply({ tabs: [], active: "" }));
    let queue = [{kind: "turning"}, thought("先检查工作区。")], otherQueue = [];
    await routeCanonicalChat(page, {ids: ['gui/elements-a', 'gui/elements-b'],
      onOpen: (id, lease) => {
        // Admission callback facts, independent of later answer requests (not response fields).
        trace.opened.push({seq: ++trace.openCount, at: Date.now(), requestSeq: trace.count, id: utf8Prefix(id, 256), lease: utf8Prefix(lease, 256)});
        if (trace.opened.length > 16) trace.opened.shift();
        openedLeases.set(id, lease);if (reviewPending) {queue = reviewFrames();reviewPending = false;}
      },
      takeFrames: id => {
        const frames = id === 'gui/elements-a' ? queue : otherQueue;
        if (id === 'gui/elements-a') queue = [];else otherQueue = [];
        return frames;
      },
    });
    let reject = true, holdAnswer = true, releaseAnswer;
    await page.route("**/chat_answer", async (route) => {
      requests.push(JSON.parse(route.request().postData()));
      if (reject) {
        reject = false;
        await route.fulfill({ status: 503, contentType: "text/plain", body: "Permission reply could not reach the machine" });
      } else {
        if (holdAnswer) { holdAnswer = false; await new Promise((resolve) => { releaseAnswer = resolve; }); }
        await reply(null)(route);
      }
    });
    await page.goto(`http://127.0.0.1:${port}/?bridge=${port}`);
    await page.locator("[data-list] [data-row-open]").filter({ hasText: "Elements A" }).click();
    const reasoning = page.locator("[data-reasoning-toggle]").first();
    await reasoning.waitFor();
    if (name === "desktop-light") await page.evaluate(checkRelationalStyles);
    const stop = page.locator("[data-chat-stop]");
    const confirmation = page.locator('[data-chat-turn-progress="confirmation"]');
    await stop.waitFor();
    assert.equal(await page.locator("[data-chat-turn-progress], [data-chat-busy-for]").count(), 0, "streaming reasoning has no separate busy row");
    const textBounds = await page.locator("[data-chat-input]").boundingBox();
    const controlsBounds = await page.locator("[data-composer-actions]").boundingBox();
    assert(textBounds.y + textBounds.height <= controlsBounds.y, "the composer gives the prompt a separate row above its actions");
    await page.waitForFunction(() => document.querySelector("[data-reasoning-toggle]")?.getAttribute("aria-expanded") === "true");
    queue.push(note("session_info_update", {title:"hi"}), thought("\n路径和权限都需要确认。"));
    await page.getByText("路径和权限都需要确认。", { exact: false }).waitFor();
    assert.equal(await page.locator("[data-chat-title]").count(),0,"Session metadata never becomes a duplicated leading heading");
    assert.equal(await page.locator("[data-chat-column]").getByText("hi",{exact:true}).count(),0,"A metadata-only first prompt is not repeated in the conversation");
    await reasoning.click();
    queue.push(thought("\n仍在思考。"));
    await sleep(650);
    assert.equal(await reasoning.getAttribute("aria-expanded"), "false", "explicit collapse survives chunks");
    await reasoning.focus(); await page.keyboard.press("Enter");
    assert.equal(await reasoning.getAttribute("aria-expanded"), "true", "keyboard opens reasoning");
    queue.push(note("agent_message_chunk", { content: { type: "text", text: "我会先读文件，再运行测试。" } }));
    await page.getByText("我会先读文件，再运行测试。", { exact: true }).waitFor();
    assert.equal(await reasoning.getAttribute("aria-expanded"), "true", "explicit open survives completion");
    await checkDisclosureMotion(page, reasoning);
    const thoughtSize = await page.locator("[data-chat-reasoning] p").first().evaluate((el) => getComputedStyle(el).fontSize);
    const answerSize = await page.getByText("我会先读文件，再运行测试。", { exact: true }).evaluate((el) => getComputedStyle(el).fontSize);
    assert.equal(thoughtSize, answerSize, "reasoning retains the conversation's reading size");
    queue.push(thought("第二段思考。"));
    const second = page.locator("[data-reasoning-toggle]").nth(1); await second.waitFor();
    assert.equal(await second.getAttribute("aria-expanded"), "true");
    queue.push(note("tool_call", { toolCallId: "read-long", title: `Read ${longPath}`, kind: "read", status: "in_progress", rawInput: { path: longPath } }));
    const initialActivity=page.locator("[data-chat-older-tools]");await initialActivity.waitFor();await initialActivity.click();
    const tool = page.locator("[data-chat-tool]"); await tool.waitFor();
    const earlierAnswer = page.locator("[data-chat-message]").filter({hasText:"我会先读文件，再运行测试。"});
    assert.equal(await earlierAnswer.locator("[data-message-actions]").count(), 1, "a later tool cannot reclassify unlabelled public prose");
    assert.equal(await second.getAttribute("aria-expanded"), "false", "automatic reasoning closes on next activity");
    const toggle = tool.locator("[data-tool-toggle]"); await toggle.click();
    const header = await toggle.boundingBox();
    const headerLimit = await page.evaluate(() => Number.parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--touch")));
    assert(header.height <= headerLimit + 1, "long paths stay a single compact tool row");
    const controls = await toggle.getAttribute("aria-controls"); assert(controls, "details have an accessible relationship");
    queue.push(note("tool_call_update", { toolCallId: "read-long", status: "failed", content: [{ type: "content", content: { type: "text", text: "Permission denied\n" + ("a-very-long-output ".repeat(30) + "\n").repeat(80) } }] }));
    await page.waitForFunction(() => document.querySelector("[data-chat-tool]")?.getAttribute("data-tool-status") === "failed");
    assert.equal(await toggle.getAttribute("aria-controls"), controls, "a streamed update preserves the control");
    assert.equal(await toggle.getAttribute("aria-expanded"), "true");
    await tool.locator("[data-tool-out]").waitFor();
    const metrics = await tool.locator("[data-tool-out]").evaluate((el) => ({ h: el.clientHeight, full: el.scrollHeight }));
    assert(metrics.h > 0 && metrics.h < 844 && metrics.full > metrics.h, "large output scrolls inside a bounded viewport");
    await checkDisclosureMotion(page, toggle);
    await toggle.click();
    assert.equal(await tool.locator("[data-tool-out]").count(), 0, "collapsed output is unmounted");
    await initialActivity.click();
    queue.push(note("agent_message_chunk", { content: { type: "text", text: " \n " } }),
      note("tool_call", { toolCallId: "no-details", title: "Search project", kind: "search", status: "in_progress" }));
    const activity = page.locator("[data-chat-older-tools]");
    const preview = activity.locator('[data-chat-activity-preview="no-details"]');
    await preview.waitFor();
    assert.equal(await activity.locator("[data-tool-group-enter] [data-tool-count-exit]").textContent(), "1");
    assert.match(await preview.locator("[data-tool-preview-exit]").textContent(), /Read/);
    assert.match(await preview.textContent(), /Search project/);
    const previewIcon = preview.locator("svg.lucide-search");
    const previewSpinner = preview.locator("svg.lucide-loader-circle");
    await previewIcon.waitFor();
    await previewSpinner.waitFor();
    queue.push(note("tool_call_update", { toolCallId: "no-details", status: "completed" }));
    await previewSpinner.waitFor({state: "detached"});
    assert.equal(await previewIcon.isVisible(), true, "the preview keeps the tool kind icon after execution");
    assert.equal(await page.locator("[data-chat-tool]").count(), 0, "the collapsed activity owns the latest tool's preview");
    assert.equal(await activity.locator("[data-chat-activity-count]").textContent(), "2", "whitespace chunks do not split activity");
    assert.match(await activity.textContent(), /工具调用/);
    assert.equal(await activity.getAttribute("aria-expanded"), "false");
    await activity.click();
    await page.locator('[data-tool-id="read-long"]').waitFor();
    assert.equal(await preview.count(), 0, "expanded activity has no separate preview");
    assert.equal(await page.locator('[data-tool-id="no-details"] button').count(), 0, "no empty disclosure");
    const content = page.locator(`[id="${await activity.getAttribute("aria-controls")}"]`);
    assert.deepEqual(await content.locator("[data-chat-tool]").evaluateAll(rows =>
      rows.map(row => row.getAttribute("data-tool-id"))), ["read-long", "no-details"], "all tool calls are inside the activity in chronological order");
    await activity.click();
    await preview.waitFor();
    assert.equal(await page.locator("[data-chat-tool]").count(), 0, "collapsing hides the complete list");
    const animateCount = width >= 600;
    if (animateCount) await page.emulateMedia({ reducedMotion: "no-preference" });
    queue.push(note("tool_call", { toolCallId: "edit-file", title: "Edit src/session.ts", kind: "edit", status: "completed", rawInput: { file_path: "/work/src/session.ts" }, content: [{ type: "diff", path: "/work/src/session.ts", oldText: "const shared = true;\nconst value = 1;\nexport { value };\n", newText: "const shared = true;\nconst value = 2;\nexport { value };\n" }] }));
    await activity.locator('[data-chat-activity-preview="edit-file"]').waitFor();
    const currentCount = activity.locator("[data-chat-activity-count]");
    const previousCount = activity.locator("[data-tool-count-exit]");
    assert.equal(await currentCount.textContent(), "3");
    assert.equal(await previousCount.getAttribute("aria-hidden"), "true");
    assert.equal(await currentCount.evaluate(el => getComputedStyle(el).animationName), animateCount ? "tool-count-enter" : "none");
    const currentPreview = activity.locator("[data-tool-preview-enter]");
    assert.match(await currentPreview.textContent(), /Edit src/);
    assert.equal(await currentPreview.evaluate(el => getComputedStyle(el).animationName), animateCount ? "tool-preview-enter" : "none");
    assert.equal(await previousCount.evaluate(el => getComputedStyle(el).display), animateCount ? "block" : "none");
    if (animateCount) await page.emulateMedia({ reducedMotion: "reduce" });
    await activity.click();
    const edit = page.locator('[data-chat-tool][data-tool-kind="edit"]');
    await edit.locator("[data-tool-toggle]").click();
    await edit.locator("[data-diff-before]").first().waitFor();
    assert((await edit.locator("[data-diff-before]").textContent()).includes("const value = 1;"));
    assert((await edit.locator("[data-diff-after]").textContent()).includes("const value = 2;"));
    assert.equal(await edit.locator("[data-diff-before]").count(), 1, "only the changed old line is removed");
    assert.equal(await edit.locator("[data-diff-after]").count(), 1, "unchanged context must not be marked added");
    assert.equal(await edit.locator("[data-tool-raw]").count(), 0, "diff replaces redundant raw input");
    const entries = [{ content: "读取文件", status: "completed" }, { content: "运行测试", status: "in_progress" }];
    queue.push(note("plan", { entries }));
    const plan = page.locator("[data-chat-plan]"); await plan.waitFor();
    await plan.locator("button").click();
    queue.push(note("plan", { entries: entries.map((entry) => ({ ...entry, status: "completed" })) }));
    await sleep(650);
    assert.equal(await plan.locator("button").getAttribute("aria-expanded"), "false", "a plan update respects the reader");
    await plan.locator("button").click();
    await page.waitForFunction(() => [...document.querySelectorAll("[data-plan-entry]")].every((el) => el.getAttribute("data-plan-status") === "completed"));
    await checkDisclosureMotion(page, plan.locator("button"));
    await page.locator("[data-chat-input]").fill("等待期间保留的草稿");
    queue.push({ kind: "ask", ask: 31, title: `允许读取 ${longPath}？`, options: [["allow-once", "仅允许本次读取这个文件"], ["deny", "拒绝读取，保留当前工作区不变"]] });
    await confirmation.waitFor();
    assert.equal(await page.locator("[data-chat-box] [data-ask-active]").count(), 1);
    assert.equal(await page.locator("[data-chat-scroll] [data-ask-active]").count(), 0);
    assert.equal(await page.locator("[data-chat-input]").isVisible(), false);
    let option = page.locator('[data-ask-option="allow-once"]'); await option.click();
    await page.locator("[data-chat-ask] [role=alert]").waitFor();
    assert.equal(requests.length, 1); await option.click();
    await page.locator("[data-ask-pending]").waitFor();
    assert.equal(await page.locator("[data-ask-pending]").getAttribute("data-ask-phase"), "sending", "request stays visibly submitting while transport is pending");
    assert.equal(await page.locator("[data-ask-answer]").count(), 0, "transport success must not imply server confirmation");
    assert.equal(await option.isDisabled(), true, "pending choice remains visible and disabled");
    await option.dispatchEvent("click");
    // On a narrow viewport the keyboard can settle between two browser calls.
    await page.evaluate(() => document.querySelector('[data-chat-bottom]:not([aria-hidden=true])')?.click());
    queue.push(note("agent_message_chunk", {content: {type: "text", text: "确认期间的补充说明。"}}));
    await page.getByText("确认期间的补充说明。", {exact: false}).waitFor();
    assert.equal(await page.locator('[data-ask-pending]').getAttribute('data-ask-phase'), 'sending', 'source body insertion keeps the in-flight permission owner');
    assert.equal(await option.isDisabled(), true, 'history hydration cannot enable a duplicate permission submission');
    releaseAnswer();
    await page.locator('[data-ask-pending][data-ask-phase="waiting"]').waitFor();
    await sleep(350);
    assert.equal(requests.length, 2, "one retry, no double submit");
    const leaseA = openedLeases.get("gui/elements-a");
    assert.match(leaseA, /^[a-f0-9]{32}$/, "the actual chat_open admitted A's lease before its answers");
    for (const request of requests) assert.deepEqual(request, { id: "gui/elements-a", lease: leaseA, ask: 31, option: "allow-once" });
    queue.push({ kind: "answered", ask: 31, option: "deny" });
    await page.waitForFunction(() => document.querySelector("[data-ask-answer]")?.textContent === "拒绝读取，保留当前工作区不变");
    assert.equal(await page.locator("[data-ask-option]").count(), 0, "authoritative reply settles confirmation");
    await confirmation.waitFor({ state: "detached" });
    assert(await stop.isVisible(), "answering a permission request returns to the running turn");
    assert.equal(await page.locator("[data-chat-turn-progress]").count(), 0);
    assert.equal(await page.locator("[data-chat-input]").inputValue(),"等待期间保留的草稿");
    await page.locator("[data-chat-input]").fill("");
    await checkDisclosureMotion(page, page.locator("[data-chat-ask] [data-slot=trace-collapsible-trigger]"));
    queue.push({ kind: "ask", ask: 32, title: "需要选择下一步", options: [["allow", "允许"], ["deny", "拒绝"]] });
    await page.locator('[data-ask-option="deny"]').click();
    queue.push({ kind: "answered", ask: 32, option: "deny" }, { kind: "turn", stop: "EndTurn" });
    await page.waitForFunction(() => document.querySelectorAll("[data-ask-option]").length === 0);
    queue.push({ kind: "ask", ask: 34, title: "已结束的权限请求", options: [["allow", "允许"]] }, { kind: "answered", ask: 34, option: null });
    const permissionActivity = page.locator("[data-chat-permissions-toggle]");
    await page.waitForFunction(() => document.querySelector("[data-chat-permissions-toggle] [data-chat-activity-count]")?.textContent === "3");
    assert.equal(await page.locator("[data-ask-answer]").count(), 0, "handled permissions collapse independently of tools");
    await permissionActivity.click();
    assert.deepEqual(await page.locator("[data-chat-permissions] [data-ask-answer]").allTextContents(), [
      "拒绝读取，保留当前工作区不变", "拒绝", "请求已结束",
    ]);
    await permissionActivity.click();
    const overflow = await page.evaluate(() => ({ viewport: innerWidth, width: document.documentElement.scrollWidth, column: document.querySelector("[data-chat-column]").getBoundingClientRect().right }));
    assert(overflow.width <= overflow.viewport && overflow.column <= overflow.viewport, JSON.stringify(overflow));
    // Review the initial, open permission state as well as the decision.
    queue.push({ kind: "ask", ask: 33, title: "运行工作区测试？", options: [["allow", "本次允许"], ["deny", "拒绝"]] });
    await page.locator('[data-ask-option="allow"]').waitFor();
    if (width < 600) {
      const target = await page.locator('[data-ask-option="allow"]').boundingBox();
      const touch = await page.evaluate(() => Number.parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--touch")));
      assert(target.height >= touch, "permission options retain the shared touch target");
    }
    await page.locator("[data-chat-scroll]").evaluate((el) => { el.scrollTop = el.scrollHeight; });
    await page.evaluate(() => window.getSelection()?.removeAllRanges());
    await page.screenshot({ path: join(out, `${name}-stress.png`) });
    reviewPending = true;
    await page.reload();
    const firstRow = page.locator("[data-list] [data-row-open]").filter({ hasText: "Elements A" });
    await firstRow.waitFor({ state: "attached" });
    if (await firstRow.isVisible()) await firstRow.click();
    const change = page.locator('[data-tool-id="review-edit"]');
    await page.locator("[data-chat-activity]").filter({has: page.locator('[data-chat-activity-preview="review-test"]')}).locator("[data-chat-older-tools]").click();
    await change.locator("[data-tool-toggle]").click();
    await change.locator("[data-diff-before]").first().waitFor();
    await page.locator('[data-ask-option="allow-once"]').waitFor();
    const preamble = page.locator("[data-chat-message]").filter({hasText: "我先检查编辑器的快捷键绑定"});
    await preamble.waitFor();
    assert.equal(await preamble.locator("[data-message-actions]").count(), 0, "intermediate prose has no message actions even outside the completed disclosure");
    const geometry = await page.locator('[data-chat-column] [data-slot="trace-icon"] svg').evaluateAll((icons) => icons.map((icon) => {
      const a = icon.getBoundingClientRect(), b = icon.parentElement.getBoundingClientRect();
      return Math.abs(a.width - b.width) < 1 && Math.abs(a.height - b.height) < 1;
    }));
    assert(geometry.length >= 4 && geometry.every(Boolean), "activity icons fit one shared slot");
    const disclosureGap = await change.locator("[data-tool-toggle]").evaluate((button) => {
      const label = button.querySelector('[data-slot="trace-line"]').getBoundingClientRect();
      const arrow = button.lastElementChild.getBoundingClientRect();
      return arrow.left - label.right;
    });
    assert(disclosureGap >= 0 && disclosureGap <= 12, "disclosure sits beside its label");
    await page.locator("[data-chat-scroll]").evaluate((el) => { el.scrollTop = 0; });
    await page.screenshot({ path: join(out, `${name}.png`) });
    if (width >= 600) {
      await context.grantPermissions(["clipboard-read", "clipboard-write"], {origin: `http://127.0.0.1:${port}`});
      const reply = page.locator("[data-chat-message] [data-message-actions]").filter({hasText: "快捷键和编辑历史已经接好"});
      await reply.focus();
      const copy = reply.locator("[data-message-copy]");
      await copy.waitFor();
      const replyBody = reply.locator("[data-md]").first();
      const assertAlignedReply = async () => {
        // Read both boxes in one frame: focus can restore a virtual reading anchor.
        const {glyph,body}=await reply.evaluate(node=>({glyph:node.querySelector("[data-message-copy] svg")?.getBoundingClientRect().toJSON(),body:node.querySelector("[data-md]")?.getBoundingClientRect().toJSON()}));
        assert(glyph && body && Math.abs(glyph.x - body.x) <= 1 && glyph.y >= body.y + body.height,
          "the visible copy glyph aligns with the left edge of the answer below its body: "+JSON.stringify({glyph,body}));
      };
      await assertAlignedReply();
      await copy.press("Enter");
      await page.locator('[data-chat-message] [data-copy-state="copied"]').waitFor();
      await assertAlignedReply();
      assert.match(await page.evaluate(() => navigator.clipboard.readText()), /快捷键和编辑历史已经接好/);
      await reply.and(page.locator('[data-copy-state="idle"]')).waitFor({timeout: 4000});
      const time = reply.locator("[data-message-time]");
      assert.equal(await time.getAttribute("datetime"), new Date(messageTime).toISOString());
      assert((await copy.boundingBox()).x < (await time.boundingBox()).x, "assistant copy comes before the timestamp");
      assert.equal(await reply.locator("[data-message-toolbar] button").count(),1,"the hover toolbar has only the copy action");
      const prompt = page.getByRole("article", {name: "你", exact: true}).filter({hasText: "修一下工作区里的撤销快捷键"});
      const userActions = prompt.locator("[data-message-actions]");
      await userActions.hover();
      const userCopy = userActions.locator("[data-message-copy]");
      const userTime = userActions.locator("[data-message-time]");
      await userCopy.waitFor();
      const column=page.locator('[data-chat-column]:visible').first();
      assert(await column.evaluate(el=>el.hasAttribute('data-message-hover')),'mouse owns the row while hovering');
      assert.equal(await copy.isVisible(),false,'a hovered user message hides the latest copy action');
      await reply.focus();
      await reply.press('ArrowRight');
      await copy.waitFor();
      assert.equal(await userCopy.isVisible(),false,'keyboard focus takes precedence over the parked pointer');
      await userActions.hover({position:{x:6,y:6}});
      await userCopy.waitFor();
      assert.equal(await userTime.getAttribute("datetime"), new Date(messageTime).toISOString());
      assert((await userTime.boundingBox()).x < (await userCopy.boundingBox()).x, "user timestamp comes before copy");
      const bubble = await prompt.locator("[data-said]").boundingBox(), glyph = await userCopy.locator("svg").boundingBox();
      assert(bubble && glyph && Math.abs(bubble.x + bubble.width - glyph.x - glyph.width) <= 1 && glyph.y >= bubble.y + bubble.height,
        "the visible copy glyph aligns with the right edge of the user bubble");
      // The selection overlay is created on demand. Verify its first open
      // and the subsequent reopen after the native dialog has dismissed.
      for (let attempt = 0; attempt < 2; attempt++) {
        await userActions.click({button:"right"});
        await page.locator('[data-menu-item="select-text"]:visible').click();
        const selection = page.locator('[data-message-selection]');
        await selection.waitFor();
        assert.match(await selection.innerText(), /修一下工作区里的撤销快捷键/);
        await page.keyboard.press("Escape");
        await selection.waitFor({state:"hidden"});
      }
    }
    const resume=page.locator('[data-chat-bottom]:not([aria-hidden=true])');
    if(await resume.isVisible())await resume.click();
    else await page.locator("[data-chat-scroll]").evaluate((el) => { el.scrollTop = el.scrollHeight; });
    await resume.waitFor({ state: "hidden" });
    const chatScroll = page.locator('[data-chat-scroll]');
    const bottom = page.locator('[data-chat-bottom]:not([aria-hidden=true])');
    // WebKit can report scrollTop beyond the maximum during rubber-banding.
    // Supply those measurements while exercising the real scroll handler.
    await chatScroll.evaluate(async el => {
      const end = el.scrollHeight - el.clientHeight;
      if (end < 40) throw new Error('Expected a scrollable transcript');
      const native = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollTop');
      if (!native?.get || !native?.set) throw new Error('Expected the native readable/writable scroll offset');
      const original = Object.getOwnPropertyDescriptor(el, 'scrollTop');
      let bouncing = true;
      // Only the compositor's overscroll measurement is synthetic. Layout
      // corrections must retain the browser's writable, clamped offset.
      Object.defineProperty(el, 'scrollTop', {
        configurable: true,
        get() { return bouncing ? end + 18 : native.get.call(this); },
        set(value) { bouncing = false; native.set.call(this, value); },
      });
      try {
        el.dispatchEvent(new Event('scroll', {bubbles: true}));
        await new Promise(requestAnimationFrame);
      } finally {
        if (original) Object.defineProperty(el, 'scrollTop', original);
        else Reflect.deleteProperty(el, 'scrollTop');
      }
      el.dispatchEvent(new Event('scroll', {bubbles: true}));
      await new Promise(requestAnimationFrame);
    });
    assert.equal(await bottom.count(), 0, 'returning from a bottom bounce keeps the return button hidden');
    // WebKit can deliver the first pixel of a larger wheel gesture by itself.
    // Feed that first scroll before checking that the reader now owns the position.
    await chatScroll.evaluate(el => {
      el.dispatchEvent(new WheelEvent('wheel', {deltaY: -24, bubbles: true, cancelable: true}));
      el.scrollTop = el.scrollHeight - el.clientHeight - 1;
      el.dispatchEvent(new Event('scroll', {bubbles: true}));
    });
    assert.equal(await bottom.count(),0,'The first pixel pauses reading without revealing a distant-return control');
    await chatScroll.evaluate(el=>{el.dispatchEvent(new WheelEvent('wheel',{deltaY:-el.clientHeight,bubbles:true}));el.scrollTop=0;el.dispatchEvent(new Event('scroll',{bubbles:true}));});
    await bottom.waitFor({state: 'visible'});
    await bottom.click();
    await bottom.waitFor({state: 'hidden'});
    await page.screenshot({ path: join(out, `${name}-approval.png`) });
    queue.push(note("agent_message_chunk", { content: { type: "text", text: "\n\n" + Array.from({ length: 35 }, (_, i) => `阅读记录 ${i + 1}。这里保留足够长的历史，用于检查展开与流式回复时的位置。`).join("\n\n") } }),
      note("tool_call", { toolCallId: "scroll-anchor", title: "Read scrolling details", kind: "read", status: "completed", rawInput: { path: "/work/scroll.txt" } }),
      note("agent_message_chunk", { content: { type: "text", text: "这是尾部阅读位置。" } }));
    const scrollTool = page.locator('[data-tool-id="scroll-anchor"]'), scrollToggle = scrollTool.locator("[data-tool-toggle]");
    const scrollingActivity=page.locator('[data-chat-older-tools]:has([data-chat-activity-preview="scroll-anchor"])');
    await scrollingActivity.waitFor();await scrollingActivity.click();
    await scrollToggle.waitFor();
    await scrollToggle.scrollIntoViewIfNeeded();
    await page.locator("[data-chat-scroll]").evaluate((el) => { el.scrollTop = el.scrollHeight; el.dispatchEvent(new Event("scroll")); });
    if (await page.locator("[data-chat-bottom]:not([aria-hidden=true])").count()) await page.locator("[data-chat-bottom]:not([aria-hidden=true])").click();
    const anchorTop = (await scrollToggle.boundingBox()).y;
    await scrollToggle.click();
    queue.push(note("tool_call_update", { toolCallId: "scroll-anchor", content: [{ type: "content", content: { type: "text", text: Array.from({ length: 40 }, (_, i) => `streamed output ${i}`).join("\n") } }] }));
    await scrollTool.getByText("streamed output 39", { exact: false }).waitFor();
    await page.waitForTimeout(300);
    const anchorAfter = (await scrollToggle.boundingBox()).y;
    assert(Math.abs(anchorAfter - anchorTop) <= 2, `manual disclosure keeps the chosen header in place during output updates: ${anchorTop} -> ${anchorAfter}, ${JSON.stringify(await page.locator('[data-chat-scroll]').evaluate((el) => ({ top: el.scrollTop, height: el.scrollHeight, view: el.clientHeight })))}`);
    if(!await bottom.count())await chatScroll.evaluate(el=>{el.dispatchEvent(new WheelEvent("wheel",{deltaY:-el.clientHeight,bubbles:true}));el.scrollTop=0;el.dispatchEvent(new Event("scroll",{bubbles:true}));});
    await bottom.click();
    await page.emulateMedia({ reducedMotion: "no-preference" });
    queue.push({ kind: "turning" }, thought(Array.from({ length: 15 }, (_, i) => `流式思考 ${i}。`).join("\n\n")));
    await page.getByText("流式思考 14。", { exact: true }).waitFor();
    await page.waitForTimeout(350);
    const tailGap = await page.locator("[data-chat-scroll]").evaluate((el) => el.scrollHeight - el.clientHeight - el.scrollTop);
    assert(tailGap <= 2, `tail follows animated streaming growth, gap=${tailGap}`);
    assert.equal(await bottom.count(), 0, 'following streamed growth hides the return control');
    const reading = page.getByText("阅读记录 18。这里保留足够长的历史，用于检查展开与流式回复时的位置。", { exact: true });
    const composer = page.locator("[data-chat-box]");
    const composerTop = (await composer.boundingBox()).y;
    const readingTop = await page.locator("[data-chat-scroll]").evaluate((el) => {
      el.dispatchEvent(new WheelEvent("wheel",{deltaY:-el.clientHeight,bubbles:true}));
      const paragraph = [...el.querySelectorAll("p")].find((p) => p.textContent?.startsWith("阅读记录 18。"));
      const target = el.getBoundingClientRect().top + 80;
      el.scrollTop += paragraph.getBoundingClientRect().top - target;
      el.dispatchEvent(new Event("scroll"));
      return target;
    });
    const readingFrames = reading.evaluate(async paragraph => {
      const positions = [];
      for (let frame = 0; frame < 8; frame++) {
        await new Promise(requestAnimationFrame);
        positions.push(paragraph.getBoundingClientRect().top);
      }
      return positions;
    });
    // The touch lens can nest an inert, aria-hidden button inside the live
    // button. Require exactly one real status, even while its reflection exists.
    const ring = bottom.locator('[data-chat-bottom-ring]:not([inert] *)');
    const dot = bottom.locator('[data-chat-bottom-dot]:not([inert] *)');
    await ring.waitFor();
    assert(Math.abs((await composer.boundingBox()).y - composerTop) <= 2, "the composer stays in place while reading history");
    const ringStyle = await ring.evaluate(el => {
      const style = getComputedStyle(el);
      return { animation: style.animationName, width: parseFloat(style.borderTopWidth), top: style.borderTopColor, side: style.borderRightColor };
    });
    assert.match(ringStyle.animation, /spin/);
    assert(ringStyle.width > 0 && ringStyle.top !== ringStyle.side, 'the outer ring has a visible rotating arc');
    assert.equal(await dot.count(), 0, 'streaming has not completed');
    await page.emulateMedia({ reducedMotion: 'reduce' });
    assert.equal(await ring.evaluate(el => getComputedStyle(el).animationName), 'none');
    const deliverChunk = async text => {
      const painted = page.waitForResponse(async response =>
        response.url().endsWith('/history_page') && (await response.text()).includes(text));
      queue.push(note('agent_message_chunk', { content: { type: 'text', text } }));
      await painted;
    };
    await deliverChunk('第一段增量已显示。');
    const positions = await readingFrames;
    assert(positions.every(top => Math.abs(top - readingTop) <= 2),
      `reading position stays still across measured frames: ${readingTop} -> ${positions.join(', ')}`);
    assert(Math.abs((await reading.boundingBox()).y - readingTop) <= 2, 'text chunks leave the reader in place');
    queue.push(note("plan", { entries: Array.from({ length: 20 }, (_, i) => ({ content: `新增计划 ${i}`, status: "pending" })) }));
    await page.getByText("新增计划 19", { exact: true }).waitFor({ state: "attached" });
    await page.waitForTimeout(100);
    assert(Math.abs((await reading.boundingBox()).y - readingTop) <= 2, "reading history keeps its paragraph in place when the plan above changes height");
    await deliverChunk('第二段增量已显示。');
    assert.equal(await ring.count(), 1, 'the source delivered the answer while the reader remains away');
    queue.push({ kind: 'turn', stop: 'EndTurn' });
    await dot.waitFor();
    await stop.waitFor({ state: "detached" });
    assert(await confirmation.isVisible(), "an unresolved prompt still needs attention after output ends");
    assert.equal(await ring.count(), 0, 'completed turn retires the ring');
    assert(Math.abs((await reading.boundingBox()).y - readingTop) <= 2, 'completion leaves the reader in place');
    await bottom.click();
    await bottom.waitFor({ state: 'hidden' });
    await page.getByText('第一段增量已显示。', { exact: false }).waitFor();
    await page.getByText('第二段增量已显示。', { exact: false }).waitFor();
    assert(await chatScroll.evaluate(el => el.scrollHeight - el.clientHeight - el.scrollTop <= 2), 'returning acknowledges completion and reaches the tail');
    queue.push(
      note("user_message_chunk", { content: { type: "text", text: "验证完成后的工具分组" } }),
      note("tool_call", { toolCallId: "archived-read", title: "Read report", kind: "read", status: "completed" }),
      note("agent_message_chunk", { _meta: commentary, content: { type: "text", text: "已读到报告，接下来核对两项检查。\n\n```text\ncheck report\n```" } }),
      note("tool_call", { toolCallId: "archived-search", title: "Search report", kind: "search", status: "completed" }),
      note("tool_call", { toolCallId: "archived-check", title: "Run check", kind: "execute", status: "completed" }),
      note("agent_message_chunk", { content: { type: "text", text: "报告核对完成。" } }),
      { kind: "turn", stop: "EndTurn" },
    );
    const finalAnswer = page.getByText("报告核对完成。", { exact: true });
    await finalAnswer.waitFor();
    const completed = page.locator("[data-chat-completed-work]").last();
    const completedToggle = completed.locator("[data-chat-completed-toggle]");
    const archivedGroups = completed.locator("[data-chat-archived-tools]");
    assert.equal(await completedToggle.getAttribute("aria-expanded"), "false");
    await completedToggle.click();
    const processMessage = completed.locator("[data-chat-message]").filter({hasText: "已读到报告，接下来核对两项检查。"});
    await processMessage.getByText("check report", { exact: true }).waitFor();
    assert.equal(await processMessage.locator("[data-message-actions], [data-copy-text]").count(), 0, "expanded process prose has no copy controls");
    const verticalPadding = el => parseFloat(getComputedStyle(el).paddingTop) + parseFloat(getComputedStyle(el).paddingBottom);
    const finalMessage = page.locator("[data-chat-message]").filter({hasText: "报告核对完成。"});
    assert(await processMessage.evaluate(verticalPadding) < await finalMessage.evaluate(verticalPadding), "process prose is more compact than a final reply");
    assert.equal(await finalMessage.locator("[data-message-actions]").count(), 1, "the completed reply keeps its copy action");
    await page.mouse.move(0, 0);
    await page.evaluate(() => document.activeElement?.blur());
    assert(await finalMessage.locator("[data-message-copy]").isVisible(), "the newest finished answer exposes Copy at rest");
    assert.equal(await page.locator("[data-chat-column] [data-message-copy]:visible").count(), 1);

    assert.equal(await archivedGroups.count(), 2, "intermediate prose separates archived tool groups");
    assert.equal(await completed.locator("[data-chat-tool]").count(), 0, "the first layer keeps every tool folded");
    await archivedGroups.first().click();
    await completed.locator('[data-tool-id="archived-read"]').waitFor();
    assert.equal(await archivedGroups.last().getAttribute("aria-expanded"), "false");
    await archivedGroups.first().click();
    await archivedGroups.last().click();
    assert.deepEqual(await completed.locator("[data-chat-tool]").evaluateAll(rows => rows.map(row => row.dataset.toolId)),
      ["archived-search", "archived-check"], "the second layer opens one group in chronological order");
    await completedToggle.click();
    assert.equal(await finalAnswer.isVisible(), true, "the final answer stays outside both disclosures");
    // Different sessions may use the same numeric ask ID. The local
    // optimistic answer must not make the next session unanswerable.
    otherQueue = [ { kind: "ask", ask: 31, title: "Another session", options: [["different", "另一会话的选项"]] }];
    if (width < 600) {
      await page.locator("[data-session-bar]").getByRole("button", { name: /^(返回|Back)$/ }).click();
    }
    await page.locator("[data-list] [data-row-open]").filter({ hasText: "Elements B" }).click();
    await page.locator('[data-ask-option="different"]').click();
    otherQueue.push({ kind: "answered", ask: 31, option: "different" });
    await page.waitForFunction(() => document.querySelector("[data-ask-answer]")?.textContent === "另一会话的选项");
    const leaseB = openedLeases.get("gui/elements-b");
    assert.match(leaseB, /^[a-f0-9]{32}$/, "the actual chat_open admitted B's lease before its answer");
    assert.notEqual(leaseB, leaseA, "the two actual open claims have distinct leases");
    assert.deepEqual(requests.at(-1), { id: "gui/elements-b", lease: leaseB, ask: 31, option: "different" }, "answer state belongs to its session and admitted view");
    assert.deepEqual(errors, []);
    results.push({ name, reasoning: "stream / manual override / keyboard", tool: "update / expand / output bound / no empty disclosure", diff: "real changes / independent line numbers / context model", scroll: "bounce / anchored reading / animated tail following / reply status", plan: "live update preserves choice", permission: "submitting / waiting / retry / exact IDs / no duplicate / authoritative reply", overflow, errors });
    await context.close();
    console.log(`${name}: production ChatView interactions passed`);
  }
  writeFileSync(join(out, "results.json"), JSON.stringify(results, null, 2));
  console.log("AI Elements evidence:", out);
} catch (error) {
  if (currentPage && !currentPage.isClosed()) {
    await currentPage.screenshot({ path: join(out, "failure.png") }).catch(() => {});
    const state = await currentPage.evaluate(() => ({
      focus: document.activeElement?.outerHTML?.slice(0,1024),
      body: document.body.innerText.slice(0,4096),
      scrollTrace: window.__chatScrollTrace,
      scroll: (() => {const el=document.querySelector('[data-chat-scroll]');return el?{top:el.scrollTop,height:el.scrollHeight,view:el.clientHeight,rect:el.getBoundingClientRect().toJSON()}:null;})(),
      reader: {latestButton: document.querySelector('[data-chat-bottom]:not([aria-hidden=true])')?.textContent?.slice(0,256) ?? null,
        captureError: document.querySelector('[data-chat-capture-error]')?.textContent?.slice(0,512) ?? null,
        rows: [...document.querySelectorAll('[data-history-key]')].slice(0,16).map(el=>({key:el.getAttribute('data-history-key'),text:el.textContent?.slice(0,128)})),
        buttons: [...document.querySelectorAll('[data-chat-column] button')].slice(0,32).map(el=>({text:el.textContent?.slice(0,128),disabled:el.disabled})),
      },
      tools: [...document.querySelectorAll("[data-chat-tool]")].slice(0,16).map(el => ({ kind: el.getAttribute("data-tool-kind"), expanded: el.querySelector("[data-tool-toggle]")?.getAttribute("aria-expanded"), text: el.textContent?.slice(0,512) })),
    })).catch(() => null);
    writeFileSync(join(out, "failure.json"), JSON.stringify({ error: String(error), state, trace: currentTrace, viteStdoutTail }, null, 2));
    console.error("AI Elements failure:", JSON.stringify({ error: String(error), scroll: state?.scroll, latestButton: state?.reader?.latestButton, scrollTrace: state?.scrollTrace?.slice(-12) }).slice(0, 4096));
  }
  throw error;
} finally {
  if (browser) await browser.close();
  if (vite) { vite.kill("SIGTERM"); if (vite.exitCode === null) await new Promise((resolve) => vite.once("exit", resolve)); }
}
