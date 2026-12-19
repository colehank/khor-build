// The glyph atlas gate (item 24; the owner's screenshot of CJK runs drawn
// as fragments of other glyphs on entering a session, Mac and iPhone).
//
// xterm's WebGL addon shares one glyph atlas among every terminal on a page
// with the same font settings. `src/lib/term-atlas.ts` keeps it honest; this
// gate holds that in a real browser with WebGL, on real xterm, in five
// parts:
//
//   1. **The harness can see the fault.** Without the module, a clear of
//      the shared atlas from one terminal changes what another draws
//      (xterm.js #6014). If it does not, the gate cannot tell a fix from
//      nothing and says so as a dead probe.
//   2. **One pane's clear leaves its sibling as it was**, with the module.
//   3. **A late font**: a terminal draws CJK in a face that is still
//      loading (served 1.5 s late), the face arrives, and each CJK cell
//      must equal a fresh terminal's render in that face.
//   4. **A lost context**: the pane falls back to the DOM renderer at once,
//      WebGL comes back when the page is shown again and draws the same
//      cells as before the loss, and a second loss soon after keeps the
//      DOM renderer.
//   5. **Retained tabs**: 1, 4 and 12 real WebGL terminals share one atlas.
//      A font/recovery clear visits that atlas once, with linear model and
//      refresh work. A failed representative leaves a sibling able to clear.
//
// Needs Chrome (playwright-core's `chrome` channel) and a single-face CJK TTF.
// ATLAS_FONT can select one explicitly. Ubuntu's fonts-arphic-bkai00mp package
// installs the Linux default below (https://packages.ubuntu.com/noble/fonts-arphic-bkai00mp).
// Missing/invalid fixtures fail the probe rather than silently skipping it.
import { chromium } from "playwright-core";
import { build } from "esbuild";
import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const gui = fileURLToPath(new URL("..", import.meta.url));
const FONT = process.env.ATLAS_FONT ?? [
  "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
  "/usr/share/fonts/truetype/arphic-bkai00mp/bkai00mp.ttf",
].find(existsSync);
if (!FONT || !existsSync(FONT)) {
  console.error(`atlas gate: probe dead: ${FONT ? `font fixture does not exist: ${FONT}` : "no CJK TTF fixture; install fonts-arphic-bkai00mp or set ATLAS_FONT"}`);
  process.exit(1);
}
const fontBytes = readFileSync(FONT);
// A .ttf URL/MIME cannot make a TrueType collection (ttcf) a single face.
// Accept the standard sfnt and Apple's TrueType signatures, not TTC or CFF.
if (fontBytes.length < 4 || ![0x00010000, 0x74727565].includes(fontBytes.readUInt32BE(0)))
  throw new Error(`atlas gate: probe dead: ATLAS_FONT must be a single-face TrueType font: ${FONT}`);
console.log(`atlas gate: CJK TrueType fixture ${FONT} (${fontBytes.length} bytes)`);
let bad = 0;
const fail = (m) => {
  bad++;
  console.error(`atlas gate: ${m}`);
};

const bundle = await build({
  stdin: {
    contents: `
      import { Terminal } from "@xterm/xterm";
      import { WebglAddon } from "@xterm/addon-webgl";
      import * as atlas from "./src/lib/term-atlas.ts";
      window.lab = { Terminal, WebglAddon, atlas };
    `,
    resolveDir: gui,
    loader: "ts",
  },
  bundle: true,
  format: "iife",
  write: false,
  logLevel: "silent",
});
const css = readFileSync(`${gui}/node_modules/@xterm/xterm/css/xterm.css`, "utf8");

const browser = await chromium.launch({ channel: "chrome", headless: true, args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });
let page = await browser.newPage({ viewport: { width: 900, height: 700 }, deviceScaleFactor: 1 });
page.on("pageerror", (e) => fail(`page error: ${e.message}`));
await page.route("**/late.ttf", async (route) => {
  await new Promise((r) => setTimeout(r, 1500));
  await route.fulfill({ body: fontBytes, contentType: "font/ttf" });
});
await page.route("http://atlas.test/", (route) =>
  route.fulfill({
    contentType: "text/html",
    body: `<!doctype html><meta charset=utf-8><style>${css} body{margin:0;background:#000} .t{width:860px;height:120px;margin:4px}</style>
      <style>@font-face{font-family:LateFace;src:url(/late.ttf) format("truetype");font-display:block;unicode-range:U+3000-303F,U+4E00-9FFF,U+FF00-FFEF}</style>
      <div id=a class=t></div><div id=b class=t></div><div id=c class=t></div><div id=d class=t></div>`,
  }),
);
await page.goto("http://atlas.test/");
await page.addScriptTag({ content: bundle.outputFiles[0].text });

