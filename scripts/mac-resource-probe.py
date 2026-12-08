"""Qualify the Mac observer on a disposable native WebKit app, never Khor."""
from pathlib import Path
import ctypes
import hashlib
import json
import os
import plistlib
import shutil
import subprocess
import sys
import time
import traceback
import uuid

assert sys.platform == 'darwin' and os.environ.get('RUNNER_ENVIRONMENT') == 'github-hosted'
assert subprocess.check_output(['uname', '-m'], text=True).strip() == 'arm64'
os.umask(0o077)
temporary = Path(os.environ['RUNNER_TEMP']).resolve(strict=True)
package = temporary / 'source-package'
source = json.loads((package / 'source.json').read_text())
assert source['base_commit'] == '6e528fce85fd156126592f74e729da377c5e7b0d'
assert source['tree'] == '3a2b7b42964548cfa183f5ef059b72f80123b7b0' and not source['dirty']
assert source['snapshot_commit'] == os.environ['EXPECTED_SNAPSHOT']
assert int(subprocess.check_output(['sysctl', '-n', 'hw.memsize'], text=True)) >= 7 * 2**30
assert shutil.disk_usage(temporary).free >= 20 * 2**30
report = temporary / 'mac-resource-evidence'
report.mkdir(mode=0o700)
shutil.copy2(package / 'source.json', report / 'source.json')
private = temporary / ('khor-resource-observer.' + uuid.uuid4().hex)
private.mkdir(mode=0o700)
for name in ['home', 'runtime', 'tmp']:
    (private / name).mkdir(mode=0o700)
os.environ.update(HOME=str(private / 'home'), TMPDIR=str(private / 'tmp'),
                  XDG_RUNTIME_DIR=str(private / 'runtime'))
for name in ['RUST_MIN_STACK', 'TOKIO_WORKER_THREADS', 'LD_PRELOAD', 'MALLOC_CONF', 'MALLOC_ARENA_MAX']:
    os.environ.pop(name, None)
sys.path.insert(0, str(package))
import importlib.util
spec = importlib.util.spec_from_file_location('mac_resource_observer', package / 'mac-resource-observer.py')
observer = importlib.util.module_from_spec(spec)
spec.loader.exec_module(observer)
api = json.loads((package / 'mac-resource-api.json').read_text())
assert (api['rusageVersion'], api['coalitionInfoFlavor'], api['coalitionInfoBytes']) == (4, 20, 40)
assert api['coalitionTypes'] == 2 and ctypes.sizeof(observer.Coalitions) == 40
assert api['kernelSourceCommit'] == 'f6217f891ac0bb64f3d375211650a4c1ff8ca1ea'
assert api['expectedSource'] == source['base_commit'] and api['expectedTree'] == source['tree']
assert not api['fullMacMatrix']['qualified'] and not api['wholeGoalComplete']
shutil.copy2(package / 'mac-resource-api.json', report / 'api-provenance.json')


def save(name, data):
    with (report / name).open('x') as out:
        json.dump(data, out, indent=2)
        out.write('\n')


def command(label, argv, timeout):
    result = subprocess.run(list(map(str, argv)), capture_output=True, text=True, timeout=timeout)
    (report / (label + '.stdout.log')).write_text(result.stdout)
    (report / (label + '.stderr.log')).write_text(result.stderr)
    save(label + '.json', dict(argv=list(map(str, argv)), exit=result.returncode))
    assert result.returncode == 0, (label, result.stderr[-5000:])
    return result.stdout


def until(probe, seconds, description):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        value = probe()
        if value:
            return value
        time.sleep(.2)
    raise TimeoutError(description)


