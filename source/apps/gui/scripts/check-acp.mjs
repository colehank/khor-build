import {routeCanonicalChat} from './fixtures/canonical-chat-routes.mjs';
import {authenticationRetryFixture,checkAuthenticationRetry} from './fixtures/authentication-retry.mjs';
// The ACP-surface gate: what the conversation face draws from the
// *protocol's* frames, as opposed to from its own text.
//
// **The hole this fills.** `check-read` measures the prose — size,
// leading, column, contrast — off one painted conversation, and it
// paints a tool call only to have something whose shape differs from a
// blockquote. Nothing anywhere asserts that a frame carrying a *state*
// reaches the screen as one. That mattered little while khor's own
// claude 垫片 was the only source and it never sent a state; it stops
// being little the moment a registry agent is attached, because then
// the states arrive on the wire and being dropped is a loss of real
// data rather than an absence of it.
//
// Claims:
//   0. probe: tool lines painted at all, and the count is the fixture's
//      — every claim below is negative-shaped ("these two differ"), and
//      a dead selector answers those by returning nothing.
//   1. each fixture status reaches the DOM as itself. This is the
//      `tool_call_update` fold: a call opens `in_progress` and a later
//      frame naming its id settles it, so a face that ignored the
//      second frame would report three running tools.
//   2. the three statuses are drawn in three *visibly* different inks,
//      measured as ΔL* rather than as a contrast ratio — the question
//      is "can a person tell these two lines apart", and a ratio
//      answers "can a person read this line against that ground",
//      which is a different question with a different answer.
//   3. a failed tool wears 失败's own ink. Not a new colour: the six
//      words own the palette, and a tool that failed is that word's
//      subject too.
//   4. the fact survives `prefers-reduced-motion`. The running line
//      breathes (`data-word="busy"`, app.css), and the breath is
//      decoration by that rule's own terms — so with motion off the
//      ink must still tell running from settled.
//   5. nothing threw while being measured. React drops only the
//      subtree that threw, so a half-painted conversation answers
//      geometry questions perfectly well.
//   6. a `usage_update` reaches the screen *as a share*. The DOM keeps
//      both numbers, and the assertion is on the printed string —
//      dividing the wrong way holds the right two numbers and prints
//      313%, which is a bug no assertion on the numbers can see.
//   7. session metadata never becomes a duplicated heading in the transcript.
//   8. an open session with login options accepts its first message,
//      while NoLoad does not deny independently captured canonical content.
//   9. a `plan` reaches the screen in order, and a finished step reads
//      differently from the one being worked. **claude sends no plan
//      either** — measured 2026-08-30, its tool list on this machine
//      has 128 entries and nothing todo-shaped; an earlier note in this
//      repo said the plan would come from a `TodoWrite` tool, and there
//      is no such tool.
//  10. one paste uploads both files to their session machine and sends
//      both returned paths. The independent images capability gates only
//      the small inline picture; embeds does not gate path attachments.
//      Creating new embedded-text documents has no current UI entry and
//      remains a baseline NEXT-ROUND gap, not coverage supplied by this gate.
//  10b. a tool line says which call it was, and three different calls
//      paint three different lines. The second half is the complaint —
//      「大量 bash,不可展开也没有标题」— and a per-line check alone is
//      satisfied by three correct titles that happen to be identical.
//  12. the agent's mode shows when it is not the ordinary one, and
//      **stays silent when it is** — that second half is the design,
//      and it is a negative claim, so the rows around it have to find
//      the element it must not.
//  11. a tool line opens onto its diff or its output, and a line with
//      nothing behind it grows no control at all. Then it is actually
//      opened and the diff and the output are read back — a title that
//      claims to open is not the same as one that does.
import assert from "node:assert/strict";
import { createServer } from "vite";
import { fileURLToPath } from "node:url";

import { chromium } from "playwright-core";

// **The words are the catalog's, read from the generated face** — a
// sentence copied into this file moves out of step the day the catalog
// is reworded (2026-09-28: 「只看不改」 became 「只读不改」 and three
// literals here went stale at once). `words` rather than `gui`: that
// name is this app's directory below.
import { gui as words } from "../src/gen/catalog.ts";

const gui = fileURLToPath(new URL("..", import.meta.url));
const PORT = Number(process.env.ACP_PORT ?? 1456);
const WIDE = 1482;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

const fail = (m) => {
  console.error(m);
  process.exitCode = 1;
};

/**
 * How far apart two inks must be to count as "a person can tell these
 * two lines apart", in L* (CIE lightness, 0–100).
 *
 * **3 is not a comfort threshold, it is a detection one**, and that is
 * deliberate: the claim being defended is only that the three states
 * are *distinguishable*, not that each is legible on its own — legibility
 * against the ground is `check-palette`'s subject and is asserted there.
 * A larger number here would start failing on hue-only differences that
 * a reader has no trouble with.
 */
const DELTA_L = 3;

/** The fixture, in the protocol's own shape.
 *
 * Three calls and two closings, on purpose: the third is left open, so
 * "running" is a state the fixture actually contains rather than one
 * inferred from the absence of a closing frame.
 *
 * The ids are claude's shape (`toolu_…`) because the face matches
 * updates to calls by id, and an id that is unique per call is the only
 * reason two calls to the same tool do not fold into one line. */
const frames = [
  // This default visual scenario is an active turn; Note bodies alone do
  // not assert the live Turning control fact used by the actual component.
  { kind: "turning" },
  {
    kind: "note",
    update: {
      update: {
        sessionUpdate: "user_message_chunk",
        content: { type: "text", text: "跑一下测试，然后读一下那个文件" },
      },
    },
  },
  // An edit, which carries its own diff — the payload shape khor's
  // 垫片 builds out of claude's `old_string`/`new_string`.
  { kind: "note", update: { update: { sessionUpdate: "tool_call", toolCallId: "toolu_ok", title: "Edit src/lib.rs", kind: "edit", status: "in_progress",
    rawInput: { file_path: "/w/khor/src/lib.rs", old_string: "let x = 1;", new_string: "let x = 2;" },
    locations: [{ path: "/w/khor/src/lib.rs" }],
    content: [{ type: "diff", path: "/w/khor/src/lib.rs", oldText: "let x = 1;", newText: "let x = 2;" }] } } },
  { kind: "note", update: { update: { sessionUpdate: "tool_call_update", toolCallId: "toolu_ok", status: "completed" } } },
  // A failed shell command that said why.
  { kind: "note", update: { update: { sessionUpdate: "tool_call", toolCallId: "toolu_bad", title: "跑一遍测试", kind: "execute", status: "in_progress",
    rawInput: { command: "cargo test -p khor-node", description: "跑一遍测试" } } } },
  { kind: "note", update: { update: { sessionUpdate: "tool_call_update", toolCallId: "toolu_bad", status: "failed",
    content: [{ type: "content", content: { type: "text", text: "error[E0425]: cannot find value `x`" } }] } } },
  // A call still running, with nothing behind it — the one line that
  // must **not** grow a control, because a control onto nothing is
  // worse than no control.
  { kind: "note", update: { update: { sessionUpdate: "tool_call", toolCallId: "toolu_run", title: "Grep kind_of", kind: "search", status: "in_progress" } } },
  // Batch 2. `used`/`size` are the shape claude actually puts on the
  // wire (captured 2026-08-30: 32126 tokens against a 1 000 000 window),
  // so the share the face prints is a real one and not a round number
  // chosen to make the arithmetic obvious.
  { kind: "note", update: { update: { sessionUpdate: "usage_update", used: 320000, size: 1000000, cost: { amount: 0.38777300000000003, currency: "USD" } } } },
  // Session names belong to the tab/list, never to the transcript body.
  { kind: "note", update: { update: { sessionUpdate: "session_info_update", title: "把工具调用的状态接上" } } },
  // A plan, which claude also never sends — its 128-tool list here has
  // nothing todo-shaped. Three entries so all three statuses are
  // present at once, which is what claim 9 measures them against.
  { kind: "note", update: { update: { sessionUpdate: "plan", entries: [
    { content: "读那个文件", status: "completed", priority: "medium" },
    { content: "改那个文件", status: "in_progress", priority: "high" },
    { content: "跑测试", status: "pending", priority: "low" },
  ] } } },
  {
    kind: "note",
    update: {
      update: {
        sessionUpdate: "agent_message_chunk",
        content: { type: "text", text: "一条跑完了，一条失败了，还有一条在跑。" },
      },
    },
  },
];

const row = (id, kind, title) => ({
  id, kind, title, word: "idle", at_ms: Date.now(), unread: 0, source: null,
  pinned: false, stale: false, category: "claude", group: "", face: null,
  hosted: true, can_control: kind === "gui", attachable: false, last: null, via: null, via_face: null, home: "gate",
});
const ROWS = [row("gui/acp-gate", "gui", "acp-gate-agent")];

/** Everything read off the painted conversation, in the page.
 *
 * The inks come back as the browser's own `rgb(...)` and are converted
 * out here. A gate that pulled the hex out of a token and parsed digits
 * from it would be reading the stylesheet rather than the screen — and
 * that exact shortcut once turned a red proof green in this repo. */