const CJK = "整体界面重做：一张底加灰线，玻璃控件，底部四项导航";
// Another pane's text, other glyphs: what it draws into a cleared atlas
// lands where the first pane's coordinates point.
const OTHER = "终端字号滑杆，光标摇杆震动，历史命令搜索，块菜单拷贝";
const make = (sel, family, guarded, text = CJK) =>
  page.evaluate(
    async ([sel, family, guarded, text]) => {
      const { Terminal, WebglAddon, atlas } = window.lab;
      const term = new Terminal({ fontFamily: family, fontSize: 16, cols: 60, rows: 5, allowProposedApi: true });
      term.open(document.querySelector(sel));
      window.terms ??= {};
      const h = { term, addon: null, fell: [] };
      if (guarded) h.un = atlas.keepWebgl(term, { onFallback: (why) => h.fell.push(why) });
      else {
        h.addon = new WebglAddon();
        term.loadAddon(h.addon);
      }
      window.terms[sel] = h;
      await new Promise((r) => term.write(`${text}\r\n${text}\r\nabc 123\r\n`, r));
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      return !!term.element.querySelector("canvas");
    },
    [sel, family, guarded, text],
  );
/** The first two rows of a terminal, as pixels. */
const shot = async (sel) => {
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  const box = await page.locator(`${sel} .xterm-screen`).boundingBox();
  return page.screenshot({ clip: { x: box.x, y: box.y, width: Math.min(box.width, 600), height: 40 } });
};
const same = (a, b) => Buffer.compare(a, b) === 0;
/** Something for a terminal to draw, away from the rows compared. */
const poke = (sel) => page.evaluate((sel) => new Promise((r) => window.terms[sel].term.write("x", r)), sel);
const done = (sel) => page.evaluate((sel) => { const h = window.terms[sel]; h.un?.(); h.addon?.dispose(); h.term.dispose(); }, sel);

// 1. The fault, without the module.
if (!(await make("#a", "monospace", false)) || !(await make("#b", "monospace", false, OTHER))) {
  console.error("probe dead: no WebGL canvas in headless Chrome");
  process.exit(1);
}
const a0 = await shot("#a");
await page.evaluate(() => window.terms["#b"].addon.clearTextureAtlas());
await poke("#a");
const a1 = await shot("#a");
const faultSeen = !same(a0, a1);
console.log(`atlas gate: without the module, a sibling's clear ${faultSeen ? "changed" : "did not change"} the other terminal's CJK rows`);
if (!faultSeen) fail("probe dead: the unguarded sibling clear changed nothing, so this gate could not see the fault");
await done("#a");
await done("#b");

// 2. With the module: one pane's clear leaves the other as it was.
await page.evaluate(() => document.fonts.ready);
await make("#a", "monospace", true);
await make("#b", "monospace", true, OTHER);
const g0 = await shot("#a");
// The clear a pane used to make of the shared atlas, on its own.
await page.evaluate(() => window.terms["#b"].term.clearTextureAtlas());
await poke("#a");
if (!same(g0, await shot("#a"))) fail("with the module, a sibling's clear still changed the other terminal's CJK rows");
await page.evaluate(() => window.lab.atlas.clearAtlases());
await poke("#a");
if (!same(g0, await shot("#a"))) fail("clearAtlases() left a terminal drawing something other than it drew before");

// 3. A late font: drawn while loading, then the face arrives.
await make("#c", "LateFace, monospace", true);
const loadedFaces = await page.evaluate(async () => (await document.fonts.load("16px LateFace", "整"))
  .map(face => ({ family: face.family, status: face.status })));
