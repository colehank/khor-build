"""Run complete source-bound libraries with the real Agent and isolated case output."""
from pathlib import Path
import ctypes
import datetime
import hashlib
import json
import os
import platform
import re
import shutil
import signal
import stat
import subprocess
import sys
import time
import traceback
import zipfile

control = Path(__file__).resolve().parent.parent
binding_path = control / 'scripts/runtime-publication-binding.json'
binding = json.loads(binding_path.read_text())
lane, checkout_name, output_name = sys.argv[1:]
assert lane in ['baseline', 'candidate']
case = binding['cases'][lane]
checkout, output = Path(checkout_name).resolve(), Path(output_name).resolve()
source = checkout / 'source'
output.mkdir(mode=0o700)
reports = output / 'reports'
reports.mkdir(mode=0o700)
private = output / 'private'
private.mkdir(mode=0o700)
bins = output / 'bin'
bins.mkdir(mode=0o700)


def digest(path):
    result = hashlib.sha256()
    with Path(path).open('rb') as stream:
        for block in iter(lambda: stream.read(1024**2), b''):
            result.update(block)
    return result.hexdigest()


def save(name, value):
    with (reports / name).open('x') as stream:
        json.dump(value, stream, indent=2)


def source_view(label):
    git = ['git', '-C', str(checkout)]
    assert subprocess.check_output(git + ['rev-parse', 'HEAD'], text=True).strip() == case['snapshot_commit']
    assert subprocess.check_output(git + ['rev-parse', 'HEAD:source'], text=True).strip() == case['tree']
    rows = subprocess.check_output(git + ['ls-tree', '-rz', 'HEAD:source']).split(b'\0')
    reader = subprocess.Popen(git + ['cat-file', '--batch'], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    files = {}
    for row in rows:
        if not row:
            continue
        head, name = row.split(b'\t', 1)
        mode, kind, oid = head.split()
        name = name.decode()
        assert kind == b'blob' and mode in [b'100644', b'100755']
        assert not Path(name).is_absolute() and '..' not in Path(name).parts
        reader.stdin.write(oid + b'\n')
        reader.stdin.flush()
        header = reader.stdout.readline().split()
        assert header[:2] == [oid, b'blob']
        body = reader.stdout.read(int(header[2]))
        assert reader.stdout.read(1) == b'\n'
        actual = source / name
        assert actual.is_file() and not actual.is_symlink() and actual.read_bytes() == body, name
        if os.name != 'nt':
            assert bool(actual.stat().st_mode & stat.S_IXUSR) == (mode == b'100755'), name
        files[name] = dict(mode=mode.decode(), blob=oid.decode(), bytes=len(body), sha256=hashlib.sha256(body).hexdigest())
    reader.stdin.close()
    assert reader.wait(timeout=15) == 0 and len(files) == case['physicalSourceFiles']
    value = dict(source=case['base_commit'], tree=case['tree'], snapshot=case['snapshot_commit'],
        files=files, actualPhysicalTrackedBytesAndGitModesMatch=True,
        onlyNativeLibraryAndAgentFixtureScopeNotShippingOrGitHistoryQualification=True)
    save('source-' + label + '.json', value)
    return value


def birth(child):
    if sys.platform.startswith('linux'):
        return dict(kind='linux_proc_starttime', value=Path('/proc', str(child.pid), 'stat').read_text().rsplit(')', 1)[1].split()[19])
    if os.name == 'nt':
        from ctypes import wintypes
        created, exited, kernel, user = [wintypes.FILETIME() for _ in range(4)]
        function = ctypes.WinDLL('kernel32', use_last_error=True).GetProcessTimes
        function.argtypes = [wintypes.HANDLE, *([ctypes.POINTER(wintypes.FILETIME)] * 4)]
        function.restype = wintypes.BOOL
        assert function(int(child._handle), *(ctypes.byref(value) for value in [created, exited, kernel, user]))
        return dict(kind='windows_filetime', value=str((created.dwHighDateTime << 32) | created.dwLowDateTime))
    return dict(kind='mac_ps_lstart', value=subprocess.check_output(['ps', '-p', str(child.pid), '-o', 'lstart='], text=True).strip())


env = dict(os.environ)
original_home = Path(env['HOME'])
for key in list(env):
    if key.startswith(('KHOR_', 'CARGO_PROFILE_', 'CARGO_BUILD_')) or key.endswith('_TOKEN') or key.endswith('_API_KEY') or key in [
        'RUST_MIN_STACK', 'TOKIO_WORKER_THREADS', 'RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS', 'RUSTDOCFLAGS',
        'RUSTC_WRAPPER', 'RUSTC_WORKSPACE_WRAPPER', 'PYTHONPATH', 'PYTHONHOME', 'SSH_AUTH_SOCK']:
        env.pop(key)
for part, variable in [('home', 'HOME'), ('run', 'XDG_RUNTIME_DIR'), ('tmp', 'TMPDIR'),
        ('cargo', 'CARGO_HOME'), ('target', 'CARGO_TARGET_DIR'), ('npm-cache', 'npm_config_cache'),
        ('bun-cache', 'BUN_INSTALL_CACHE_DIR')]:
    path = private / part
    path.mkdir(mode=0o700)
    env[variable] = str(path)
for name in ['.npmrc', 'global-npmrc']:
    (private / 'home' / name).write_text('')
env.update(TMP=str(private / 'tmp'), TEMP=str(private / 'tmp'), USERPROFILE=str(private / 'home'),
    RUSTUP_HOME=os.environ.get('RUSTUP_HOME', str(original_home / '.rustup')),
    CARGO_BUILD_JOBS='1', CARGO_INCREMENTAL='0', KHOR_BUILD_SOURCE=case['base_commit'],
    KHOR_HOME=str(private / 'home/.khor'), KHOR_RUNTIME_DIR=str(private / 'run'),
    npm_config_userconfig=str(private / 'home/.npmrc'), npm_config_globalconfig=str(private / 'home/global-npmrc'),
    npm_config_update_notifier='false')


def step(label, command, seconds, cwd=source):
    assert seconds > 0 and shutil.disk_usage(output).free >= 6 * 2**30
    started = time.monotonic()
    with (reports / (label + '.stdout.log')).open('xb') as out, (reports / (label + '.stderr.log')).open('xb') as err:
        child = subprocess.Popen(command, cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=out, stderr=err,
            **(dict(start_new_session=True) if os.name != 'nt' else {}))
        identity = birth(child)
        save(label + '-accepted.json', dict(command=command,pid=child.pid,birth=identity,timeoutSeconds=seconds))
        try:
            code = child.wait(timeout=seconds)
        except subprocess.TimeoutExpired:
            if os.name == 'nt':
                subprocess.run(['taskkill', '/PID', str(child.pid), '/T', '/F'], stdout=err, stderr=err, timeout=20)
            else:
                os.killpg(child.pid, signal.SIGKILL)
            child.wait(timeout=20)
            save(label + '-timeout.json', dict(originalCommandDeadlineReached=True, seconds=seconds,
                pid=child.pid, birth=identity, command=command))
            raise
    receipt = dict(label=label, command=command, exit=code, pid=child.pid, birth=identity,
        elapsedSeconds=time.monotonic() - started, timeoutSeconds=seconds, cargoJobs=1, defaultThreadStacks=True)
    save(label + '-receipt.json', receipt)
    return receipt, (reports / (label + '.stdout.log')).read_text(errors='replace')


def readback(log, expected_failure):
    rows = re.findall(r'^PUBLICATION_READBACK_CHILD_STDOUT=(.*)$', log, re.M)
    assert len(rows) == 1
    child = json.loads(rows[0])
    inner = re.findall(r'^test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;', child, re.M)
    assert inner[-1] == (('0', '1', '0') if expected_failure else ('1', '0', '0'))
    measured = re.findall(r'PUBLICATION_READBACK fresh=(\d+) reopened=(\d+) payload=(\d+) changed_payload_refused=true', child)
    assert len(measured) == 1
    fresh, reopened, payload = map(int, measured[0])
    assert payload == 8 * 2**20 and fresh >= payload and reopened >= payload
    assert (fresh > payload + 65536) == expected_failure
    return dict(freshReadCharacters=fresh, reopenedReadCharacters=reopened, payloadBytes=payload,
        changedPayloadRefused=True, actualExpectedBaselineFailure=expected_failure)


images = {}
try:
    before = source_view('before')
    save('admission.json', dict(lane=lane, nonce=binding['nonce'], source=case['base_commit'], tree=case['tree'],
        platform=platform.platform(), machine=platform.machine(), python=sys.version,
        runnerImage=os.environ.get('ImageVersion'), builder=os.environ['GITHUB_SHA'],
        workerSHA256=digest(Path(__file__)), bindingSHA256=digest(binding_path),
        diskFree=shutil.disk_usage(output).free, privateHomeAndRunAndCargoAndTargetAndNpmAndBun=True,
        sameSourceActualAgentRequiredOnUnix=True, allOriginalInventoryIncludingIgnoredRequired=True,
        shippingNodeAndFrontendBuildNotPerformed=True))
    subprocess.run(['git', '-C', str(checkout), 'bundle', 'create', str(reports / 'prepared-source.bundle'), 'HEAD'], check=True, timeout=120)
    if os.name != 'nt':
        for tool, expected in [('node', 'v22.19.0'), ('bun', '1.3.14')]:
            receipt, log = step(tool + '-version', [tool, '--version'], 30)
            assert receipt['exit'] == 0 and log.strip() == expected
        receipt, _ = step('agent-install', ['npm', 'ci', '--no-audit', '--no-fund'],
            binding['perAgentInstallSeconds'], cwd=source / 'apps/agent')
        assert receipt['exit'] == 0
        target = ('aarch64-apple-darwin' if platform.machine() == 'arm64' else 'x86_64-apple-darwin') if sys.platform == 'darwin' else 'x86_64-unknown-linux-gnu'
        agent = bins / 'khor_agent'
        receipt, _ = step('agent-build', ['node', str(source / 'apps/agent/build.mjs'), target, str(agent)],
            binding['perAgentBuildSeconds'])
        assert receipt['exit'] == 0 and agent.is_file() and not agent.is_symlink()
        agent.chmod(0o500)
        images['khor_agent'] = dict(sha256=digest(agent), bytes=agent.stat().st_size,
            kind='actual_same_source_compiled_agent_fixture', target=target,
            packageLockSHA256=digest(source / 'apps/agent/package-lock.json'), node='22.19.0', bun='1.3.14')
        save('actual-agent-fixture.json', images['khor_agent'])
        env['KHOR_TEST_AGENT_BIN'] = str(agent)
        assert source_view('after-agent') == before
    command = ['cargo', 'test', '--locked', '-j1', '--release', '--lib', '-p', 'khor-runtime', '-p', 'khor-update', '--no-run', '--message-format=json']
    receipt, log = step('build', command, binding['perBuildSeconds'])
    assert receipt['exit'] == 0
    compiler = [json.loads(line) for line in log.splitlines()]
    assert compiler[-1] == dict(reason='build-finished', success=True)
    for target, package in [('khor_runtime', 'runtime'), ('khor_update', 'update')]:
        artifacts = [row for row in compiler if row.get('reason') == 'compiler-artifact'
            and row['target']['name'] == target and row.get('executable') and row['profile']['test']]
        assert len(artifacts) == 1
        artifact = artifacts[0]
        assert artifact['profile']['opt_level'] == '3' and not artifact['profile']['debug_assertions']
        assert Path(artifact['manifest_path']) == source / 'crates' / package / 'Cargo.toml'
        original = Path(artifact['executable'])
        original.relative_to(private / 'target')
        binary = bins / (target + ('.exe' if os.name == 'nt' else ''))
        shutil.copyfile(original, binary)
        binary.chmod(0o500)
        pin = dict(sha256=digest(binary), bytes=binary.stat().st_size, artifact=artifact)
        assert pin['sha256'] == digest(original)
        images[target] = pin
    save('actual-test-images.json', images)
    with zipfile.ZipFile(output / 'actual-test-images.zip', 'x', compression=zipfile.ZIP_DEFLATED) as archive:
        for binary in bins.iterdir():
            assert digest(binary) == images[binary.stem if os.name == 'nt' else binary.name]['sha256']
            archive.write(binary, binary.name)
        archive.writestr('images-manifest.json', json.dumps(images, indent=2))
    save('images-archived-before-tests.json', dict(sha256=digest(output / 'actual-test-images.zip'),
        bytes=(output / 'actual-test-images.zip').stat().st_size, availableOnLaterFailure=True))
    results, errors = {}, []
    for target in ['khor_runtime', 'khor_update']:
        binary = bins / (target + ('.exe' if os.name == 'nt' else ''))
        receipt, log = step(target + '-inventory', [str(binary), '--list'], 60)
        assert receipt['exit'] == 0
        inventory = re.findall(r'^([^ ]+): test$', log, re.M)
        assert inventory and len(inventory) == len(set(inventory))
        save(target + '-suite-plan.json', dict(actualNames=inventory,
            totalBudgetSeconds=binding['perLibrarySeconds'], allIgnoredIncluded=True,
            everyNameExecutedOnceWithExactSelection=True))
        started = time.monotonic()
        cases = []
        for index, name in enumerate(inventory):
            remaining = binding['perLibrarySeconds'] - (time.monotonic() - started)
            label = target + '-case-' + str(index).zfill(3)
            command = [str(binary), name, '--exact', '--include-ignored', '--show-output', '--test-threads=1']
            receipt, log = step(label, command, remaining)
            expected_failure = lane == 'baseline' and sys.platform.startswith('linux') and target == 'khor_runtime' and name == binding['regressionName']
            summaries = re.findall(r'^test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;', log, re.M)
            expected_counts = ('0', '1', '0') if expected_failure else ('1', '0', '0')
            correct = bool(summaries and summaries[-1] == expected_counts and receipt['exit'] == (101 if expected_failure else 0))
            assert re.search(r'^test ' + re.escape(name) + r' \.\.\.', log, re.M), name
            measured = None
            if sys.platform.startswith('linux') and target == 'khor_runtime' and name == binding['regressionName']:
                measured = readback(log, expected_failure)
            cases.append(dict(name=name, label=label, exit=receipt['exit'],
                outerSummary=summaries[-1] if summaries else None, expectedBaselineFailure=expected_failure,
                actualOutcomeMatchesExpected=correct, counterfactual=measured))
            if not correct:
                errors.append(dict(library=target, name=name, exit=receipt['exit']))
            assert digest(binary) == images[target]['sha256']
            if 'khor_agent' in images:
                assert digest(bins / 'khor_agent') == images['khor_agent']['sha256']
        elapsed = time.monotonic() - started
        assert elapsed <= binding['perLibrarySeconds']
        assert [row['name'] for row in cases] == inventory
        results[target] = dict(actualNames=inventory, cases=cases, elapsedSeconds=elapsed,
            totalBudgetSeconds=binding['perLibrarySeconds'], physicalImageSHA256=images[target]['sha256'])
        save(target + '-suite-result.json', results[target])
    assert source_view('after') == before
    for name, pin in images.items():
        binary = bins / (name + ('.exe' if os.name == 'nt' else ''))
        assert digest(binary) == pin['sha256'] and binary.stat().st_size == pin['bytes']
    save('result.json', dict(exit=1 if errors else 0, lane=lane, source=case['base_commit'], tree=case['tree'],
        nonce=binding['nonce'], results=results, errors=errors,
        actualPhysicalSourceAndImagesUnchangedThroughAllCases=True,
        actualCounterfactualKeptAsFailureRatherThanConvertedToPass=True,
        allOriginalLibraryInventoryIncludingIgnoredExecuted=True,
        onlyNativeRuntimeAndUpdateLibrariesAndRequiredRealAgentFixture=True,
        noShippingResourceRebootFullMatrixOrWholeGoalQualification=True, wholeGoalComplete=False))
    assert not errors, errors
except BaseException:
    save('failure.json', dict(exit=1, traceback=traceback.format_exc(),
        frozenImagesAlreadyAvailable=(output / 'actual-test-images.zip').is_file(), wholeGoalComplete=False))
    raise
