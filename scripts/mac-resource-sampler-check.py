"""Exercise the new sampler against real native processes; never execute Khor."""
import ast
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import plistlib
import signal
import subprocess
import sys
import time

assert sys.platform == 'darwin' and os.environ['RUNNER_ENVIRONMENT'] == 'github-hosted'
assert os.environ['RUNNER_ARCH'] == 'ARM64'
os.umask(0o077)
sys.dont_write_bytecode = True
package = Path(os.environ['RUNNER_TEMP']) / 'source-package'
spec = importlib.util.spec_from_file_location('matrix_driver', package / 'mac-resource-matrix.py')
driver = importlib.util.module_from_spec(spec)
spec.loader.exec_module(driver)
spec = importlib.util.spec_from_file_location('matrix_sampler', package / 'mac-resource-sample.py')
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
root = driver.private(Path(os.environ['RUNNER_TEMP']) / 'mac-matrix-sampler-check')
report = driver.private(Path(os.environ['RUNNER_TEMP']) / 'mac-matrix-sampler-evidence')
home, runtime, temporary = [driver.private(root / name) for name in ('home', 'runtime', 'tmp')]
environment = dict(os.environ, HOME=str(home), XDG_RUNTIME_DIR=str(runtime), TMPDIR=str(temporary),
                   KHOR_RESOURCE_PROBE_ROOT=str(root))
for name in ('GH_TOKEN', 'GITHUB_TOKEN', 'RUST_MIN_STACK', 'TOKIO_WORKER_THREADS', 'MALLOC_CONF', 'MALLOC_ARENA_MAX'):
    environment.pop(name, None)
commands = driver.Commands(report, environment)
config = json.loads((package / 'mac-resource-matrix.json').read_text())
assert driver.digest(package / 'mac-resource-observer.py') == config['originalNativeObserverSHA256']
identity = json.loads((package / 'source.json').read_text())
assert identity['snapshot_commit'] == os.environ['EXPECTED_SNAPSHOT']
assert identity['base_commit'] == config['expectedSource'] and identity['tree'] == config['expectedTree'] and not identity['dirty']
admission = json.loads((package / 'mac-resource-matrix-admission.json').read_text())
assert admission['ready'] is False
out = dict(runId=os.environ['GITHUB_RUN_ID'], attempt=os.environ['GITHUB_RUN_ATTEMPT'], source=identity,
           actualKhorProductOrInstallerExecuted=False, fullMacResourceMatrixQualified=False,
           nativeInstrumentOnly=True, wholeGoalComplete=False)
usage_records = []
usage_lock = __import__('threading').Lock()
original_usage = module.native.usage
def observed_usage(pid):
    value = original_usage(pid)
    record = dict(pid=pid, monotonic=time.monotonic(), started=int(value.started),
        footprint=int(value.footprint), lifetimePeak=int(value.lifetime_peak),
        userTimeNs=int(value.user), systemTimeNs=int(value.system), rawV4Hex=bytes(value).hex())
    with usage_lock:
        usage_records.append(record)
    return value