if (loadedFaces.length !== 1 || loadedFaces[0].status !== "loaded")
  throw new Error(`atlas gate: probe dead: the CJK fixture did not load as LateFace: ${JSON.stringify(loadedFaces)}`);
await page.evaluate(() => new Promise((r) => setTimeout(r, 300)));
const lateFont = await shot("#c");
// A fresh render: every atlas emptied by hand, so each glyph is drawn
// again now that the face is in. (A second terminal in the same face would
// not do: it shares the atlas, stale rasters and all.)
await page.evaluate(() => window.lab.atlas.clearAtlases());
const fresh = await shot("#c");
if (!same(lateFont, fresh)) fail("a terminal that drew before its face arrived still draws the stand-in's rasters after the face came in");
else console.log("atlas gate: the late face redrew to match a fresh render");

// 4. A lost context, and a second one soon after.
const before = await shot("#a");
const loss = () =>
  page.evaluate(() => {
    for (const canvas of window.terms["#a"].term.element.querySelectorAll("canvas")) {
      const gl = canvas.getContext("webgl2");
      gl?.getExtension("WEBGL_lose_context")?.loseContext();
    }
  });
const onGl = () => page.evaluate(() => window.lab.atlas.onWebgl(window.terms["#a"].term));
await loss();
await page.waitForTimeout(200);
if (await onGl()) fail("after a lost context the pane still counts itself on WebGL");
await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
await page.waitForTimeout(300);
if (!(await onGl())) fail("WebGL did not come back when the page was shown again");
if (!same(before, await shot("#a"))) fail("after WebGL came back the pane draws something other than before the loss");
await loss();
await page.waitForTimeout(200);
await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
await page.waitForTimeout(300);
const fell = await page.evaluate(() => window.terms["#a"].fell);
if ((await onGl()) || fell.length !== 1) fail(`a second loss soon after did not keep the DOM renderer (on WebGL: ${await onGl()}, said: ${JSON.stringify(fell)})`);
const domRows = await page.evaluate(() => window.terms["#a"].term.element.querySelector(".xterm-rows")?.textContent ?? "");
if (!domRows.includes("整体界面")) fail("on the DOM renderer after the second loss, the rows do not hold the text");

