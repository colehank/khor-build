"""Observe the original selection gate, then trace its unmodified assertions.

This task diagnoses scheduling and DOM state; it grants no fast/UI acceptance.
Only an untracked, temporary copy of the gate is instrumented. Production
TypeScript is read by esbuild and instrumented in memory, never written.
"""
import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import time

source = Path(sys.argv[1]).resolve(strict=True)
report = Path(sys.argv[2]).resolve(strict=True)
package = Path(os.environ["SOURCE_PACKAGE"])
gui = source / "apps/gui"
gate = gui / "scripts/check-select.mjs"
product = gui / "src/lib/term-select.ts"
original = gate.read_text()
temporary = gui / "scripts/.runtime-select-diagnostic.mjs"
assert not temporary.exists()

def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()

identity = dict(source=json.loads((package / "source.json").read_text()),
                gateSHA256=digest(gate), productSHA256=digest(product),
                platform=platform.platform(), run=os.environ["GITHUB_RUN_ID"],
                attempt=os.environ["GITHUB_RUN_ATTEMPT"],
                originalTaskpolicyApplied=True, originalAssertionsAndThresholdsPreserved=True,
                noFastOrNativeDeviceQualification=True, wholeGoalComplete=False)
(report / "diagnostic-identity.json").write_text(json.dumps(identity, indent=2) + "\n")

# Exact insertions are reversible; the original assertions, waits and fixtures
# remain byte-for-byte in the diagnostic copy.
insertions = [
    ('      b.onResolve({ filter:', r'''      b.onLoad({ filter: /term-select\.ts$/ }, (a) => {
        let contents = readFileSync(a.path, "utf8");
        for (const [from, to] of [
          ["restTimer = window.setTimeout(() => {", "restTimer = window.setTimeout(() => { window.__selectRecord('rest-callback', {selecting, pressing, visible:visible(), keeps:o.keeps()});"],
          ["timer = window.setTimeout(() => {", "timer = window.setTimeout(() => { window.__selectRecord('press-callback', {selecting, pressing, wasUp, held, at:cellAtPoint(o.over() ?? o.live,x0,y0)});"],
        ]) {
          if (contents.split(from).length !== 2) throw new Error("Diagnostic insertion no longer unique: " + from);
          contents = contents.replace(from, to);
        }
        return { contents, loader: "ts" };
      });
'''),
    ('page.on("pageerror",', 'page.on("console", (message) => console.log("browser:", message.text()));\n'),
    ('await page.addScriptTag({ content:', r'''await page.evaluate(() => {
  const start = performance.now();
  const pending = new Map();
  const set = window.setTimeout.bind(window);
  const clear = window.clearTimeout.bind(window);
  window.__selectRecord = (kind, data = {}) => {
    const field = window.t?.textarea;
    console.log("SELECT_TRACE " + JSON.stringify({ kind, ms:performance.now()-start,
      visibility:document.visibilityState, documentFocus:document.hasFocus(),
      focused:!!field && document.activeElement===field, inputmode:field?.getAttribute("inputmode"),
      cells:window.t?.getSelection(), dom:String(window.getSelection()), ...data }));
  };
  window.setTimeout = (callback, delay, ...args) => {
    if (typeof callback !== "function" || delay !== 400) return set(callback, delay, ...args);
    const scheduled = performance.now();
    let id;
    id = set((...values) => {
      pending.delete(id);
      window.__selectRecord("timer-fired", {id, delay, elapsed:performance.now()-scheduled});
      try { callback(...values); } finally { window.__selectRecord("timer-returned", {id}); }
    }, delay, ...args);
    pending.set(id, scheduled);
    window.__selectRecord("timer-scheduled", {id, delay, stack:new Error().stack.split("\n").slice(1,5)});
    return id;
  };
  window.clearTimeout = (id) => {
    if (pending.has(id)) window.__selectRecord("timer-cancelled", {id, elapsed:performance.now()-pending.get(id)});
    pending.delete(id);
    return clear(id);
  };
  for (const type of ["focusin", "focusout", "touchstart", "touchmove", "touchend", "selectionchange", "keydown", "input"]) {
    document.addEventListener(type, (event) => window.__selectRecord(type, {
      target:event.target?.className, key:event.key,
      touch:event.changedTouches?.[0] && {x:event.changedTouches[0].clientX,y:event.changedTouches[0].clientY}
    }), true);
  }
  new MutationObserver((changes) => {
    for (const change of changes) if (change.target===window.t?.textarea && change.attributeName==="inputmode") window.__selectRecord("inputmode-changed");
  }).observe(document.documentElement, {subtree:true, attributes:true, attributeFilter:["inputmode"]});
  window.__selectRecord("probe-start");
});
'''),
]
instrumented = original
for anchor, addition in insertions:
    assert instrumented.count(anchor) == 1, anchor
    instrumented = instrumented.replace(anchor, addition + anchor)
restored = instrumented
for anchor, addition in reversed(insertions):
    assert restored.count(addition + anchor) == 1
    restored = restored.replace(addition + anchor, anchor)
assert restored == original
synchronized = original.replace('page.waitForTimeout(', 'browserWait(')
anchor = 'const page = await context.newPage();'
wait = '\nconst browserWait = (ms) => page.evaluate((delay) => new Promise((done) => window.setTimeout(done, delay)), ms);'
assert synchronized.count(anchor) == 1 and original.count('page.waitForTimeout(') > 0
synchronized = synchronized.replace(anchor, anchor + wait)
assert synchronized.replace(anchor + wait, anchor).replace('browserWait(', 'page.waitForTimeout(') == original

def source_state(name):
    subprocess.run([sys.executable, str(package / "portable-source-state.py"), str(source),
                    str(package / "source.json"), str(report / name), "--require-unchanged"], check=True)

results = {}
source_state("diagnostic-source-before.json")
try:
    for label, command in [("original", ["npm", "run", "select"]),
                           ("traced", ["node", "scripts/.runtime-select-diagnostic.mjs"]),
                           ("synchronized", ["node", "scripts/.runtime-select-diagnostic.mjs"])]:
        if label != "original":
            temporary.write_text(instrumented if label == "traced" else synchronized)
        started = time.monotonic()
        with (report / ("select-" + label + ".log")).open("wb") as log:
            try:
                result = subprocess.run(command, cwd=gui, stdout=log, stderr=subprocess.STDOUT, timeout=300)
                code = result.returncode
            except subprocess.TimeoutExpired:
                code = 124
        results[label] = dict(command=command, exit=code, elapsedSeconds=time.monotonic()-started)
        print(json.dumps({label:results[label]}), flush=True)
finally:
    temporary.unlink(missing_ok=True)
    assert digest(gate) == identity["gateSHA256"] and digest(product) == identity["productSHA256"]
    source_state("diagnostic-source-after.json")
    (report / "diagnostic-results.json").write_text(json.dumps(results, indent=2) + "\n")
sys.exit(1 if any(result["exit"] for result in results.values()) else 0)
