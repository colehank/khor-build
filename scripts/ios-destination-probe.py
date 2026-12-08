"""Read the actual iOS target's destinations on an isolated official Mac; never build it."""
import datetime
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import time

assert sys.platform == 'darwin' and os.environ['RUNNER_ENVIRONMENT'] == 'github-hosted'
machine = platform.machine()
assert machine in ('arm64', 'x86_64')
assert 'RUST_MIN_STACK' not in os.environ and 'TOKIO_WORKER_THREADS' not in os.environ
package = Path(os.environ['RUNNER_TEMP']) / 'source-package'
builder = Path(os.environ['RUNNER_TEMP']) / 'ios-destination-builder'
report = Path(os.environ['RUNNER_TEMP']) / 'ios-destination-evidence'
builder.mkdir(mode=0o700, exist_ok=False)
report.mkdir(mode=0o700, exist_ok=False)
for name in ('home', 'run', 'tmp', 'work'):
    (builder / name).mkdir(mode=0o700)
environment = dict(os.environ, HOME=str(builder / 'home'),
                   XDG_RUNTIME_DIR=str(builder / 'run'), TMPDIR=str(builder / 'tmp'),
                   GIT_CONFIG_GLOBAL='/dev/null', GIT_CONFIG_NOSYSTEM='1')
source = builder / 'work/khor'
identity = json.loads((package / 'source.json').read_text())
assert identity['snapshot_commit'] == os.environ['EXPECTED_SNAPSHOT']
receipt = dict(source=identity, runId=os.environ['GITHUB_RUN_ID'],
               attempt=os.environ['GITHUB_RUN_ATTEMPT'], machine=machine,
               runnerArch=os.environ['RUNNER_ARCH'], commands=[],
               privateHome=environment['HOME'], privateRuntime=environment['XDG_RUNTIME_DIR'],
               privateTmp=environment['TMPDIR'], originalProbeAndTimeoutsUnmodified=True,
               noCargoNpmAppBuildInstallOrLifecycleExecution=True,
               architectureSelectionOnly=True, simulatorLifecycleQualified=False,
               wholeGoalComplete=False)
owned_device = None


def command(label, argv, timeout=120):
    started = time.monotonic()
    result = subprocess.run(argv, env=environment, cwd=source if source.exists() else builder,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=timeout)
    data = result.stdout
    (report / (label + '.log')).write_bytes(data)
    (report / (label + '.stderr.log')).write_bytes(result.stderr)
    receipt['commands'].append(dict(name=label, argv=argv, exit=result.returncode,
                                   elapsedSeconds=time.monotonic()-started,
                                   outputSHA256=hashlib.sha256(data).hexdigest(),
                                   stderrSHA256=hashlib.sha256(result.stderr).hexdigest()))
    result.check_returncode()
    return data.decode()


def state(label):
    command(label, [sys.executable, str(package / 'portable-source-state.py'),
                   str(source), str(package / 'source.json'),
                   str(report / (label + '.json')), '--require-unchanged'])


def devices(label):
    raw = command(label, ['xcrun', 'simctl', 'list', 'devices', 'available', '--json'])
    (report / (label + '.json')).write_text(raw)
    return json.loads(raw)['devices']


def matches(raw, udid):
    return [line.strip() for line in raw.splitlines()
            if 'platform:iOS Simulator' in line and re.search(r'\bid:\s*' + re.escape(udid) + r'\b', line)]


try:
    receipt['memoryBytes'] = int(command('memory', ['sysctl', '-n', 'hw.memsize']))
    receipt['diskAvailableBytes'] = shutil.disk_usage(builder).free
    assert receipt['memoryBytes'] >= 7 * 1024 ** 3
    assert receipt['diskAvailableBytes'] >= 20 * 1024 ** 3
    command('source-clone', ['git', 'clone', '--no-hardlinks', str(package / 'source.git'), str(source)])
    assert command('source-head', ['git', 'rev-parse', 'HEAD']).strip() == identity['build_commit']
    state('source-before')
    receipt['xcode'] = command('xcode', ['xcodebuild', '-version']).strip()
    receipt['sdkVersion'] = command('sdk', ['xcrun', '--sdk', 'iphonesimulator', '--show-sdk-version']).strip()
    command('runtimes', ['xcrun', 'simctl', 'list', 'runtimes', '--json'])
    before = devices('devices-before')
    previous = {row['udid'] for entries in before.values() for row in entries}
    assert not any(row['name'] == 'Khor Developer Lab' for entries in before.values() for row in entries)
    # Use the original device selector, including its unchanged command deadlines.
    selected = command('original-device-selector', [sys.executable, '-c',
        "import sys; sys.path.insert(0, 'scripts'); from khor_lab.ios_probe import dedicated_simulator; print(dedicated_simulator())"])
    udid = selected.strip()
    assert re.fullmatch(r'[0-9A-Fa-f-]{36}', udid) and udid not in previous
    owned_device = udid
    selected_devices = devices('devices-selected')
    runtime, device = next((runtime, row) for runtime, entries in selected_devices.items()
                           for row in entries if row['udid'] == udid)
    assert '.iOS-' in runtime and device['isAvailable'] and device['name'] == 'Khor Developer Lab'
    receipt.update(simulator=udid, runtime=runtime, device=device)
    project = source / 'apps/gui/src-tauri/gen/apple/khor-gui.xcodeproj'
    project_data = (project / 'project.pbxproj').read_bytes()
    assert project_data.count(b'VALID_ARCHS = arm64;') == 2
    receipt['projectSHA256'] = hashlib.sha256(project_data).hexdigest()
    receipt['originalValidArchitectures'] = 'arm64'
    common = ['xcodebuild', '-project', str(project), '-scheme', 'khor-gui_iOS',
              '-sdk', 'iphonesimulator', '-configuration', 'debug', 'ARCHS=' + machine]
    for label, extra in (('original', []), ('architecture-control', ['VALID_ARCHS=arm64 x86_64'])):
        destinations = command(label + '-destinations', common + extra + ['-showdestinations'])
        settings = command(label + '-settings', common + extra + ['-showBuildSettings', '-json'])
        # Raw JSON is retained; parse only the exact app target.
        parsed = json.loads(settings)
        target, = [row for row in parsed if row['target'] == 'khor-gui_iOS']
        relevant = {key: target['buildSettings'].get(key) for key in
                    ('ARCHS', 'VALID_ARCHS', 'EXCLUDED_ARCHS', 'SDKROOT', 'PLATFORM_NAME',
                     'IPHONEOS_DEPLOYMENT_TARGET', 'ONLY_ACTIVE_ARCH')}
        receipt[label] = dict(selectedDestinationMatches=matches(destinations, udid), settings=relevant)
    assert (project / 'project.pbxproj').read_bytes() == project_data
    state('source-after')
    receipt['sourceAndProjectUnchanged'] = True
    receipt['exit'] = 0
except BaseException as error:
    receipt.update(exit=1, error=type(error).__name__, details=str(error))
    raise
finally:
    try:
        if owned_device is not None:
            command('delete-only-owned-device', ['xcrun', 'simctl', 'delete', owned_device])
            after = devices('devices-after')
            assert not any(row['udid'] == owned_device for entries in after.values() for row in entries)
            receipt['onlyOwnedSimulatorDeleted'] = True
    finally:
        receipt['utc'] = datetime.datetime.now(datetime.timezone.utc).isoformat()
        (report / 'ios-destination.json').write_text(json.dumps(receipt, indent=2) + '\n')