const probe = () => {
  const rgba = (s) => {
    const m = String(s).match(/rgba?\(([^)]+)\)/);
    if (!m) return null;
    const p = m[1].split(",").map((v) => Number(v.trim()));
    return { r: p[0], g: p[1], b: p[2], a: p.length > 3 ? p[3] : 1 };
  };
  /** The ground an element is actually painted on: the first ancestor
      with a background that is not fully transparent. */
  const groundOf = (el) => {
    for (let n = el; n; n = n.parentElement) {
      const c = rgba(getComputedStyle(n).backgroundColor);
      if (c && c.a > 0) return c;
    }
    return { r: 255, g: 255, b: 255, a: 1 };
  };
  /** **Composited, because the reading inks carry alpha.**
      `--muted-foreground` is `rgba(…, .6)`, and `getComputedStyle`
      hands that back with its alpha intact. Taking the first three
      numbers and calling it the colour measures a swatch nobody sees —
      it read L*93.9 for a grey that lands near 60 on the dark card, and
      it would let two lines that look identical pass as far apart. */
  const flatten = (fg, bg) => {
    const a = fg.a;
    return `rgb(${Math.round(fg.r * a + bg.r * (1 - a))}, ${Math.round(
      fg.g * a + bg.g * (1 - a),
    )}, ${Math.round(fg.b * a + bg.b * (1 - a))})`;
  };
  const opacityOf = el => {
    let opacity=1;
    for(let node=el;node;node=node.parentElement)opacity*=Number(getComputedStyle(node).opacity);
    return opacity;
  };
  const inkOf = el => {
    if(!el)return null;
    const color=rgba(getComputedStyle(el).color);
    return color?flatten({...color,a:color.a*opacityOf(el)},groundOf(el)):null;
  };
  const svgMark = svg => {
    if(!svg)return null;
    const style=getComputedStyle(svg),box=svg.getBoundingClientRect(),opacity=opacityOf(svg);
    const parts=[...svg.querySelectorAll('path,circle,polyline,line,rect,ellipse')].map(shape=>{
      const css=getComputedStyle(shape);let length=0;
      try{length=shape.getTotalLength();}catch{}
      const stroke=rgba(css.stroke),fill=rgba(css.fill);
      return {tag:shape.tagName.toLowerCase(),d:shape.getAttribute('d'),points:shape.getAttribute('points'),
        radius:shape.getAttribute('r'),length,
        painted:length>0 && opacityOf(shape)>0.05 && ((stroke?.a>0.05 && parseFloat(css.strokeWidth)>0) || fill?.a>0.05)};
    });
    return {visible:box.width>0 && box.height>0 && box.bottom>0 && box.top<innerHeight && box.right>0 && box.left<innerWidth
        && style.display!=='none' && style.visibility!=='hidden' && opacity>0.05 && parts.some(part=>part.painted),
      width:box.width,height:box.height,ink:inkOf(svg),parts,
      shape:JSON.stringify(parts.map(({tag,d,points,radius})=>({tag,d,points,radius}))),
      animated:svg.getAnimations().some(animation=>animation.playState==='running' && Number(animation.effect?.getTiming().duration)>0)};
  };
  const lines = [...document.querySelectorAll("[data-chat-tool]")].map((el) => {
    const line=el.querySelector('[data-slot="trace-line"]'), title=line?.querySelector('[data-slot="trace-title"]');
    return {
      status: el.getAttribute("data-tool-status"), kind: el.getAttribute("data-tool-kind"),
      openable: el.getAttribute("data-tool-open"), title: (title?.textContent ?? "").trim(),
      body: !!el.querySelector("[data-tool-body]"),
      // Only the activity carrier, never the edit/search/execute kind icon.
      activity:svgMark(line?.querySelector('[data-slot="trace-icon"] svg.lucide-loader-circle')),
      diff: !!el.querySelector("[data-tool-diff]"), out: (el.querySelector("[data-tool-out]")?.textContent ?? "").trim(),
      raw: title?getComputedStyle(title).color:null, ink:inkOf(title),
    };
  });
  // **Resolved by the engine, not parsed here.** Reading the custom
  // property gives back whatever the stylesheet literally wrote — a
  // hex, an `oklch(...)`, a `color-mix(...)` — and a gate that pulls
  // digits out of that string is comparing a token to a screen. The
  // first run of this gate did exactly that and reported "probe dead"
  // on a perfectly healthy `#ffb8ad`. So: paint the token onto a real
  // element and read what the browser resolved it to, which is the same
  // `rgb(...)` the line under test comes back as.
  const anchor = document.querySelector("[data-chat-tool]") ?? document.body;
  const swatch = document.createElement("span");
  swatch.style.cssText = "position:absolute;left:-9999px;color:var(--destructive)";
  anchor.appendChild(swatch);
  const fgT = rgba(getComputedStyle(swatch).color);
  const failedToken = fgT ? flatten(fgT, groundOf(anchor)) : null;
  swatch.remove();
  // The positive control for claim 0: something this fixture certainly
  // paints, found by a different selector than the one under test.
  const paragraphs = document.querySelectorAll("[data-chat-column] p").length;
  const transcript = document.querySelector("[data-chat-column]");
  const planEls = [...document.querySelectorAll("[data-plan-entry]")];
  const planRows = planEls.map((el) => {
    const title=el.querySelector('[data-slot="trace-title"]');
    return {
      status: el.getAttribute("data-plan-status"), text: (title?.textContent ?? "").trim(),
      ink:inkOf(title), opacity:opacityOf(el),
      mark:svgMark(el.querySelector('[data-slot="trace-icon"] svg')),
    };
  });
  const title = document.querySelector("[data-chat-title]");
  const modeEl = document.querySelector("[data-lab-execution-badge]");
  const pendingFiles = [...document.querySelectorAll("[data-chat-pending-file]")].map(el => el.getAttribute("data-chat-pending-file"));
  const hasInput = !!document.querySelector("[data-chat-input]");
  return {
    lines, failedToken, paragraphs,
    transcript: transcript?.innerText.trim() ?? null,
    plan: planRows, pendingFiles, hasInput,
    mode: modeEl ? (modeEl.textContent ?? "").trim() : null,
    title: title ? (title.textContent ?? "").trim() : null,
    column: !!document.querySelector("[data-chat-column]"),
    input: !!document.querySelector("[data-chat-input]"),
    text: document.body.innerText,
  };
};

/** sRGB → L*. The same conversion `check-palette` uses. */
const lstar = (rgb) => {
  const m = String(rgb).match(/rgba?\(([^)]+)\)/);
  if (!m) return null;
  const [r, g, b] = m[1].split(",").slice(0, 3).map((v) => Number(v.trim()) / 255);
  const lin = (c) => (c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4));
  const Y = 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
  return Y > 216 / 24389 ? 116 * Math.cbrt(Y) - 16 : Y * 24389 / 27;
};

/** CIE76 on browser-composited RGB: hue as well as weight can carry error. */
const inkDistance=(a,b)=>{
  const lab=rgb=>{
    const match=String(rgb).match(/rgba?\(([^)]+)\)/);if(!match)return null;
    const values=match[1].split(',').slice(0,3).map(value=>Number(value.trim())/255);
    const [r,g,b]=values.map(value=>value<=0.04045?value/12.92:((value+0.055)/1.055)**2.4);
    const f=value=>value>216/24389?Math.cbrt(value):(24389/27*value+16)/116;
    const x=f((0.4124564*r+0.3575761*g+0.1804375*b)/0.95047);
    const y=f(0.2126729*r+0.7151522*g+0.0721750*b),z=f((0.0193339*r+0.1191920*g+0.9503041*b)/1.08883);
    return [116*y-16,500*(x-y),200*(y-z)];
  };
  const left=lab(a),right=lab(b);return left&&right?Math.hypot(...left.map((value,index)=>value-right[index])):null;
};