module.native.usage = observed_usage
sampler = reference = gui = None
measurement_children = []
try:
    memory = int(commands.run('physical-memory', ['sysctl', '-n', 'hw.memsize']))
    assert memory >= 7 * 1024**3 and __import__('shutil').disk_usage(root).free >= 20 * 1024**3
    driver.sdk_tools(package, root, report, commands)
    original = (package / 'mac-resource-probe.py').read_text()
    source, = [n.value.value for n in ast.parse(original).body if isinstance(n, ast.Assign)
                and any(isinstance(t, ast.Name) and t.id == 'native_source' for t in n.targets)]
    swift = root / 'native.swift'
    swift.write_text(source)
    (report / swift.name).write_text(source)
    app = root / 'SamplerFixture.app'
    programs = app / 'Contents/MacOS'
    programs.mkdir(parents=True, mode=0o700)
    binary = programs / 'Observer'
    commands.run('compile-original-native-webkit', ['xcrun', 'swiftc', '-parse-as-library', swift, '-o', binary])
    (app / 'Contents/Info.plist').write_bytes(plistlib.dumps(dict(
        CFBundleExecutable='Observer', CFBundleIdentifier='io.github.colehank.khor.matrix-sampler-fixture',
        CFBundleName='MatrixSamplerFixture', CFBundlePackageType='APPL', CFBundleVersion='1',
        CFBundleShortVersionString='0.0.0', LSMinimumSystemVersion='13.0', NSHighResolutionCapable=True)))
    commands.run('sign-only-native-fixture', ['codesign', '--force', '--sign', '-', app])
    reference = subprocess.Popen(['/bin/sleep', '600'], env=environment)
    control_program = root / 'measurement-sleep'
    __import__('shutil').copyfile('/bin/sleep', control_program)
    control_program.chmod(0o700)
    assert driver.digest(control_program) == driver.digest('/bin/sleep')
    sampler = module.Sampler(report / 'samples.jsonl', [app, control_program], binary, config['protocol'])
    original_reference = sampler.register('reference', reference.pid)
    sampler.start()
    names = ('HOME', 'XDG_RUNTIME_DIR', 'TMPDIR', 'KHOR_RESOURCE_PROBE_ROOT')
    arguments = [word for name in names for word in ('--env', name + '=' + environment[name])]
    commands.run('launch-only-native-fixture', ['/usr/bin/open', '-n', *arguments, app], timeout=8)
    ready = driver.wait(lambda: json.loads((root / 'ready.json').read_text()), 60, 'Original native WebKit readiness', sampler)
    assert ready['actualWebKitJavaScriptReady'] and Path(ready['bundle']) == app
    gui = sampler.register('gui', ready['pid'])
    assert gui['resourceCoalition'] != original_reference['resourceCoalition']
    sampler.set_phase('measurement-control-census')
    with sampler.lock:
        controlled = subprocess.Popen([control_program, '30'], env=environment)
        measurement_children.append(controlled)
        control_identity = sampler.control(controlled.pid)
        unregistered = subprocess.Popen([control_program, '30'], env=environment)
        measurement_children.append(unregistered)
        time.sleep(.2)  # Settle this test helper before its first full resource read.
        counted_identity = module.native.identity(unregistered.pid)
        census = sampler.collect()
    assert control_identity is not None and module.key(control_identity) != module.key(counted_identity)
    assert not any(module.key(row) == module.key(control_identity) for row in census['processes'])
    assert any(module.key(row) == module.key(control_identity) for row in census['excludedMeasurementControls'])
    assert any(module.key(row) == module.key(counted_identity) for row in census['processes'])
    assert any(module.key(row) == module.key(original_reference) for row in census['processes'])
    for child in (controlled, unregistered):
        child.terminate()
        child.wait(timeout=5)
    short_children = []
    for _ in range(64):
        with sampler.lock:
            child = subprocess.Popen([control_program, '0'], env=environment)
            bound = sampler.control(child.pid)
        assert child.wait(timeout=5) == 0
        short_children.append(dict(pid=child.pid, actualBirthIdentity=bound, exit=child.returncode))
    driver.save(report / 'actual-measurement-control-census.json', dict(
        originalReference=original_reference, controlledChild=control_identity, sameProgramUnregisteredChild=counted_identity,
        controlledProgram=str(control_program), controlledProgramSHA256=driver.digest(control_program),
        actualCensus=census, actualShortLivedChildren=short_children,
        exclusionUsesExactPidAndKernelBirthNotExecutablePath=True, originalProductCountersAndNativeObserverUnchanged=True))
    steady = sampler.measure('actual-native-reference-and-gui')
    original_group = module.native.group(gui, sampler.observer['resourceCoalition'])
    assert original_group['readErrors'] == []
    current = sampler.collect()
    rows = {module.key(row): row for row in current['processes']}
    assert module.key(original_reference) in rows and rows[module.key(original_reference)]['role'] == 'instrument-reference'
    assert not rows[module.key(original_reference)]['guiExclusive']
    assert current['sumKhorPhysicalFootprintBytes'] == sum(row['physicalFootprintBytes'] for row in rows.values() if row['guiExclusive'])
    for row in original_group['processes']:
        if module.same(row):
            assert module.key(row) in rows and rows[module.key(row)]['guiExclusive']
    assert any(Path(row['executable']).name == 'com.apple.WebKit.WebContent' for row in original_group['processes'])
    driver.save(report / 'native-independent-group.json', original_group)
    sampler.allow_exit('gui')
    sampler.set_phase('after-normal-gui-quit-reference-still-live')
    (root / 'quit').touch(exist_ok=False)
    driver.wait(lambda: not module.same(gui), 30, 'Normal native App quit', sampler)
    driver.wait(sampler.gui_resources_retired, 30, 'Native GUI helpers retired', sampler)
    sampler.wait(6)
    after = sampler.collect()
    assert after['readErrors'] == [] and after['sumKhorPhysicalFootprintBytes'] == 0
    assert module.same(original_reference) and not any(row['guiExclusive'] for row in after['processes'])
    assert all(not module.same(row) for row in original_group['processes'])
    sampler.allow_exit('reference')
    reference.terminate()
    reference.wait(timeout=5)
    sampler.finish()
    out.update(exit=0, originalNativeSwiftSourceSHA256=hashlib.sha256(source.encode()).hexdigest(),
        actualOriginalNativeWebKitGuiAndIndependentBackgroundReferenceObserved=True,
        actualSdkAbiVerified=True, actualOneSecondNativeSamplingAndQuietWindow=steady,
        actualIndependentOriginalSamplerSameSurvivingGuiPidBirthSet=True,
        actualNormalGuiAndPlatformHelpersRetiredWhileOriginalReferenceStayedLive=True,
        originalGui=gui, originalReference=original_reference, afterGuiQuit=after,
        actualObservedNativeProcessNames=sorted({Path(row['executable']).name for row in sampler.seen.values()}))
except BaseException as error:
    out.update(exit=1, errorClass=type(error).__name__, error=str(error))
    raise
finally:
    driver.save(report / 'native-usage-observations.json', dict(
        observations=usage_records, originalNativeUsageReturnValuesUnmodified=True,
        sdkUsageBytes=__import__('ctypes').sizeof(module.native.Usage),
        samplerErrorTraceback=sampler.error_traceback if sampler is not None else None,
        lastCatalogueContext=sampler.last_catalogue_context if sampler is not None else None))
    for child in measurement_children:
        if child.poll() is None:
            child.terminate()
            child.wait(timeout=5)
    if sampler is not None:
        sampler.stop.set()
        sampler.thread.join(timeout=15)
        if not sampler.stream.closed:
            sampler.stream.close()
    (root / 'quit').touch(exist_ok=True)
    if reference is not None and reference.poll() is None:
        reference.terminate()
        reference.wait(timeout=5)
    if gui is not None and module.same(gui):
        os.kill(gui['pid'], signal.SIGTERM)
    out['commands'] = commands.rows
    out['utc'] = __import__('datetime').datetime.now(__import__('datetime').timezone.utc).isoformat()
    driver.save(report / 'sampler-check.json', out)