abi_source = r'''
#include <stddef.h>
#include <stdio.h>
#include <sys/resource.h>
int main(void) {
 printf("{\"size\":%zu,\"footprint\":%zu,\"started\":%zu,\"lifetime_peak\":%zu}\n",
  sizeof(struct rusage_info_v4),offsetof(struct rusage_info_v4,ri_phys_footprint),
  offsetof(struct rusage_info_v4,ri_proc_start_abstime),
  offsetof(struct rusage_info_v4,ri_lifetime_max_phys_footprint));
 return 0;
}
'''
native_source = r'''
import AppKit
import WebKit

@MainActor final class Delegate: NSObject, NSApplicationDelegate, WKNavigationDelegate {
    var window: NSWindow!
    var web: WKWebView!
    var timer: Timer?
    let root = URL(fileURLWithPath: ProcessInfo.processInfo.environment["KHOR_RESOURCE_PROBE_ROOT"]!)
    func applicationDidFinishLaunching(_ notification: Notification) {
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        web = WKWebView(frame: NSRect(x: 0, y: 0, width: 600, height: 400), configuration: configuration)
        web.navigationDelegate = self
        window = NSWindow(contentRect: web.frame, styleMask: [.titled, .closable], backing: .buffered, defer: false)
        window.title = "Khor resource observer fixture"
        window.contentView = web
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        web.loadHTMLString("<html><body><h1 id='ready'>KHOR_RESOURCE_NATIVE</h1></body></html>", baseURL: nil)
        timer = Timer.scheduledTimer(withTimeInterval: 0.2, repeats: true) { _ in
            if FileManager.default.fileExists(atPath: self.root.appendingPathComponent("quit").path) {
                NSApp.terminate(nil)
            }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 180) { NSApp.terminate(nil) }
    }
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        webView.evaluateJavaScript("document.getElementById('ready').textContent") { value, error in
            guard error == nil, let text = value as? String, text == "KHOR_RESOURCE_NATIVE" else { exit(2) }
            let report: [String: Any] = ["pid": ProcessInfo.processInfo.processIdentifier,
                "bundle": Bundle.main.bundlePath, "actualWebKitJavaScriptReady": true]
            do {
                let data = try JSONSerialization.data(withJSONObject: report, options: [.sortedKeys])
                try data.write(to: self.root.appendingPathComponent("ready.json"), options: [.atomic])
            } catch { exit(3) }
        }
    }
}
@main struct Main {
    @MainActor static func main() {
        let app = NSApplication.shared
        let delegate = Delegate()
        app.setActivationPolicy(.regular)
        app.delegate = delegate
        app.run()
        withExtendedLifetime(delegate) {}
    }
}
'''
(report / 'observer-abi.c').write_text(abi_source)
(report / 'observer-native.swift').write_text(native_source)
app = private / 'Observer.app'
program = app / 'Contents/MacOS/Observer'
program.parent.mkdir(parents=True)
(app / 'Contents/Info.plist').write_bytes(plistlib.dumps(dict(
    CFBundleExecutable='Observer', CFBundleIdentifier='org.khor.resource-observer.' + private.name.split('.')[-1],
    CFBundleName='Khor Resource Observer', CFBundlePackageType='APPL',
    CFBundleVersion='1', CFBundleShortVersionString='1.0', NSHighResolutionCapable=True)))
command('compile-sdk-abi', ['xcrun', 'clang', '-std=c11', '-Wall', '-Werror',
                           report / 'observer-abi.c', '-o', private / 'abi'], 60)
abi = json.loads(command('actual-sdk-abi', [private / 'abi'], 8))
assert abi == dict(size=ctypes.sizeof(observer.Usage), footprint=observer.Usage.footprint.offset,
                   started=observer.Usage.started.offset, lifetime_peak=observer.Usage.lifetime_peak.offset)
save('sdk-abi.json', abi)
command('compile-native-webkit', ['xcrun', 'swiftc', '-swift-version', '5', '-O', '-parse-as-library',
    report / 'observer-native.swift', '-framework', 'AppKit', '-framework', 'WebKit', '-o', program], 180)
command('adhoc-sign-observer-only', ['codesign', '--force', '--deep', '--sign', '-', '--timestamp=none', app], 30)
observer_identity = observer.identity(os.getpid())
save('observer-identity.json', observer_identity)
before_webkit = {}
for pid in observer.user_pids():
    try:
        path = observer.executable(pid)
        if 'WebKit' in path:
            before_webkit[pid] = observer.identity(pid)
    except OSError:
        pass