// 5. Count actual addon/renderer work, including the invisible retained tabs.
// Spies delegate to the installed xterm methods; no replacement renderer or
// atlas model can make a missing/non-sharing WebGL probe pass.
for (const sel of ["#a", "#b", "#c"]) await done(sel);
const measureClear = (failFirst = false) => page.evaluate((failFirst) => {
  const entries = window.atlasLifecycle.entries;
  const atlases = [...new Set(entries.map(entry => entry.addon?._renderer?._charAtlas))];
  if (atlases.some(atlas => !atlas || typeof atlas.clearTexture !== "function")
    || entries.some(entry => typeof entry.addon._renderer._clearModel !== "function"))
    return { probeError: "real WebGL renderer/atlas counters are unavailable" };
  let clears = 0, attempts = 0, failed = 0;
  const models = entries.map(() => 0), refreshes = entries.map(() => 0), restore = [];
  const spy = (target, name, count) => {
    const own = Object.getOwnPropertyDescriptor(target, name), original = target[name];
    target[name] = function (...args) { count(); return original.apply(this, args); };
    restore.push(() => { if (own) Object.defineProperty(target, name, own); else delete target[name]; });
  };
  try {
    for (const atlas of atlases) spy(atlas, "clearTexture", () => { clears++; });
    entries.forEach((entry, index) => {
      spy(entry.addon, "clearTextureAtlas", () => {
        attempts++;
        if (failFirst && index === 0) { failed++; throw new Error("probe: context is going away"); }
      });
      spy(entry.addon._renderer, "_clearModel", () => { models[index]++; });
      spy(entry.term, "refresh", () => { refreshes[index]++; });
    });
    const started = performance.now();
    window.lab.atlas.clearAtlases();
    return { uniqueAtlases: atlases.length, clears, attempts, failed, models, refreshes, elapsedMs: performance.now() - started };
  } finally {
    for (const undo of restore.reverse()) undo();
  }
}, failFirst);
let singleCost;
for (const count of [1, 4, 12]) {
  // Closing the previous document retires its GPU contexts independently of
  // garbage collection, so the 12-tab probe cannot inherit the earlier ones.
  await page.close();
  page = await browser.newPage({ viewport: { width: 900, height: 700 }, deviceScaleFactor: 1 });
  page.on("pageerror", error => fail(`page error: ${error.message}`));
  await page.setContent(`<style>${css} body{margin:0;background:#000}.t{width:860px;height:120px;margin:4px}</style>`);
  await page.addScriptTag({ content: bundle.outputFiles[0].text });
  await page.evaluate(async ({ count, text }) => {
    const { Terminal, WebglAddon, atlas } = window.lab;
    const host = document.createElement("div");
    host.style.cssText = "position:fixed;inset:0;background:#000";
    document.body.append(host);
    const entries = [];
    window.atlasLifecycle = { host, entries };
    window.terms = {};
    for (let index = 0; index < count; index++) {
      const mount = document.createElement("div");
      mount.id = `atlas-retained-${index}`; mount.className = "t";
      mount.style.cssText = "position:absolute;left:0;top:0";
      host.append(mount);
      const term = new Terminal({ fontFamily: "monospace", fontSize: 16, cols: 60, rows: 5, allowProposedApi: true });
      term.open(mount);
      const entry = { term, addon: null, release: null };
      // Capture the addon that the production owner creates, rather than
      // passing the owner a stand-in for xterm's sharing implementation.
      const load = term.loadAddon;
      term.loadAddon = function (addon) {
        if (addon instanceof WebglAddon) entry.addon = addon;
        return load.call(this, addon);
      };
      entry.release = atlas.keepWebgl(term);
      term.loadAddon = load;
      entries.push(entry);
      window.terms[`#${mount.id}`] = entry;
      if (!entry.addon || !atlas.onWebgl(term)) throw new Error(`probe dead: retained terminal ${index} has no WebGL addon`);
      await new Promise(resolve => term.write(`${text}\r\n${text}\r\nabc 123\r\n`, resolve));
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      if (index > 0) mount.style.visibility = "hidden";
    }
    // Retire font-ready frames before measuring a synchronous clear boundary.
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  }, { count, text: CJK });
  try {
    const pixels = await shot("#atlas-retained-0");
    for (const failFirst of count === 4 ? [false, true] : [false]) {
      const measured = await measureClear(failFirst);
      console.log(`atlas lifecycle: ${JSON.stringify({ terminals: count, failFirst, ...measured })}`);
      if (measured.probeError) { fail(`probe dead: ${measured.probeError}`); continue; }
      if (measured.uniqueAtlases !== 1) fail(`probe dead: ${count} matching terminals did not share exactly one atlas`);
      if (count === 1) singleCost = { models: Math.max(...measured.models), refreshes: Math.max(...measured.refreshes) };
      if (!singleCost) { fail("probe dead: single-terminal cost is unavailable"); continue; }
      if (measured.clears !== measured.uniqueAtlases) fail(`${count} retained terminals cleared ${measured.clears} times for ${measured.uniqueAtlases} shared atlas(es)`);
      if (measured.attempts !== measured.uniqueAtlases + Number(failFirst) || measured.failed !== Number(failFirst))
        fail(`${count} retained terminals did not use one successful representative per atlas after ${Number(failFirst)} failure(s)`);
      if (measured.models.some(value => value < 1 || value > singleCost.models)
        || measured.refreshes.some(value => value < 1 || value > singleCost.refreshes))
        fail(`${count} retained terminals exceeded per-renderer clear/refresh cost: ${JSON.stringify(measured)}`);
      await poke("#atlas-retained-0");
      if (!same(pixels, await shot("#atlas-retained-0"))) fail(`${count} retained terminals changed the visible terminal's CJK pixels after clear`);
    }
  } finally {
    await page.evaluate(() => {
      for (const entry of window.atlasLifecycle.entries) { entry.release(); entry.term.dispose(); }
      window.atlasLifecycle.host.remove(); delete window.atlasLifecycle; delete window.terms;
    });
  }
}

await browser.close();
if (bad) process.exit(1);
console.log("atlas gate: shared clears stay linear; sibling clears, late fonts and lost contexts preserve each CJK cell");