async function checkConversations() {
let vite = null;
let browser = null;
try {
  vite = await createServer({root: gui, server: {port: PORT, strictPort: true, hmr: false}});
  await vite.listen();

  browser = await chromium.launch({ channel: "chrome", headless: true, args: ["--no-proxy-server"] });

  // Read current production controls through the same actions a person takes.
  // This replaces retired composer metadata; no values come from the fixture feed.
  const inspectControls = async (page) => {
    const permissionButton=page.locator('[data-chat-mode-menu]');
    let modeMenu=null;
    if (await permissionButton.count() && await permissionButton.isEnabled()) {
      await permissionButton.click();
      const modes=page.locator('[data-chat-mode-list]');
      const picked=modes.getByRole('menuitemradio',{checked:true});
      modeMenu={id:await picked.getAttribute('data-mode-option'),text:await picked.getAttribute('aria-label'),menuRole:await modes.getAttribute('role')};
      await page.keyboard.press('Escape');
      await modes.waitFor({state:'hidden'});
    }
    const modeFact=await page.locator('[data-chat-mode]').allTextContents();
    await page.locator('[data-lab-session-settings]').click();
    const menu = page.locator('[data-lab-preferences]');
    await menu.waitFor();
    const options=[];
    const selectedModel=menu.getByRole('menuitemradio',{checked:true});
    if(await selectedModel.count()) {
      options.push({id:await selectedModel.locator('..').getAttribute('data-session-choice'),
        text:await selectedModel.getAttribute('aria-label'),value:await selectedModel.getAttribute('data-option-value'),menuRole:await menu.getAttribute('role')});
    }
    await menu.locator('[data-session-more-settings]').click();
    const root = await menu.evaluate((element) => {
      const facts = Object.fromEntries([...element.querySelectorAll('.composer-lab-fact')].map(row =>
        [...row.children].map(child => (child.textContent ?? '').trim())));
      const agent = [...element.querySelectorAll('[data-slot="dropdown-menu-label"]')]
        .map(row => (row.textContent ?? '').trim()).find(text => text.endsWith('· 会话设置'));
      return {facts, agentIdentity: agent?.replace(/\s*· 会话设置$/, '') ?? null,
        controls: [...element.querySelectorAll('[data-lab-option]')].map(row => ({
          id: row.getAttribute('data-lab-option'), role: row.getAttribute('role'),
          on: row.getAttribute('aria-checked'), tag: row.tagName.toLowerCase(),
          summary: (row.querySelector('.composer-lab-menu-value')?.textContent ?? '').trim(),
          text: (row.textContent ?? '').trim(),
        })),
      };
    });
    const cost = await page.evaluate(() => document.body.innerText.match(/.{0,12}(\$|USD|0\.39).{0,12}/)?.[0] ?? '');
    for (const control of root.controls) {
      if (control.role === 'menuitemcheckbox') {
        options.push(control);
        continue;
      }
      await menu.locator(`[data-lab-option="${control.id}"]`).click();
      const selected = menu.locator('[role="menuitemradio"][data-state="checked"]');
      await selected.waitFor();
      const value = await selected.evaluate(row => ({
        id: row.getAttribute('data-option-value'),
        name: [...row.querySelectorAll(':scope > span')].map(child => (child.textContent ?? '').trim()).find(Boolean) ?? '',
      }));
      assert.equal(control.summary, value.name, `${control.id}: drawn summary matches the selected choice`);
      const choice = {...control, text: value.name, value: value.id, menuRole: await menu.getAttribute('role')};
      if (control.id === 'execution-permission') modeMenu = {...choice, id: value.id};
      else options.push(choice);
      await menu.locator('[data-session-menu-back]').click();
    }
    await menu.getByRole('menuitem', {name: '模型详情', exact: true}).click();
    const modelReported = await menu.locator('[data-lab-model-id]').textContent();
    await page.keyboard.press('Escape');
    await menu.waitFor({state: 'hidden'});
    return {modeMenu, options, permission: modeMenu?.text ?? modeFact[0] ?? root.facts['执行权限'] ?? null,
      agentIdentity: root.agentIdentity, modelReported,
      usage: root.facts['上下文'] === undefined ? null : {share: root.facts['上下文'], cost},
    };
  };

  const look = async ({ scheme, motion, frames: override, paste = false, openTools = false, send = false, startup = false, authentication = false, readiness = false, width = WIDE }) => {
    const feed = override ?? frames;
    const ctx = await browser.newContext({
      viewport: { width, height: 900 },
      colorScheme: scheme,
      reducedMotion: motion,
      deviceScaleFactor: 1,
    });
    const page = await ctx.newPage();
    const errs = [];
    page.on("pageerror", (e) => errs.push(String(e)));
    const json = (b) => (r) => r.fulfill({ contentType: "application/json", body: JSON.stringify(b) });
    // The current lock reader fails closed: this isolated scenario explicitly
    // says its private fixture has no PIN/lock, rather than relying on a failed read.
    await page.route("**/lock_state", json({on: false, has_pin: false, timeout_min: 0,
      timeouts: [0, 1, 5, 15, 60], pin_min: 6, system_door: false}));
    await page.route("**/sessions", json(ROWS));
    // The row's own machine. `home: "gate"` on the row points here, and
    // without it the list paints nothing — which arrives as a click
    // timeout rather than as an empty list, so it reads like the page
    // hung.
    await page.route("**/devices", json([{
      id: "e".repeat(64), name: "gate", me: true, face: null, pinned: false,
      vitals: null, hop: null, sponsor: null, watch: [], watched: null, seat: { left: 50, top: 50 }, hosts: true,
    }]));
    await page.route("**/quota", json({ quota: null, trouble: null }));
    await page.route("**/dir_pins", json([]));
    await page.route("**/web_pins", json([]));
    await page.route("**/recents", json([]));
    // What the face actually put on the wire when 发送 was pressed.
    // **Attaching and sending are two claims**: a chip on screen and a
    // frame carrying the file are different facts, and the first is
    // satisfied by a send path that drops the second.
    const sent = [];
    const auth=authentication?authenticationRetryFixture('gui/acp-gate'):null;
    if(auth)await page.route("**/chat_control", async route => {
      const args=route.request().postDataJSON();
      assert.equal(args.lease,admittedLease,'authentication uses the actual claimed attachment');
      await route.fulfill({contentType:'application/json',body:JSON.stringify(auth.control(args))});
    });
    await page.route("**/chat_say", (r) => {
      try {
        sent.push(JSON.parse(r.request().postData() ?? "{}"));
      } catch {
        sent.push(null);
      }
      if(auth)auth.say(sent.at(-1));
      r.fulfill({ contentType: "application/json", body: "null" });
    });
    let served = false, admittedLease;
    const lateFrames=[];
    const uploads = [];
    await page.route(/\/chat_put\?/, async route => {
      const query = new URL(route.request().url()).searchParams;
      const name = query.get('name');
      const bytes = route.request().postDataBuffer();
      if (query.get('id') !== 'gui/acp-gate' || query.get('lease') !== admittedLease || !['shot.png','main.rs'].includes(name) || !bytes?.length) {
        errs.push('invalid attachment fixture upload');
        return route.fulfill({status: 400, body: 'invalid attachment fixture upload'});
      }
      const path = `/synthetic/khor-drop/${name}`;
      await route.fulfill({contentType: 'application/json', body: JSON.stringify(path)});
      uploads.push({name, path, bytes: bytes.length});
    });
    await routeCanonicalChat(page, {ids: ['gui/acp-gate'], onOpen: (_id, lease) => {admittedLease = lease;}, takeFrames: () => {
      if(auth)return auth.takeFrames();
      if(lateFrames.length)return lateFrames.splice(0);
      if (served) return [];served = true;return feed;
    }});
    await page.goto(`http://localhost:${PORT}/?bridge=${PORT}`, { waitUntil: "load" });
    await wait(900);
    await page.locator("[data-list] [data-row-open]").nth(0).click();
    await wait(1200);
    if (!override || openTools) {
      for (const toggle of await page.locator('[data-chat-older-tools][aria-expanded="false"]').all()) await toggle.click();
    }
    if (openTools) {
      // **Opened for real, not asserted from a flag.** A line that
      // wears `data-tool-open=no` is claiming it can open; only
      // pressing it shows whether anything is behind the claim.
      const toggles = await page.locator("[data-tool-toggle]").all();
      for (const t of toggles) await t.click();
      await wait(400);
    }
    if (paste) {
      // A real paste event carrying a real PNG. Synthesised rather than
      // driven through the OS clipboard because the OS clipboard is not
      // available here — but the event is the browser's own
      // `ClipboardEvent` with a `File` in its items, which is exactly
      // what the handler reads.
      await page.evaluate(() => {
        const png = Uint8Array.from(atob(
          "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="
        ), (c) => c.charCodeAt(0));
        const file = new File([png], "shot.png", { type: "image/png" });
        // A source file with **no MIME type**, which is what the OS
        // reports for `.rs` here — the case a type-only test would
        // wrongly pass by never exercising.
        const doc = new File(["fn main() {}\n"], "main.rs", { type: "" });
        const dt = new DataTransfer();
        dt.items.add(file);
        dt.items.add(doc);
        const box = document.querySelector("[data-chat-input]");
        box?.dispatchEvent(new ClipboardEvent("paste", { clipboardData: dt, bubbles: true }));
      });
      const stack=page.locator('[data-composer-attachment-count="2"]');
      await stack.click();
      for (const name of ['shot.png','main.rs']) await page.locator(`[data-chat-pending-file="${name}"]`).waitFor();
      assert.equal(uploads.length,0,'Files stay in the draft until Send');
      await stack.click();
    }
    // Opening settings would disturb the very first view of the conversation.
    if (startup) await page.locator('[data-chat-column]').first().waitFor();
    const controls = startup ? {} : await inspectControls(page);
    const out = {...await page.evaluate(probe), ...controls};
    if (paste && !send) {
      assert(await page.locator('[data-chat-send]').isDisabled(),'A draft waits for the agent handshake before sending');
      await page.locator('[data-chat-input]').press('Enter');
      assert.equal(sent.length,0);
      assert.equal(uploads.length,0);
    }
    if (send) {
      await page.locator("[data-chat-input]:not([inert], [inert] *)").fill("看看这个");
      await Promise.all([
        page.waitForResponse("**/chat_say"),
        page.locator("[data-chat-send]:not([inert], [inert] *)").click(),
      ]);
    }
    if(readiness){
      const input=page.locator('[data-chat-input]:not([inert], [inert] *)');
      const draft='  接管尚未就绪时保留首条草稿  ';
      await input.fill(draft);assert(await page.locator('[data-chat-send]:not([inert], [inert] *)').isDisabled());
      await input.press('Enter');
      assert.equal(await input.inputValue(),draft,'unready Enter preserves exact text and whitespace');
      assert.equal(sent.length,0,'unready Enter never writes a message');
      assert.equal((await page.locator('[data-chat-scroll]:visible').innerText()).includes(draft.trim()),false,'blocked intent is not painted as sent');
      lateFrames.push({kind:'agent',name:'reg',replays:true,images:false,embeds:false,lists:false,needs_login:false});
      await page.waitForFunction(()=>[...document.querySelectorAll('[data-chat-send]')].some(button=>!button.closest('[inert]')&&!button.disabled));
      assert.equal(await input.inputValue(),draft,'handshake does not clear the pending draft');
      assert.equal(sent.length,0,'readiness never replays the blocked Enter automatically');
      await Promise.all([page.waitForResponse('**/chat_say'),input.press('Enter')]);
      assert.equal(sent.length,1,'another explicit Enter sends exactly once');assert.equal(sent[0].text,draft.trim());assert.equal(sent[0].id,'gui/acp-gate');
    }
    const authenticated=auth?await checkAuthenticationRetry(page,auth):null;
    await ctx.close();
    return { ...out, errs, scheme, motion, sent, uploads, authenticated };
  };

  const WANT = ["completed", "failed", "in_progress"];

  // A live host has already opened its session. Older hosts set needs_login
  // whenever a login method exists, including when the session is usable.
  for (const [label, legacy, replays] of [
    ["NoLoad canonical source", false, false],
    ["older host with login options", true, true],
    ["ordinary agent", false, true],
  ]) {
    const frames = [{ kind: "agent", name: "reg", replays, images: false, embeds: false, lists: false, needs_login: legacy }];
    if (legacy) frames.push({kind:"capabilities", capabilities:{authMethods:[{type:"agent",id:"login",name:"Sign in"}]}});
    if (!replays) frames.push({kind:"note",update:{update:{sessionUpdate:"agent_message_chunk",content:{type:"text",text:"Captured NoLoad history"}}}});
    const m = await look({ scheme: "dark", motion: "no-preference", frames, send: legacy, startup: true });
    assert.deepEqual(m.errs, [], label);
    assert(m.column && m.input, label);
    if (!replays) assert(m.text.includes("Captured NoLoad history"), label);
    else assert.equal(m.transcript, "", label);
    assert(!m.text.includes(words.chat_needs_login) && !m.text.includes(words.chat_empty), label);
    if (legacy) assert.deepEqual(m.sent.map(body => body?.text), ["看看这个"], "send the first message exactly once");
  }

  for(const width of [WIDE,390]) {
    const waiting=await look({scheme:"dark",motion:"reduce",frames:[],startup:true,readiness:true,width});
    assert.deepEqual(waiting.errs,[]);
    const result=await look({scheme:"dark",motion:"reduce",frames:[],startup:true,authentication:true,width});
    assert.deepEqual(result.errs,[]);assert.equal(result.authenticated.attempts,2);assert.equal(result.authenticated.sends,1);
    assert.equal(result.authenticated.session,'gui/acp-gate');
  }
  console.log("PASS empty conversation, legacy login options, explicit auth refusal with retained draft, sign-in retry and same-session canonical send");
  if (process.argv.includes("--startup-only")) return;

  // ── the mode marker ──────────────────────────────────────────────
  //
  // Default reports no nondefault permission. The current header exposes
  // the other words as actual configuration facts (or selected choices);
  // positive neighboring rows keep the default negative from passing for free.
  for (const [id, want] of [
    ["plan", words.chat_mode_plan],
    ["acceptEdits", words.chat_mode_accept_edits],
    ["bypassPermissions", words.chat_mode_bypass],
    // A mode this face has never heard of is still not the default.
    ["someFutureMode", "someFutureMode"],
    ["default", null],
  ]) {
    const m = await look({
      scheme: "dark",
      motion: "no-preference",
      frames: [
        { kind: "note", update: { update: { sessionUpdate: "current_mode_update", currentModeId: id } } },
      ],
    });
    if (m.errs.length) fail(`mode/${id}: the page threw — ${m.errs[0]}`);
    if (!m.column) {
      fail(`mode/${id}: probe dead — the conversation face never painted`);
      continue;
    }
    if (want === null) {
      if (m.permission !== null || m.mode !== null) {
        fail(`mode/${id}: the ordinary mode drew ${JSON.stringify(m.permission ?? m.mode)} — a marker that is always there is not one`);
      } else {
        console.log(`mode · ${id}: silent, as it must be`);
      }
    } else if (m.permission !== want) {
      fail(`mode/${id}: drew ${JSON.stringify(m.permission)}, wanted ${JSON.stringify(want)}`);
    } else {
      console.log(`mode · ${id}: ${m.permission}`);
    }
  }

  // ── batch 3a: what can be set ────────────────────────────────────
  //
  // 11. a `settings` frame reaches the screen as controls: the mode
  //     menu wearing the current mode's word, a select wearing its
  //     current value's name, a switch wearing its position. The frame
  //     is the host's (`GuiNote::Settings`), sent whole, so what is
  //     asserted is that the face paints from it and not from the
  //     `current_mode_update` note beside it — the fixture carries no
  //     such note, which is the control: with the menu drawn from the
  //     settings frame alone, the marker (claim above) must stay off,
  //     because the same word drawn twice is the thing the menu
  //     replaced.
  {
    const m = await look({
      scheme: "dark",
      motion: "no-preference",
      frames: [
        {
          kind: "settings",
          settings: {
            modes: {
              currentModeId: "plan",
              availableModes: [
                { id: "default", name: "default" },
                { id: "plan", name: "plan" },
                { id: "someFutureMode", name: "Future" },
              ],
            },
            options: [
              {
                id: "model", name: "Model", type: "select", currentValue: "b",
                options: [{ value: "a", name: "Small" }, { value: "b", name: "Large" }],
              },
              { id: "fast", name: "Fast", type: "boolean", currentValue: true },
            ],
          },
        },
      ],
    });
    if (m.errs.length) fail(`settings: the page threw — ${m.errs[0]}`);
    if (!m.column) {
      fail("settings: probe dead — the conversation face never painted");
    } else {
      if (!m.modeMenu) {
        fail("settings: no mode menu for an agent that listed modes");
      } else if (m.modeMenu.text !== words.chat_mode_plan || m.modeMenu.id !== "plan") {
        fail(`settings: the mode menu wears ${JSON.stringify(m.modeMenu)}, wanted ${words.chat_mode_plan}/plan`);
      } else {
        console.log(`settings · mode menu: ${m.modeMenu.text}`);
      }
      // Each values control must actually open its choice page in the
      // current single configuration menu, not only print a setting name.
      for (const [what, got] of [["the mode menu", m.modeMenu], ["the model select", m.options.find((o) => o.id === "model")]]) {
        if (got && got.menuRole !== "menu") {
          fail(`settings: ${what} did not open its current choice page in a menu (${JSON.stringify(got.menuRole)})`);
        }
      }
      if (m.mode !== null) {
        fail(`settings: the marker drew ${JSON.stringify(m.mode)} beside a menu wearing the same word`);
      }
      const model = m.options.find((o) => o.id === "model");
      const fast = m.options.find((o) => o.id === "fast");
      if (!model || !model.text.includes("Large") || model.value !== "b") {
        fail(`settings: the select wears ${JSON.stringify(model)}, wanted its current value's name (Large)`);
      } else {
        console.log(`settings · select: ${model.text}`);
      }
      if (!fast || fast.on !== "true") {
        fail(`settings: the switch wears ${JSON.stringify(fast)}, wanted aria-checked true`);
      } else {
        console.log(`settings · switch: ${fast.text} on`);
      }
    }
    // The control arm: a frame that lists nothing draws no row at all.
    const none = await look({
      scheme: "dark",
      motion: "no-preference",
      frames: [{ kind: "settings", settings: { modes: null, options: [] } },],
    });
    if (none.modeMenu || none.options.length) {
      fail("settings: an agent with nothing to set must draw no controls");
    } else {
      console.log("settings · nothing listed: nothing drawn");
    }
  }

  // Current settings may omit a selected model. Preserve body/mode/composer
  // and absence-of-invented-model/usage assertions without an old host codec.
  {
    const m = await look({
      scheme: "dark",
      motion: "no-preference",
      frames: [
        { kind: "agent", name: "claude", replays: true, images: true, embeds: true, lists: false, needs_login: false },
        {
          kind: "settings",
          settings: {
            modes: {
              currentModeId: "default",
              availableModes: [
                { id: "default", name: "Default" },
                { id: "acceptEdits", name: "Accept Edits" },
                { id: "plan", name: "Plan Mode" },
              ],
            },
            options: [],
          },
        },
        { kind: "note", update: { sessionId: "s", update: { sessionUpdate: "user_message_chunk", content: { type: "text", text: "旧宿主上的一句话" } } } },
        { kind: "note", update: { sessionId: "s", update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "旧宿主的回答" } } } },
      ],
    });
    if (m.errs.length) fail(`optional model: the page threw — ${m.errs[0]}`);
    if (!m.column || !m.input) {
      fail(`optional model: the conversation did not draw (column ${m.column}, input ${m.input})`);
    } else {
      for (const said of ["旧宿主上的一句话", "旧宿主的回答"]) {
        if (!m.text.includes(said)) fail(`optional model: ${JSON.stringify(said)} is not on the page`);
      }
      if (!m.modeMenu || m.modeMenu.id !== "default") {
        fail(`optional model: the mode seat wears ${JSON.stringify(m.modeMenu)}, wanted the selected execution permission (default)`);
      }
      if (m.usage) fail(`optional model: a context dial was drawn with no reading from the host (${JSON.stringify(m.usage)})`);
      if (!/claude/i.test(m.agentIdentity ?? "")) fail(`optional model: reported agent identity is missing (${JSON.stringify(m.agentIdentity)})`);
      if (m.modelReported !== "宿主未报告模型") fail(`optional model: an unreported model was invented (${JSON.stringify(m.modelReported)})`);
      if (!m.errs.length) console.log("optional model · current payload draws: words, selected default, reported identity, no usage/model");
    }
  }

  // ── batch 3b: paths plus independent inline image gate ───────────
  // The existing path-upload contract is independent of both capability
  // bits. Only images controls the additional inline image payload. A
  // draft created before the handshake waits for it before uploading.
  for (const [label, agentFrame, wantInline] of [
    ["images only", { kind: "agent", name: "reg", replays: true, images: true, embeds: false, lists: false, needs_login: false }, true],
    ["files only", { kind: "agent", name: "reg", replays: true, images: false, embeds: true, lists: false, needs_login: false }, false],
    ["both", { kind: "agent", name: "reg", replays: true, images: true, embeds: true, lists: false, needs_login: false }, true],
    ["neither", { kind: "agent", name: "reg", replays: true, images: false, embeds: false, lists: false, needs_login: false }, false],
    ["not said yet", null, false],
  ]) {
    const m = await look({
      scheme: "dark", motion: "no-preference", frames: agentFrame ? [agentFrame] : [], paste: true, send: !!agentFrame,
    });
    if (m.errs.length) fail(`images/${label}: the page threw — ${m.errs[0]}`);
    if (!m.hasInput) {
      fail(`images/${label}: probe dead — the composer never drew, so nothing below means anything`);
      continue;
    }
    const names = ['main.rs', 'shot.png'];
    assert.deepEqual([...m.pendingFiles].sort(),names,'Both pasted files appear in the draft');
    if (!agentFrame) continue;
    if (m.uploads.length !== 2 || JSON.stringify(m.uploads.map(file => file.name).sort()) !== JSON.stringify(names) || m.uploads.some(file => file.bytes <= 0))
      fail(`attach/${label}: expected two completed nonempty uploads, got ${JSON.stringify(m.uploads)}`);
    const body = m.sent[0];
    if (m.sent.length !== 1 || !body) {
      fail(`attach/${label}: one Send must produce exactly one chat_say, got ${m.sent.length}`);
      continue;
    }
    if (!body.text?.startsWith('看看这个') || m.uploads.some(file => !body.text.split('\n').includes(`@${file.path}`)))
      fail(`attach/${label}: sent text did not retain both actual upload paths: ${JSON.stringify(body.text)}`);
    const inline = body.images ?? [];
    if (inline.length !== (wantInline ? 1 : 0) || (wantInline && (inline[0]?.[0] !== 'image/png' || !inline[0]?.[1])))
      fail(`attach/${label}: inline image must independently follow images=${wantInline}: ${JSON.stringify(inline)}`);
    else console.log(`attach · ${label}: two completed uploads / two draft files / both returned paths sent / inline=${inline.length}`);
  }

  // ── batch 4: the wizard reaches what only the CLI could ──────────
  //
  // Two things live behind `khor agents` and nowhere else: the shipped
  // registry snapshot, and what a registered agent said about its own
  // past conversations. Somebody who never opens a terminal has no way
  // to either — so these claims are about a door existing, and about
  // the door not lying once it is open.
  //
  // 13. **the four answers stay four sentences.** This is the one that
  //     collapses: an empty list makes 「还没问过」, 「它答不了」 and
  //     「它说它没有」 into one shape, and the person's next move
  //     differs in all three (go ask / stop asking / open a new one).
  //     Asserted per case *and* pairwise-distinct — a face with three
  //     branches and one sentence satisfies every per-case check that
  //     only looks for non-empty text.
  // 14. **nothing asks on its own.** Asking starts an agent process
  //     (1.5s measured warm, 5.64s cold); reading what was recorded is
  //     0.017s. So the
  //     count of `agent_ask` after opening the dialog and sitting
  //     through two poll ticks must be **zero**, and one press must
  //     make it exactly one. The positive control is `agent_seen`
  //     having been called at all — otherwise "no asks" is satisfied
  //     by a face that never spoke to the backend.
  // 15. the snapshot's two halves are drawn as two halves: a startable
  //     entry grows 接进来, one that ships a binary grows a sentence
  //     and **no control**. The negative half needs the positive one in
  //     the same run, because "no button" is free for a panel that
  //     never rendered.
  // 17. **the dialog does not burst.** Every claim above reads
  //     attributes and text, and all of them passed on a build whose
  //     conversation rows painted their cwd and their date *outside*
  //     the dialog — the 问一次 button pushed off-screen with them,
  //     and the 目录 box, which this batch never touched, dragged out
  //     with it. `DialogContent` is a grid and a grid item defaults to
  //     `min-width: auto`, so one long cwd widens the whole box and
  //     `truncate` never fires. **A gate that only asks the DOM what it
  //     contains cannot see this**, which is the same lesson as
  //     measuring computed style rather than reading the token: ask the
  //     engine where things landed.
  // 16. attaching goes out **by id**, and opening one of the listed
  //     conversations goes out as a resume carrying that agent and that
  //     id. A row on screen and a frame on the wire are different
  //     facts, and the first is satisfied by a click that sends
  //     nothing (`attach`'s precedent above).
  //
  // The 40/22/18 counts are **not** asserted here: they are the
  // table's, not the face's, and `khor_gui_core::agents`' own test
  // holds them. A second copy of those numbers in a JS fixture would
  // be a number that drifts from the table it claims to describe.
  const KNOWN_FIXTURE = [
    { id: "gemini", name: "Gemini CLI", about: "Google's official CLI for Gemini",
      argv: "npx -y @google/gemini-cli@0.57.0 --acp" },
    { id: "claude-acp", name: "Claude Agent", about: "ACP wrapper for Anthropic's Claude",
      argv: "npx -y @agentclientprotocol/claude-agent-acp@0.70.0" },
    // The other half of the table: real agents khor has no argv for.
    { id: "goose", name: "goose", about: "A local, extensible, open source AI agent", argv: null },
    { id: "cursor", name: "Cursor", about: "Cursor's coding agent", argv: null },
  ];
  const SEEN_ROWS = [
    { id: "sess-a", cwd: "/w/khor", title: "接上注册表", updated_at: "2026-08-30T10:00:00Z" },
    { id: "sess-b", cwd: "/w/other", title: null, updated_at: null },
  ];

  /** Opens the wizard and reads the two new sections off it.
   *
   * `seen` is the `agent_seen` answer under test; `registered` is what
   * `agents` returns. Every call the face makes is counted, because
   * two of these claims are about a call **not** happening. */
  const wizard = async ({
    seen,
    known = KNOWN_FIXTURE,
    registered = [{ name: "gemini", command: "npx gemini" }],
    pick = "gemini",
    settle = 900,
    press = null,
    attachId = null,
    resumeId = null,
    // **Which door** (docs/SHELL.md 第八轮): the registry and attaching
    // stay in 新建; what an agent said it has moved to 导入 whole.
    door = "import",
  }) => {
    const ctx = await browser.newContext({
      viewport: { width: WIDE, height: 900 },
      colorScheme: "dark",
      reducedMotion: "no-preference",
      deviceScaleFactor: 1,
    });
    const page = await ctx.newPage();
    const errs = [];
    page.on("pageerror", (e) => errs.push(String(e)));
    const json = (b) => (r) => r.fulfill({ contentType: "application/json", body: JSON.stringify(b) });
    await page.route("**/lock_state", json({on: false, has_pin: false, timeout_min: 0,
      timeouts: [0, 1, 5, 15, 60], pin_min: 6, system_door: false}));
    await page.route("**/sessions", json([]));
    const fixtureHome = "a".repeat(64);
    await page.route("**/devices", json([{id: fixtureHome, name: "alpha", me: true,
      face: null, pinned: false, vitals: null, hop: null, sponsor: null, watch: [], watched: null,
      seat: {left: 50, top: 50}, hosts: true}]));
    const savedAnswer = seen.said === "unasked" ? seen : {...seen, home: fixtureHome};
    await page.route("**/quota", json({ quota: null, trouble: null }));
    await page.route("**/dir_pins", json([]));
    await page.route("**/web_pins", json([]));
    await page.route("**/recents", json([]));
    await page.route("**/agents", json(registered));
    await page.route("**/agents_known", json(known));
    await page.route("**/agents_known_taken", json(["2026-08-30", 40, 22]));
    const calls = { seen: 0, ask: 0 };
    const sent = { register: [], resume: [] };
    await page.route("**/agent_seen", (r) => {
      calls.seen += 1;
      r.fulfill({ contentType: "application/json", body: JSON.stringify(savedAnswer) });
    });
    await page.route("**/agent_ask", (r) => {
      calls.ask += 1;
      r.fulfill({ contentType: "application/json", body: JSON.stringify(savedAnswer) });
    });
    await page.route("**/register_known_agent", (r) => {
      try {
        sent.register.push(JSON.parse(r.request().postData() ?? "{}"));
      } catch {
        sent.register.push(null);
      }
      r.fulfill({ contentType: "application/json", body: "null" });
    });
    // What the agent said, as the node offers it among the candidates:
    // one row per conversation, spelled `acp:<agent>:<its id>`.
    const offered = seen.said === "sessions"
      ? seen.rows.map((r) => ({
          id: `acp:${registered[0].name}:${r.id}`,
          form: "gui",
          machine: "alpha",
          device: "a".repeat(64),
          title: r.title ?? "",
          place: r.cwd || null,
          at_ms: r.updated_at ? Date.parse(r.updated_at) : 0,
          category: null,
          agent: registered[0].name,
          command: null,
        }))
      : [];
    await page.route("**/import_candidates", json(offered));
    await page.route("**/import_sessions", (r) => {
      try {
        sent.resume.push(JSON.parse(r.request().postData() ?? "{}"));
      } catch {
        sent.resume.push(null);
      }
      r.fulfill({ contentType: "application/json", body: JSON.stringify(["tui/resumed"]) });
    });
    await page.goto(`http://localhost:${PORT}/?bridge=${PORT}`, { waitUntil: "load" });
    await wait(700);
    // The door is the sessions landing's ＋ menu item of that name — its
    // one home since 2026-09-30 (「一个动作只有一个家」): ＋ holds 新会话…
    // and 导入…, R0 holds neither, and 新会话 no longer carries an 导入 of
    // its own. 新会话… makes a new tab whose page is the wizard (UX-45).
    await page.locator("[data-side-head] [data-pane-new]").click();
    await wait(300);
    await page.locator(`[role="menu"] [data-new-item="${door}"]`).click();
    await wait(400);
    let newAgentChoices = 0;
    if (door === "new") {
      await page.locator('[data-new-session-launch]').getByRole('combobox').click();
      const choices = page.getByRole('listbox');
      await choices.waitFor();
      newAgentChoices = await choices.locator('[data-choice-option^="agent:"]').count();
      if (attachId !== null) {
        await choices.locator('[data-choice-option="manage"]').click();
        await page.locator('[data-launch-manage]').getByRole('button', {name: words.launch_attach_agent, exact: true}).click();
        await page.locator('[data-launch-catalog-rows] > div').first().waitFor();
        await wait(400);
      } else if (pick) {
        await choices.locator(`[data-choice-option="agent:${pick}"]`).click();
        await wait(400);
      } else await page.keyboard.press('Escape');
    }
    const panel = attachId !== null
      ? await page.evaluate(labels => {
          const rows = [...document.querySelectorAll('[data-launch-catalog-rows] > div')].map(el => {
            const lines = el.querySelector(':scope > div');
            return {
              name: (lines?.children[0]?.textContent ?? '').trim(),
              detail: (lines?.children[1]?.textContent ?? '').trim(),
              attach: [...el.querySelectorAll('button')].some(button => button.textContent?.trim() === labels.attach),
              byhand: [...el.querySelectorAll(':scope > span')].some(span => span.textContent?.trim() === labels.byhand),
              attached: [...el.querySelectorAll(':scope > span')].some(span => span.textContent?.trim() === labels.attached),
            };
          });
          const t = document.querySelector('[data-launch-catalog] > span');
          return { rows, taken: (t?.textContent ?? '').trim() };
        }, {attach: words.new_session_attach, byhand: words.new_session_byhand, attached: words.new_session_attached})
      : null;
    if (attachId !== null && attachId !== "") {
      const target = known.find(entry => entry.id === attachId);
      assert(target, 'the intended registry ID has a distinct visible fixture name');
      await page.locator('[data-launch-catalog-rows] > div').filter({has: page.getByText(target.name, {exact: true})})
        .getByRole('button', {name: words.new_session_attach, exact: true}).click();
      await wait(600);
    }
    // **Two poll ticks (POLL_MS is 2000).** The claim is that nothing
    // on a timer asks, and a window shorter than the timer measures
    // the sampling rather than the system.
    await wait(settle);
    const before = { ...calls };
    if (press) {
      await page.locator("[data-agent-ask]").first().click();
      await wait(600);
    }
    if (resumeId) {
      // A tap imports it and opens it (IMPORT-BRIEF).
      await page.locator(`[data-import-row="acp:${registered[0].name}:${resumeId}"]`).click();
      await wait(900);
    }
    const out = await page.evaluate(({door, newAgentChoices}) => {
      const box = document.querySelector("[data-agent-seen]");
      return {
        // Null and "" are different: no section at all versus a section
        // that drew nothing.
        said: box ? box.getAttribute("data-said") : null,
        text: box
          ? (box.querySelector("[data-agent-seen-text]")?.textContent ?? "").trim()
          : null,
        rows: [...document.querySelectorAll('[data-import-row^="acp:"]')].map((el) => ({
          id: el.getAttribute("data-import-row"),
          text: (el.textContent ?? "").trim(),
          title: (el.querySelector("[data-import-title]")?.textContent ?? "").trim(),
          where: (el.querySelector("[data-import-where]")?.textContent ?? "").trim(),
          path: el.querySelector("[data-import-where]")?.getAttribute("title") ?? null,
        })),
        // The positive control for every negative claim below: the
        // dialog is open and painting agents at all.
        buttons: door === "new"
          ? newAgentChoices
          : document.querySelectorAll("[data-agent-seen]").length,
        askButton: !!document.querySelector("[data-agent-ask]"),
        // **Where things actually landed**, asked of the engine. `box`
        // is the dialog (the new tab's page for `new`, UX-45); `worst` is
        // how far past its right edge any descendant reaches. Measured
        // against the painted box rather than against `scrollWidth`,
        // because a child positioned outside an `overflow:visible` parent
        // does not grow it.
        geom: (() => {
          const box = document.querySelector(door === "new" ? "[data-new-session-page]" : "[data-import-dialog]");
          if (!box) return null;
          const r = box.getBoundingClientRect();
          let worst = 0;
          let who = "";
          for (const el of box.querySelectorAll("*")) {
            const b = el.getBoundingClientRect();
            if (b.width === 0 && b.height === 0) continue;
            const over = b.right - r.right;
            if (over > worst) {
              worst = over;
              who = el.getAttribute("data-import-row")
                ?? el.getAttribute("data-registry-row")
                ?? el.tagName.toLowerCase();
            }
          }
          return { width: Math.round(r.width), over: Math.round(worst), who };
        })(),
      };
    }, {door, newAgentChoices});
    await ctx.close();
    return { ...out, errs, calls, before, sent, panel };
  };

  // 13) the four answers, four sentences.
  const answers = [
    ["还没问过", { said: "unasked" }, "unasked"],
    ["它答不了", { said: "cannot" }, "cannot"],
    ["它说它没有", { said: "sessions", rows: [] }, "none"],
    ["它列出来了", { said: "sessions", rows: SEEN_ROWS }, "sessions"],
  ];
  const sentences = new Map();
  for (const [label, seen, wantMark] of answers) {
    const w = await wizard({ seen });
    const say = `wizard/${label}`;
    if (w.errs.length) fail(`${say}: the page threw — ${w.errs[0]}`);
    if (w.buttons === 0) {
      fail(`${say}: probe dead — the wizard never painted an agent button, so nothing below means anything`);
      continue;
    }
    if (w.said !== wantMark) {
      fail(`${say}: the section reads data-said=${JSON.stringify(w.said)}, wanted ${wantMark}`);
      continue;
    }
    if (wantMark === "sessions") {
      // The listing says itself; the rows are the answer.
      if (w.rows.length !== SEEN_ROWS.length) {
        fail(`${say}: ${SEEN_ROWS.length} recorded conversations and ${w.rows.length} drew`);
      } else {
        // Its own name where it has one, and where it lives where it
        // does not — the id alone is not something a person picks by.
        // Since 导入 became a search (IMPORT-BRIEF, the owner's lab) a row
        // says its directory by its last part, 「机器 · 目录 · 时间」, and
        // the whole path is the line's tooltip.
        if (!w.rows[0].title.includes("接上注册表")) {
          fail(`${say}: the named conversation reads ${JSON.stringify(w.rows[0].title)}`);
        }
        if (w.rows[1].title !== "other") {
          fail(`${say}: the unnamed conversation must fall back to where it lives, got ${JSON.stringify(w.rows[1].title)}`);
        }
        // Where it lands is on screen, because a click does not go to
        // the 目录 box above.
        if (!w.rows[0].where.includes("khor") || w.rows[0].path !== "/w/khor") {
          fail(`${say}: a row does not say where opening it lands: ${JSON.stringify(w.rows[0])}`);
        }
      }
      console.log(`${say}: ${w.rows.length} conversation(s) drew`);
      continue;
    }
    if (!w.text) {
      fail(`${say}: data-said=${wantMark} and the section said nothing`);
      continue;
    }
    sentences.set(wantMark, w.text);
    console.log(`${say}: ${JSON.stringify(w.text)}`);
  }
  // **The load-bearing half.** Three correct branches that print one
  // sentence pass every per-case check above.
  if (sentences.size !== 3) {
    fail(`wizard: 3 sentences expected, ${sentences.size} were read — the rest of this claim is vacuous`);
  } else {
    const said = [...sentences.values()];
    if (new Set(said).size !== said.length) {
      fail(
        `wizard: 「还没问过」「它答不了」「它说它没有」 printed ${new Set(said).size} distinct ` +
          `sentence(s) — [${said.join(" | ")}]. This is the bug, not a near miss`,
      );
    }
  }

  // 17) the dialog holds its own edges, on the widest thing it can be
  //     asked to paint: a listing of long directories. **A few pixels
  //     of tolerance and no more** — the failure this is written
  //     against was 503.
  //
  //     **The snapshot panel had a case here and it was removed**: it
  //     could not be made to fail. Its `min-w-0` was pulled off the
  //     row, off the scroll box and off the panel itself, one at a
  //     time, and the overhang stayed 0 every time — the panel's rows
  //     are a column of truncating spans, whose min-content width is
  //     zero, so nothing in there can push. An assertion that holds
  //     for free is this repo's own first kind of false green, and a
  //     second geometry row would have read as two surfaces covered
  //     while one of them was never being watched.
  for (const [label, opts] of [
    ["a listing of long paths", {
      seen: { said: "sessions", rows: [
        ...SEEN_ROWS,
        { id: "sess-long", cwd: "/Users/somebody/Desktop/working/khor/apps/gui/src/views/deeply/nested",
          title: "Use the TodoWrite tool right now to record exactly three todos: read the file, change the file, run the tests",
          updated_at: "2026-08-30T10:00:00Z" },
      ] },
    }],
  ]) {
    const w = await wizard(opts);
    const say = `wizard/geometry · ${label}`;
    if (!w.geom) {
      fail(`${say}: probe dead — the dialog was not on screen to measure`);
    } else if (w.geom.over > 4) {
      fail(
        `${say}: something reaches ${w.geom.over}px past the dialog's right edge ` +
          `(${w.geom.who}), on a box ${w.geom.width}px wide — a grid item's ` +
          `min-width:auto widens the whole dialog and truncate never fires`,
      );
    } else {
      console.log(`${say}: box ${w.geom.width}px, worst overhang ${w.geom.over}px`);
    }
  }

  // 14) nothing asks on its own; one press asks once.
  {
    const idle = await wizard({ seen: { said: "unasked" }, settle: 5000 });
    if (idle.errs.length) fail(`wizard/idle: the page threw — ${idle.errs[0]}`);
    if (idle.calls.seen === 0) {
      fail(
        `wizard/idle: probe dead — the face never read what was recorded either, so ` +
          `「0 次去问」 is satisfied by a dialog that talked to nothing`,
      );
    } else if (idle.calls.ask !== 0) {
      fail(
        `wizard/idle: ${idle.calls.ask} agent_ask in 5s with nobody pressing anything — ` +
          `each one starts an agent process (1.5s warm, 5.64s cold)`,
      );
    } else {
      console.log(`wizard/idle: ${idle.calls.seen} read(s), ${idle.calls.ask} ask(s) over 5s`);
    }
    const pressed = await wizard({ seen: { said: "unasked" }, press: true });
    if (!pressed.askButton) {
      fail(`wizard/press: probe dead — there is no 问一次 to press`);
    } else if (pressed.calls.ask - pressed.before.ask !== 1) {
      fail(
        `wizard/press: one press produced ${pressed.calls.ask - pressed.before.ask} ask(s), wanted 1`,
      );
    } else {
      console.log(`wizard/press: one press → ${pressed.calls.ask} ask`);
    }
  }

  // 15 & 16) the snapshot's two halves, and what goes on the wire.
  {
    const w = await wizard({ seen: { said: "unasked" }, attachId: "claude-acp", pick: null, door: "new" });
    const say = "wizard/registry";
    if (w.errs.length) fail(`${say}: the page threw — ${w.errs[0]}`);
    const rows = w.panel?.rows ?? [];
    if (rows.length !== KNOWN_FIXTURE.length) {
      fail(`${say}: probe dead — the snapshot has ${KNOWN_FIXTURE.length} entries and ${rows.length} drew`);
    } else {
      // Expected classification is solely the fixture's public registry
      // contract. Probe values remain actual rendered name/detail/actions;
      // no retired data attribute or fixture-derived "argv" enters the probe.
      const startable = KNOWN_FIXTURE.filter(entry => entry.argv !== null);
      const byhand = KNOWN_FIXTURE.filter(entry => entry.argv === null);
      for (const expected of KNOWN_FIXTURE) {
        const drawn = rows.filter(row => row.name === expected.name);
        if (drawn.length !== 1) {
          fail(`${say}: ${expected.id} must draw its own distinct name exactly once: ${JSON.stringify(drawn)}`);
          continue;
        }
        const row = drawn[0];
        if (expected.argv !== null) {
          if (!row.attach && !row.attached)
            fail(`${say}: ${expected.id} grew neither 接进来 nor 已接入 — ${JSON.stringify(row)}`);
          if (!row.detail.startsWith('npx ') || row.detail !== expected.argv)
            fail(`${say}: ${expected.id} does not paint its exact start command: ${JSON.stringify(row.detail)}`);
          if (row.byhand) fail(`${say}: ${expected.id} has a start command but claims 自己装`);
        } else {
          if (row.detail !== expected.about)
            fail(`${say}: ${expected.id} has no command: wanted its description, got ${JSON.stringify(row.detail)}`);
          if (row.attach || row.attached)
            fail(`${say}: ${expected.id} ships a binary without a start command yet offers attachment — ${JSON.stringify(row)}`);
          if (!row.byhand) fail(`${say}: ${expected.id} has no command and does not say 自己装`);
        }
      }
      // Already registered must not offer another attach, independently of
      // the startable/by-hand count and command checks above.
      const gem = rows.find(row => row.name === 'Gemini CLI');
      if (!gem?.attached || gem?.attach)
        fail(`${say}: an already-registered entry must read 已接入 and offer no second attach — ${JSON.stringify(gem)}`);
      console.log(`${say}: ${startable.length} startable, ${byhand.length} by hand — ${w.panel.taken}`);
    }
    // A table that ages says when it is from.
    if (!(w.panel?.taken ?? "").includes("2026-08-30")) {
      fail(`${say}: the snapshot does not say when it was taken (${JSON.stringify(w.panel?.taken)})`);
    }
    // 16a) …and the attach went out as an id.
    if (w.sent.register.length !== 1 || w.sent.register[0]?.id !== "claude-acp") {
      fail(`${say}: 接进来 put ${JSON.stringify(w.sent.register)} on the wire, wanted one {id:"claude-acp"}`);
    } else {
      console.log(`${say}: 接进来 → register_known_agent {id:"claude-acp"}`);
    }
    // …and attaching asks once, the way `khor agents add` does. The
    // two faces telling a person different things about the same
    // agent is what this row is against.
    if (w.calls.ask !== 1) {
      fail(`${say}: attaching produced ${w.calls.ask} ask(s); the command line asks exactly once at this point`);
    }
  }
  {
    const w = await wizard({
      seen: { said: "sessions", rows: SEEN_ROWS },
      resumeId: "sess-a",
    });
    const say = "wizard/resume";
    if (w.errs.length) fail(`${say}: the page threw — ${w.errs[0]}`);
    const body = w.sent.resume[0];
    if (!body) {
      fail(`${say}: a recorded conversation was picked and imported, and no import_sessions went out`);
    } else if (JSON.stringify(body.ids) !== JSON.stringify(["acp:gemini:sess-a"])) {
      fail(`${say}: the frame carried ${JSON.stringify(body)}, wanted {ids:["acp:gemini:sess-a"]}`);
    } else {
      console.log(`${say}: pick + 导入 → import_sessions ${JSON.stringify(body)}`);
    }
    // **A resume is not the wizard's four answers.** Sending the 目录
    // box would hand the agent another conversation's address, which
    // `session/load` is entitled to refuse.
    if (body && ("dir" in body || "form" in body)) {
      fail(`${say}: the import carried the wizard's answers too: ${JSON.stringify(body)}`);
    }
  }

  for (const scheme of ["dark", "light"]) {
    for (const motion of ["no-preference", "reduce"]) {
      const m = await look({ scheme, motion });
      const say = `${scheme} · motion:${motion}`;

      // 5) before anything else — a thrown subtree measures fine.
      if (m.errs.length) fail(`${say}: the page threw while being measured — ${m.errs[0]}`);

      // 0) probe.
      if (!m.column || m.paragraphs === 0) {
        fail(`${say}: probe dead — no conversation painted (column ${m.column}, ${m.paragraphs} paragraphs)`);
        continue;
      }
      if (m.lines.length !== 3) {
        fail(
          `${say}: probe dead — the fixture has 3 tool calls and ${m.lines.length} line(s) drew. ` +
            `Everything below asks whether two of them differ, and a missing line answers that by accident.`,
        );
        continue;
      }

      // 1) the fold ran: an update settled the call it named.
      const got = m.lines.map((l) => l.status);
      if (WANT.join() !== got.join()) {
        fail(
          `${say}: statuses reached the DOM as [${got.join(", ")}], wanted [${WANT.join(", ")}] — ` +
            `all-in_progress means tool_call_update was dropped`,
        );
      }
      const kinds = m.lines.map((l) => l.kind).join();
      if (kinds !== "edit,execute,search") {
        fail(`${say}: kinds reached the DOM as [${kinds}], wanted [edit,execute,search]`);
      }

      // 10b) **The line says which call it was.** This is the
      //      complaint itself: a conversation of lines all reading
      //      `Bash`. Asserted as the *painted* text and as
      //      distinctness — the second half is the bug, because three
      //      correct-but-identical titles satisfy any per-line check.
      const titles = m.lines.map((l) => l.title);
      const wantTitles = ["Edit src/lib.rs", "跑一遍测试", "Grep kind_of"];
      for (const [i, want] of wantTitles.entries()) {
        if (titles[i] !== want) {
          fail(`${say}: tool line ${i} reads ${JSON.stringify(titles[i])}, wanted ${JSON.stringify(want)}`);
        }
      }
      if (new Set(titles).size !== titles.length) {
        fail(
          `${say}: three different calls painted ${new Set(titles).size} distinct line(s) — ` +
            `[${titles.join(" | ")}]. This is the bug, not a near miss`,
        );
      }

      // 11) **A tool line opens onto what it did — and only when there
      //     is something there.** The complaint this answers was a
      //     conversation of identical un-openable lines. Both halves
      //     are asserted because the negative one ("no control") is
      //     free for a page that never rendered, and the positive one
      //     is what proves the probe alive.
      const [edit, shell, bare] = m.lines;
      if (edit.openable !== "no") {
        fail(`${say}: the edit carries a diff and its line is data-tool-open=${edit.openable}`);
      }
      if (shell.openable !== "no") {
        fail(`${say}: the failed command said why and its line is data-tool-open=${shell.openable}`);
      }
      if (bare.openable !== null) {
        fail(
          `${say}: a call with nothing behind it grew a control (data-tool-open=${bare.openable}) — ` +
            `a control that opens onto nothing is worse than none`,
        );
      }
      if (m.lines.some((l) => l.body)) {
        fail(`${say}: a tool line was already open; closed is the default and the reason is the noise`);
      }

      // …and opened, which is a different claim from openable.
      const o = await look({ scheme, motion, openTools: true });
      if (o.errs.length) {
        fail(`${say}: the page threw while a tool line was opened — ${o.errs[0]}`);
      } else if (o.lines.length !== 3) {
        fail(`${say}: probe dead — ${o.lines.length} tool line(s) after opening`);
      } else {
        const [oEdit, oShell, oBare] = o.lines;
        if (!oEdit.diff) {
          fail(`${say}: the edit was opened and no diff drew`);
        }
        if (!oShell.out.includes("E0425")) {
          fail(`${say}: the failed command was opened and its message is ${JSON.stringify(oShell.out)}`);
        }
        if (oBare.body) {
          fail(`${say}: the line with nothing behind it opened onto something`);
        }
        console.log(`${say}: opened — diff ${oEdit.diff}, output ${oShell.out.length} chars`);
      }

      // 2) Actual state carriers: error ink, and the unique running
      // activity shape. Kind icons do not earn a status distinction.
      const L=m.lines.map(line=>({status:line.status,ink:line.ink,l:lstar(line.ink)}));
      if(L.some(line=>line.l===null)){
        fail(`${say}: probe dead — a TraceTitle ink did not resolve: ${L.map(line=>line.ink).join(' / ')}`);
        continue;
      }
      for(const line of m.lines){
        const busy=line.status==='in_progress',activity=line.activity;
        if(busy){
          if(!activity?.visible || !activity.parts.some(part=>part.painted && part.length>0))
            fail(`${say}: running has no visible nonzero activity SVG`);
          if(activity && activity.animated!==(motion!=='reduce'))
            fail(`${say}: running activity motion=${activity.animated} under ${motion}`);
        }else if(activity){
          fail(`${say}: settled ${line.status} still carries a running activity shape`);
        }
      }
      for(const [a,b] of [[0,1],[0,2],[1,2]]){
        const shape=!!m.lines[a].activity?.visible!==!!m.lines[b].activity?.visible;
        const distance=inkDistance(m.lines[a].ink,m.lines[b].ink);
        if(!shape && (distance===null || distance<DELTA_L))
          fail(`${say}: ${L[a].status}/${L[b].status} have neither a visible activity-shape difference nor ΔE>=${DELTA_L} (got ${distance})`);
      }
      console.log(`${say}: `+L.map((line,index)=>`${line.status} L*${line.l.toFixed(1)}${m.lines[index].activity?.visible?' activity':''}`).join('  '));

      // 3) failure wears the word's own ink.
      const failedLine = m.lines.find((l) => l.status === "failed");
      if (failedLine) {
        const want = lstar(m.failedToken);
        const gotL = lstar(failedLine.ink), distance=inkDistance(failedLine.ink,m.failedToken);
        if (want === null || distance===null) {
          fail(`${say}: probe dead — --destructive did not resolve to rgb (${m.failedToken})`);
        } else if (distance > 0.5) {
          fail(`${say}: failed TraceTitle differs from the painted destructive ink by ΔE${distance.toFixed(2)} ` +
            `(L*${gotL.toFixed(1)} versus ${want.toFixed(1)})`);
        }
      }

      // 6) the context reading reached the screen, as a share.
      if (!m.usage) {
        fail(`${say}: usage_update carried a reading and nothing drew it`);
      } else {
        // The current header exposes the actual visible percentage, not the
        // retired composer's hidden raw-count attributes. Keep the original
        // 320000/1000000 SDK input and independently require its visible 32%.
        if (m.usage.share !== "32%") {
          fail(`${say}: 320000 of 1000000 printed as "${m.usage.share}", wanted exactly 32%`);
        }
        // ⚠️ This asserted the cost was printed (0.39) until the redesign;
        // the owner decided the composer writes no dollars (2026-10-02),
        // so it now asserts the cost is nowhere on the page.
        if (m.usage.cost) {
          fail(`${say}: the cost reached the page as "${m.usage.cost}" — the composer writes no dollars`);
        }
      }

      // 9) the plan reaches the screen, in order, with its statuses —
      //    and a finished step reads differently from the one being
      //    worked. Order is asserted on its own: a plan is a sequence,
      //    and a face that painted it as a set would drop the one thing
      //    that makes it readable.
      const wantPlan = [
        ["completed", "读那个文件"],
        ["in_progress", "改那个文件"],
        ["pending", "跑测试"],
      ];
      if (m.plan.length !== 3) {
        fail(`${say}: the plan carried 3 entries and ${m.plan.length} drew`);
      } else {
        for (const [i, [st, text]] of wantPlan.entries()) {
          if (m.plan[i].status !== st || m.plan[i].text !== text) {
            fail(
              `${say}: plan row ${i} is ${JSON.stringify([m.plan[i].status, m.plan[i].text])}, ` +
                `wanted ${JSON.stringify([st, text])}`,
            );
          }
        }
        const pl=m.plan.map(row=>lstar(row.ink));
        if(pl.some(value=>value===null))fail(`${say}: probe dead — effective Plan ink did not parse`);
        const marks=m.plan.map(row=>row.mark);
        if(marks.some(mark=>!mark?.visible))fail(`${say}: a Plan status has no visible nonzero SVG`);
        else{
          const [done,doing,pending]=marks;
          const circles=mark=>mark.parts.filter(part=>part.tag==='circle' && part.painted);
          if(!done.parts.some(part=>part.tag==='path' && part.painted) || circles(done).length!==1)
            fail(`${say}: completed Plan must draw its circle and check stroke`);
          if(circles(doing).length!==2 || new Set(circles(doing).map(part=>part.radius)).size!==2)
            fail(`${say}: in-progress Plan must draw the distinct inner-dot and outer-circle geometry`);
          if(circles(pending).length!==1 || pending.parts.some(part=>part.tag==='path' && part.painted))
            fail(`${say}: pending Plan must draw the single empty circle`);
          if(new Set(marks.map(mark=>mark.shape)).size!==3)
            fail(`${say}: the three Plan statuses have collapsed to the same drawn shape`);
        }
        if(Math.abs(m.plan[2].opacity-0.6)>0.01 || Math.abs(m.plan[0].opacity-1)>0.01 || Math.abs(m.plan[1].opacity-1)>0.01)
          fail(`${say}: Plan pending opacity must compose at .6, with completed/current at1: ${m.plan.map(row=>row.opacity)}`);
        if(pl.every(value=>value!==null) && Math.abs(pl[2]-pl[1])<DELTA_L)
          fail(`${say}: pending/current Plan effective inks are ΔL*${Math.abs(pl[2]-pl[1]).toFixed(2)} apart`);
        console.log(`${say}: plan `+m.plan.map((row,index)=>`${row.status} L*${pl[index]?.toFixed(1)} opacity${row.opacity}`).join('  '));
      }

      // 7) Session metadata belongs to navigation, not the transcript.
      if (m.title !== null) {
        fail(`${say}: session_info_update duplicated its title in the transcript: ${JSON.stringify(m.title)}`);
      }

      // 4) Reduced motion removes movement, never the running fact.
      if(motion==='reduce'){
        const running=m.lines.find(line=>line.status==='in_progress');
        if(!running?.activity?.visible || running.activity.animated)
          fail(`${say}: reduced-motion running must retain a visible static activity shape`);
      }
    }
  }
} finally {
  if (browser) await browser.close();
  await vite?.close();
}
}

await checkConversations();

if (!process.exitCode && !process.argv.includes("--startup-only")) {
  console.log("acp gate: the protocol's states reach the screen as states");
}