gui = None
owned = {}
result = dict(source=source, instrumentOnly=True, actualKhorProductOrInstallerExecuted=False,
              noMacMatrixBudgetPlatformBusyOrWholeGoalQualification=True, wholeGoalComplete=False)
try:
    overrides = {name: os.environ[name] for name in ['HOME', 'TMPDIR', 'XDG_RUNTIME_DIR']}
    overrides['KHOR_RESOURCE_PROBE_ROOT'] = str(private)
    command('launch-native-observer', ['/usr/bin/open', '-n',
        *[item for name, value in overrides.items() for item in ['--env', name + '=' + value]], app], 8)
    def readiness():
        try:
            value = json.loads((private / 'ready.json').read_text())
        except FileNotFoundError:
            return None
        assert value['actualWebKitJavaScriptReady'] and Path(value['bundle']).resolve() == app.resolve()
        return value
    ready = until(readiness, 45, 'The isolated native WebKit app did not render')
    gui = observer.identity(ready['pid'])
    assert Path(gui['executable']).resolve() == program.resolve()
    save('native-app-identity.json', gui)
    assert gui['resourceCoalition'] != observer_identity['resourceCoalition']
    maps = observer.footprint_categories(gui['pid'])
    assert observer.same_identity(gui)
    save('native-footprint-before.json', maps)
    samples = []
    anchor = time.monotonic()
    with (report / 'native-group-samples.jsonl').open('x') as out:
        for index in range(12):
            time.sleep(max(0, anchor + index * 5 - time.monotonic()))
            row = observer.group(gui, observer_identity['resourceCoalition'])
            assert any('WebContent' in p['executable'] for p in row['processes']), 'The real renderer is missing'
            for p in row['processes']:
                previous = owned.setdefault(str(p['pid']) + ':' + str(p['startAbstime']), p)
                assert previous['executable'] == p['executable'] and previous['resourceCoalition'] == p['resourceCoalition']
            samples.append(row)
            out.write(json.dumps(row) + '\n'); out.flush()
    assert len(samples) == 12 and samples[-1]['monotonic'] - samples[0]['monotonic'] >= 50
    maps = observer.footprint_categories(gui['pid'])
    assert observer.same_identity(gui)
    save('native-footprint-after.json', maps)
    unexpected = []
    for pid in observer.user_pids():
        try:
            path = observer.executable(pid)
            if 'WebKit' in path:
                actual = observer.identity(pid)
                if pid not in before_webkit or actual['startAbstime'] != before_webkit[pid]['startAbstime']:
                    if actual['resourceCoalition'] != gui['resourceCoalition']:
                        unexpected.append(actual)
        except OSError:
            pass
    assert not unexpected, ('New WebKit helpers need attribution', unexpected)
    result.update(actualNativeAppAndWebKitRendererObserved=True, actualSdkRusageAbiMatched=True,
        actualOriginalFootprintToolsAndPidBirthChecksPassed=True, samples=len(samples),
        actualOwnedProcessIdentities=list(owned.values()), newUnattributedWebKitHelpers=unexpected,
        allSampledPidsCountedOnce=True, sampledGroupPeakBytes=max(r['sumPhysicalFootprintBytes'] for r in samples))
finally:
    (private / 'quit').touch(exist_ok=False)
    if gui is not None:
        until(lambda: not observer.same_identity(gui), 30, 'The native observer did not terminate')
        until(lambda: all(not observer.same_identity(p) for p in owned.values()), 30,
              'Observed native WebKit groups did not retire')
        result['allOriginalNativeAppAndObservedRendererIdentitiesRetired'] = True
    save('probe-result.json', result)
save('probe-qualified.json', dict(instrumentOnly=True, actualObserverCapabilityPassed=True,
    actualKhorProductOrInstallerExecuted=False, noMacResourceMatrixOrWholeGoalQualification=True,
    originalSamplerSHA256=hashlib.sha256((package / 'mac-resource-observer.py').read_bytes()).hexdigest(),
    sdkAbi=abi, wholeGoalComplete=False))
print(json.dumps(dict(actualObserverCapabilityPassed=True, instrumentOnly=True, wholeGoalComplete=False)))
