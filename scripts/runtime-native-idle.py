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




images={}
try:
    assert sys.platform.startswith('linux') and os.environ['GITHUB_REPOSITORY']=='colehank/khor-build'
    assert os.environ['NATIVE_IDLE_REQUEST_ID']==binding['nonce']
    before=source_view('before')
    originals={}
    for kind in ['reports','images']:
        item=case['original_'+kind+'_artifact']
        metadata=json.loads(subprocess.check_output(['gh','api','repos/colehank/khor-build/actions/artifacts/'+str(item['id'])],text=True,timeout=45))
        assert metadata['workflow_run']['id']==binding['originalCompilationRun']and metadata['workflow_run']['head_sha']==binding['originalCompilationBuilder']and not metadata['expired']
        assert metadata['digest']==item['digest']and metadata['size_in_bytes']==item['size_in_bytes']
        archive=output/('original-'+kind+'.zip')
        with archive.open('xb')as stream:subprocess.run(['gh','api','repos/colehank/khor-build/actions/artifacts/'+str(item['id'])+'/zip'],stdout=stream,check=True,timeout=180)
        assert digest(archive)==item['digest'].split(':',1)[1]and archive.stat().st_size==item['size_in_bytes']
        originals[kind]=archive
    import io
    with zipfile.ZipFile(originals['reports'])as archive:
        compiled=json.loads(archive.read('actual-test-images.json'));original_source=json.loads(archive.read('source-before.json'));original_after_agent=json.loads(archive.read('source-after-agent.json'));build=json.loads(archive.read('build-receipt.json'))
        assert original_source==original_after_agent and original_source['files']==before['files']and original_source['source']==case['base_commit']and original_source['tree']==case['tree']
        assert build['exit']==0 and build['timeoutSeconds']==3600 and build['elapsedSeconds']<=3600 and build['command']==['cargo','test','--locked','-j1','--release','-p','khor-commands','--lib','--no-run','--message-format=json']
        save('original-compilation-source.json',original_source);save('original-build-receipt.json',build)
    with zipfile.ZipFile(originals['images'])as outer:
        assert outer.namelist()==['actual-test-images.zip'];image_body=outer.read('actual-test-images.zip')
    (output/'actual-test-images.zip').open('xb').write(image_body)
    with zipfile.ZipFile(io.BytesIO(image_body))as archive:
        images=json.loads(archive.read('images-manifest.json'));assert images==compiled and set(images)=={'native_commands_tests','khor_agent'}
        for name,pin in images.items():
            binary=bins/name
            with archive.open(name)as src,binary.open('xb')as dst:shutil.copyfileobj(src,dst)
            binary.chmod(0o500);assert binary.stat().st_size==pin['bytes']and digest(binary)==pin['sha256']
        artifact=images['native_commands_tests']['artifact'];assert artifact['profile']['opt_level']=='3'and artifact['profile']['test']and not artifact['profile']['debug_assertions']and artifact['features']==[]
    del image_body
    env['KHOR_TEST_AGENT_BIN']=str(bins/'khor_agent')
    save('actual-test-images.json',images)
    save('binding.json',dict(lane=lane,nonce=binding['nonce'],builder=os.environ['GITHUB_SHA'],run=os.environ['GITHUB_RUN_ID'],case=case,workerSHA256=digest(Path(__file__)),originalCompilationRun=binding['originalCompilationRun'],noProductOrFixtureRebuildPerformed=True,onlyExpectedPanicReadFromActualChildStderrFixed=True,wholeGoalComplete=False))
    assert source_view('after-image-admission')==before
    binary=bins/'native_commands_tests'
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
    child_stderr = json.loads(re.findall(r'^NATIVE_RUNTIME_IDLE_CHILD_STDERR=(.*)$',log,re.M)[0])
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
        assert "periodic native work retained the burst's idle workers" in child + child_stderr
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
