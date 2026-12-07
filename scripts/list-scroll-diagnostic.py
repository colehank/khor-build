"""Preserve the original list scroll gate and compare explicit browser media."""
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import time

source = Path(sys.argv[1]).resolve(strict=True)
report = Path(sys.argv[2]).resolve(strict=True)
package = Path(os.environ["SOURCE_PACKAGE"]).resolve(strict=True)
builder = Path(os.environ["HOSTED_BUILDER_ROOT"]).resolve(strict=True)
assert platform.system() == "Darwin" and os.environ["RUNNER_ENVIRONMENT"] == "github-hosted"
assert Path.home().resolve() == builder / "home"
assert os.environ["CARGO_BUILD_JOBS"] == "1"
assert "RUST_MIN_STACK" not in os.environ and "TOKIO_WORKER_THREADS" not in os.environ
report.mkdir(parents=True, exist_ok=True)
assert shutil.disk_usage(builder).free >= 5 * 1024 ** 3
os.environ["KHOR_TEST_CHROME"] = "1"
chrome = Path("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
if not chrome.is_file():
    subprocess.run(["node", "node_modules/playwright-core/cli.js", "install", "chrome"],
                   cwd=source / "apps/gui", check=True)
subprocess.run(["npm", "run", "gen", "--prefix", "apps/gui"], cwd=source, check=True)

def state(name):
    subprocess.run([sys.executable, str(package / "portable-source-state.py"), str(source),
                    str(package / "source.json"), str(report / name), "--require-unchanged"], check=True)

gate = source / "apps/gui/scripts/check-list-scroll-ui.mjs"
original = gate.read_text()
marker = "    const material = await measureReturn();"
assert original.count(marker) == 1
trace = """    console.log('LIST_SCROLL_MATERIAL ' + JSON.stringify({engine: name, theme,
      reduce: await page.evaluate(() => matchMedia('(prefers-reduced-transparency: reduce)').matches),
      noPreference: await page.evaluate(() => matchMedia('(prefers-reduced-transparency: no-preference)').matches),
      supportsBlur: await page.evaluate(() => CSS.supports('backdrop-filter', 'blur(0)')),
      material}));"""
traced = original.replace(marker, marker + "\n" + trace)
page_marker = "    page.setDefaultTimeout(12000);"
assert traced.count(page_marker) == 1
override = """    if (name === 'chromium') {
      const initialMedia = await page.context().newCDPSession(page);
      await initialMedia.send('Emulation.setEmulatedMedia', {features:[{name:'prefers-reduced-transparency',value:'no-preference'}]});
    }
"""
controlled = traced.replace(page_marker, override + page_marker)
assert traced.replace(marker + "\n" + trace, marker) == original
assert controlled.replace(override + page_marker, page_marker) == traced
identity = dict(source=json.loads((package / "source.json").read_text()),
                runId=os.environ["GITHUB_RUN_ID"], attempt=os.environ["GITHUB_RUN_ATTEMPT"],
                runnerEnvironment=os.environ["RUNNER_ENVIRONMENT"], runnerArch=os.environ["RUNNER_ARCH"],
                platformMachine=platform.machine(), originalGateSHA256=hashlib.sha256(gate.read_bytes()).hexdigest(),
                allOriginalAssertionsAndWaitsPreserved=True, productionFilesUnmodified=True,
                noProductOrWholeGoalQualification=True, wholeGoalComplete=False)
(report / "list-scroll-diagnostic-identity.json").write_text(json.dumps(identity, indent=2) + "\n")
state("list-scroll-diagnostic-source-before.json")
results = {}
temporary = []
exit_code = 1
try:
    variants = [("original", None), ("traced", traced), ("explicit-media", controlled)]
    for name, body in variants:
        command = ["npm", "run", "list-scroll-ui", "--prefix", "apps/gui"]
        if body is not None:
            probe = gate.with_name(".runtime-list-scroll-" + name + ".mjs")
            with probe.open("x") as stream:
                stream.write(body)
            temporary.append(probe)
            command = ["node", str(probe)]
        started = time.monotonic()
        with (report / (name + ".log")).open("wb") as log:
            result = subprocess.run(command, cwd=source, stdout=log, stderr=subprocess.STDOUT)
        results[name] = dict(command=command, exit=result.returncode, elapsedSeconds=time.monotonic()-started)
        evidence = Path(os.environ["RUNNER_TEMP"]) / "khor-list-scroll-evidence"
        if evidence.exists():
            shutil.copytree(evidence, report / (name + "-evidence"))
        print(json.dumps({name:results[name]}), flush=True)
    # An explicit control passing never masks the actual original gate failure.
    exit_code = next((row["exit"] for row in results.values() if row["exit"]), 0)
finally:
    for probe in temporary:
        probe.unlink()
    state("list-scroll-diagnostic-source-after.json")
    (report / "list-scroll-diagnostic-results.json").write_text(json.dumps(dict(exit=exit_code, results=results,
        originalFailurePreserved=True, noProductOrWholeGoalQualification=True, wholeGoalComplete=False), indent=2) + "\n")
sys.exit(exit_code)
