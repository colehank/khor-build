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
binding_path = control / 'scripts/runtime-native-idle-binding.json'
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
    assert reader.wait(timeout=15) == 0 and len(files) == binding['physicalSourceFiles']
    value = dict(source=case['base_commit'], tree=case['tree'], snapshot=case['snapshot_commit'],
        files=files, actualPhysicalTrackedBytesAndGitModesMatch=True,
        onlyNativeRuntimeRegressionAndAgentFixtureNotFieldOrShippingQualification=True)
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
        save(label + '-accepted.json', dict(command=command, pid=child.pid, birth=identity, timeoutSeconds=seconds))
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



images = {}
try:
    assert sys.platform.startswith('linux')
    assert os.environ['GITHUB_REPOSITORY'] == binding['repository'] == 'colehank/khor-build'
    assert os.environ['NATIVE_IDLE_REQUEST_ID'] == binding['nonce']
    before = source_view('before')
    save('binding.json', dict(lane=lane, nonce=binding['nonce'], builder=os.environ['GITHUB_SHA'],
        run=os.environ['GITHUB_RUN_ID'], case=case, regressionName=binding['regressionName'],
        workerSHA256=digest(Path(__file__)), defaultThreadStacksAndWorkerCount=True,
        actualNativeCommandEngineRuntimeNotStandaloneTokioLeaf=True, wholeGoalComplete=False))
    for tool, expected in [('node','v22.19.0'),('bun','1.3.14')]:
        receipt, log = step(tool + '-version',[tool,'--version'],30)
        assert receipt['exit'] == 0 and log.strip() == expected
    receipt, _ = step('regression-rustfmt',['rustfmt','--edition','2024','--check',
        'crates/commands/src/native_runtime_idle_tests.rs'],60)
    assert receipt['exit'] == 0
    receipt, _ = step('agent-install',['npm','ci','--no-audit','--no-fund'],
        binding['perAgentInstallSeconds'],cwd=source/'apps/agent')
    assert receipt['exit'] == 0
    agent = bins / 'khor_agent'
    receipt, _ = step('agent-build',['node',str(source/'apps/agent/build.mjs'),
        'x86_64-unknown-linux-gnu',str(agent)],binding['perAgentBuildSeconds'])
    assert receipt['exit'] == 0 and agent.is_file() and not agent.is_symlink()
    agent.chmod(0o500)
    images['khor_agent'] = dict(bytes=agent.stat().st_size,sha256=digest(agent),
        kind='actual_same_source_compiled_agent_fixture',node='22.19.0',bun='1.3.14')
    env['KHOR_TEST_AGENT_BIN'] = str(agent)
    save('actual-agent-fixture.json',images['khor_agent'])
    assert source_view('after-agent') == before
    receipt, log = step('build',['cargo','test','--locked','-j1','--release','-p','khor-commands',
        '--lib','--no-run','--message-format=json'],binding['perBuildSeconds'])
    assert receipt['exit'] == 0
    compiler = [json.loads(line) for line in log.splitlines()]
    assert compiler[-1] == dict(reason='build-finished',success=True)
    artifacts = [row for row in compiler if row.get('reason') == 'compiler-artifact'
        and row['target']['name'] == 'khor_commands' and row.get('executable') and row['profile']['test']]
    assert len(artifacts) == 1
    artifact = artifacts[0]
    assert artifact['profile']['opt_level'] == '3' and not artifact['profile']['debug_assertions'] and not artifact['features']
    assert artifact['manifest_path'] == str(source/'crates/commands/Cargo.toml')
    binary = bins/'native_commands_tests'
    original = Path(artifact['executable'])
    original.relative_to(private/'target')
    shutil.copy2(original,binary); binary.chmod(0o500)
    images['native_commands_tests'] = dict(artifact=artifact,bytes=binary.stat().st_size,sha256=digest(binary))
    save('actual-test-images.json',images)
    with zipfile.ZipFile(output/'actual-test-images.zip','x',compression=zipfile.ZIP_DEFLATED)as archive:
        for name,pin in images.items():
            assert digest(bins/name) == pin['sha256']
            archive.write(bins/name,name)
        archive.writestr('images-manifest.json',json.dumps(images,indent=2))
    save('images-archived-before-tests.json',dict(bytes=(output/'actual-test-images.zip').stat().st_size,
        sha256=digest(output/'actual-test-images.zip'),availableOnLaterFailure=True))
    name = binding['regressionName']
    receipt, inventory = step('inventory',[str(binary),name,'--exact','--list'],60)
    assert receipt['exit'] == 0 and re.findall(r'^([^ ]+): test$',inventory,re.M) == [name]
    receipt, log = step('regression',[str(binary),name,'--exact','--include-ignored','--show-output',
        '--test-threads=1'],binding['perCaseSeconds'])
    expected_failure = lane == 'baseline'
    assert receipt['exit'] == (101 if expected_failure else 0)
    counts = re.findall(r'^test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;',log,re.M)
    assert counts[-1] == (('0','1','0') if expected_failure else ('1','0','0'))
    children = re.findall(r'^NATIVE_RUNTIME_IDLE_CHILD_STDOUT=(.*)$',log,re.M)
    assert len(children) == 1
    child = json.loads(children[0])
    child_counts = re.findall(r'^test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;',child,re.M)
    assert child_counts[-1] == counts[-1]
    rows = [json.loads(line) for line in re.findall(r'NATIVE_RUNTIME_IDLE_SAMPLE=(\{[^\n]*\})',child,re.M)]
    assert len(rows) == 15
    assert [row['phase']for row in rows] == ['baseline']*3+['burst_completed']+['steady']*10+['shutdown']
    assert [row['completedJobs']for row in rows] == [1,2,3,7]+list(range(8,18))+[17]
    assert len({(row['pid'],row['birth'])for row in rows}) == 1
    assert all(row['ownedRuntimeThreads'] == len(row['threads'])for row in rows) and rows[-1]['ownedRuntimeThreads'] == 0
    assert 'NATIVE_RUNTIME_ACTIVE_IO heldMilliseconds=1500 released=false' in child
    raw_result = re.findall(r'^NATIVE_RUNTIME_IDLE_RESULT=(.*)$',child,re.M)
    assert len(raw_result) == 1
    result = json.loads(raw_result[0])
    workers = {row['availableParallelism']for row in rows}
    assert len(workers) == 1 and next(iter(workers)) > 0
    pre_runtime = {tuple(identity)for identity in rows[0]['preRuntimeThreads']}
    assert len(pre_runtime) >= 2
    for row in rows:
        identities = {(thread['tid'],thread['birth'])for thread in row['threads']}
        assert len(identities) == row['ownedRuntimeThreads']
        assert {tuple(identity)for identity in row['preRuntimeThreads']} == pre_runtime
        assert not identities.intersection(pre_runtime)
        assert all(thread['name'] and thread['tid'] > 0 and thread['birth'] >= int(row['birth'])for thread in row['threads'])
    assert all(row['ownedRuntimeThreads'] >= next(iter(workers))for row in rows[:-1])
    base = [row['ownedRuntimeThreads']for row in rows if row['phase']=='baseline']
    late = [row['ownedRuntimeThreads']for row in rows if row['phase']=='steady'][-4:]
    assert result['baselineRange'] == [min(base),max(base)]
    assert result['lateSteadyRange'] == [min(late),max(late)]
    assert result['completedJobs'] == 17 and result['activeIoSurvivedIdleLifetime'] and result['allOwnedThreadsExited']
    if expected_failure:
        assert min(late) > max(base)
        assert "periodic native work retained the burst's idle workers" in child
    else:
        assert min(late) >= min(base) and max(late) <= max(base)
    assert source_view('after') == before
    for name,pin in images.items():
        assert digest(bins/name) == pin['sha256']
    save('result.json',dict(exit=0,lane=lane,source=case['base_commit'],tree=case['tree'],
        nonce=binding['nonce'],actualRegressionExit=receipt['exit'],expectedBaselineFailure=expected_failure,
        measurements=result,actualNativeRuntimeAndPhysicalImageVerified=True,
        rawExpectedFailureRetained=True,noFieldResourceShippingFullMatrixOrWholeGoalQualification=True,
        wholeGoalComplete=False))
except BaseException:
    save('failure.json',dict(exit=1,traceback=traceback.format_exc(),
        frozenImagesAlreadyAvailable=(output/'actual-test-images.zip').is_file(),wholeGoalComplete=False))
    raise
