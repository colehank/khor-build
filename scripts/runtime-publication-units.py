"""Run source-bound native library contracts and retain the real counterfactual."""
from pathlib import Path
import ctypes, datetime, hashlib, json, os, platform, re, shutil, signal, stat, subprocess, sys, time, traceback, zipfile

control = Path(__file__).resolve().parent.parent
binding_path = control / 'scripts/runtime-publication-binding.json'
binding = json.loads(binding_path.read_text())
lane, checkout_name, output_name = sys.argv[1:]
assert lane in ['baseline', 'candidate']
case = binding['cases'][lane]
checkout, output = Path(checkout_name).resolve(), Path(output_name).resolve()
source = checkout / 'source'
output.mkdir(mode=0o700)
reports = output / 'reports'; reports.mkdir(mode=0o700)
private = output / 'private'; private.mkdir(mode=0o700)
sha = lambda b: hashlib.sha256(b).hexdigest()
def digest(path):
    h = hashlib.sha256()
    with Path(path).open('rb') as stream:
        for block in iter(lambda: stream.read(1024**2), b''): h.update(block)
    return h.hexdigest()
def save(name, value):
    (reports / name).open('x').write(json.dumps(value, indent=2))
def source_view(label):
    git = ['git', '-C', str(checkout)]
    assert subprocess.check_output(git + ['rev-parse', 'HEAD'], text=True).strip() == case['snapshot_commit']
    assert subprocess.check_output(git + ['rev-parse', 'HEAD:source'], text=True).strip() == case['tree']
    rows = subprocess.check_output(git + ['ls-tree', '-rz', 'HEAD:source']).split(b'\0')
    reader = subprocess.Popen(git + ['cat-file', '--batch'], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    files = {}
    for row in rows:
        if not row: continue
        head, name = row.split(b'\t', 1); mode, kind, oid = head.split(); name = name.decode()
        assert kind == b'blob' and mode in [b'100644', b'100755']
        assert not Path(name).is_absolute() and '..' not in Path(name).parts
        reader.stdin.write(oid + b'\n'); reader.stdin.flush()
        header = reader.stdout.readline().split(); assert header[:2] == [oid, b'blob']
        body = reader.stdout.read(int(header[2])); assert reader.stdout.read(1) == b'\n'
        actual = source / name
        assert actual.is_file() and not actual.is_symlink() and actual.read_bytes() == body, name
        if os.name != 'nt': assert bool(actual.stat().st_mode & stat.S_IXUSR) == (mode == b'100755'), name
        files[name] = dict(mode=mode.decode(), blob=oid.decode(), bytes=len(body), sha256=sha(body))
    reader.stdin.close(); assert reader.wait(timeout=15) == 0 and len(files) == 3585
    value = dict(source=case['base_commit'], tree=case['tree'], snapshot=case['snapshot_commit'],
        files=files, actualPhysicalTrackedBytesAndGitModesMatch=True,
        onlyTwoLibrariesCompiledNotWholeSourceOrGitHistoryQualification=True)
    save('source-' + label + '.json', value)
    return value
def birth(child):
    if sys.platform.startswith('linux'):
        return dict(kind='linux_proc_starttime', value=Path('/proc', str(child.pid), 'stat').read_text().rsplit(')',1)[1].split()[19])
    if os.name == 'nt':
        from ctypes import wintypes
        created, exited, kernel, user = [wintypes.FILETIME() for _ in range(4)]
        fn = ctypes.WinDLL('kernel32', use_last_error=True).GetProcessTimes
        fn.argtypes = [wintypes.HANDLE, *([ctypes.POINTER(wintypes.FILETIME)]*4)]
        fn.restype = wintypes.BOOL
        assert fn(int(child._handle), *(ctypes.byref(v) for v in [created, exited, kernel, user]))
        return dict(kind='windows_filetime', value=str((created.dwHighDateTime << 32) | created.dwLowDateTime))
    return dict(kind='mac_ps_lstart', value=subprocess.check_output(['ps','-p',str(child.pid),'-o','lstart='],text=True).strip())
env = dict(os.environ)
original_home = Path(env['HOME'])
for key in list(env):
    if key.startswith('KHOR_') or key.endswith('_TOKEN') or key.endswith('_API_KEY') or key in [
        'RUST_MIN_STACK','TOKIO_WORKER_THREADS','RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS','RUSTDOCFLAGS',
        'RUSTC_WRAPPER','RUSTC_WORKSPACE_WRAPPER','PYTHONPATH','PYTHONHOME','SSH_AUTH_SOCK']:
        env.pop(key)
for part, variable in [('home','HOME'),('run','XDG_RUNTIME_DIR'),('tmp','TMPDIR'),('cargo','CARGO_HOME'),('target','CARGO_TARGET_DIR')]:
    path = private / part; path.mkdir(mode=0o700); env[variable] = str(path)
env.update(TMP=str(private/'tmp'), TEMP=str(private/'tmp'), RUSTUP_HOME=os.environ.get('RUSTUP_HOME',str(original_home/'.rustup')),
    CARGO_BUILD_JOBS='1', CARGO_INCREMENTAL='0', KHOR_BUILD_SOURCE=case['base_commit'],
    KHOR_HOME=str(private/'home/.khor'), KHOR_RUNTIME_DIR=str(private/'run'))
receipts = []
def step(label, command, seconds):
    assert shutil.disk_usage(output).free >= 6*2**30
    before = time.monotonic()
    with (reports/(label+'.stdout.log')).open('xb') as out, (reports/(label+'.stderr.log')).open('xb') as err:
        child = subprocess.Popen(command, cwd=source, env=env, stdin=subprocess.DEVNULL, stdout=out, stderr=err,
            **(dict(start_new_session=True) if os.name != 'nt' else {}))
        identity = birth(child)
        try: code = child.wait(timeout=seconds)
        except subprocess.TimeoutExpired:
            if os.name == 'nt':
                subprocess.run(['taskkill','/PID',str(child.pid),'/T','/F'],stdout=err,stderr=err,timeout=20)
            else:
                os.killpg(child.pid,signal.SIGKILL)
            child.wait(timeout=20)
            code = child.returncode
            save(label+'-timeout.json',dict(originalCommandDeadlineReached=True,seconds=seconds))
            raise
    receipt = dict(label=label, command=command, exit=code, pid=child.pid, birth=identity,
        elapsedSeconds=time.monotonic()-before, timeoutSeconds=seconds, cargoJobs=1, defaultThreadStacks=True)
    receipts.append(receipt); save(label+'-receipt.json',receipt)
    return code, (reports/(label+'.stdout.log')).read_text(errors='replace')
try:
    before = source_view('before')
    save('admission.json',dict(lane=lane, nonce=binding['nonce'], source=case['base_commit'], tree=case['tree'],
        platform=platform.platform(), machine=platform.machine(), python=sys.version,
        runnerImage=os.environ.get('ImageVersion'), builder=os.environ['GITHUB_SHA'],
        workerSHA256=digest(Path(__file__)), bindingSHA256=digest(binding_path),
        diskFree=shutil.disk_usage(output).free, privateHomeAndRunAndCargoAndTarget=True,
        sourceMaterializedFromActualSnapshot=True, heavyNodeAndShippingBuildNotPerformed=True))
    subprocess.run(['git','-C',str(checkout),'bundle','create',str(reports/'prepared-source.bundle'),'HEAD'],check=True,timeout=120)
    command=['cargo','test','--locked','-j1','--release','--lib','-p','khor-runtime','-p','khor-update','--no-run','--message-format=json']
    code, log = step('build',command,binding['perBuildSeconds']); assert code == 0
    rows=[json.loads(line) for line in log.splitlines()]
    assert rows[-1] == dict(reason='build-finished',success=True)
    images={}; results={}; bins=output/'bin'; bins.mkdir(mode=0o700)
    for target in ['khor_runtime','khor_update']:
        artifacts=[row for row in rows if row.get('reason')=='compiler-artifact' and row['target']['name']==target and row.get('executable') and row['profile']['test']]
        assert len(artifacts)==1; artifact=artifacts[0]; profile=artifact['profile']
        assert profile['opt_level']=='3' and not profile['debug_assertions']
        package='runtime' if target=='khor_runtime' else 'update'
        assert Path(artifact['manifest_path'])==source/'crates'/package/'Cargo.toml'
        original=Path(artifact['executable']); original.relative_to(private/'target')
        binary=bins/(target+('.exe' if os.name=='nt' else '')); shutil.copyfile(original,binary); binary.chmod(0o500)
        image=dict(sha256=digest(binary),bytes=binary.stat().st_size,artifact=artifact)
        assert image['sha256']==digest(original); images[target]=image
        code, inventory_log=step(target+'-inventory',[str(binary),'--list'],60); assert code==0
        inventory=re.findall(r'^([^ ]+): test$',inventory_log,re.M); assert inventory and len(set(inventory))==len(inventory)
        code, test_log=step(target+'-tests',[str(binary),'--include-ignored','--show-output','--test-threads=1'],binding['perLibrarySeconds'])
        executed=re.findall(r'^test (\S+) \.\.\. (ok|FAILED)$',test_log,re.M)
        counts=re.findall(r'^test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;',test_log,re.M)
        assert sorted(inventory)==sorted(n for n,s in executed) and counts and counts[-1][2]=='0'
        assert sum(map(int,counts[-1][:2]))==len(inventory) and digest(binary)==image['sha256']
        expected_failure=lane=='baseline' and sys.platform.startswith('linux') and target=='khor_runtime'
        failed=[n for n,s in executed if s=='FAILED']
        assert code==(101 if expected_failure else 0)
        assert failed==([binding['regressionName']] if expected_failure else [])
        counterfactual=None
        if sys.platform.startswith('linux') and target=='khor_runtime':
            child_rows=re.findall(r'^PUBLICATION_READBACK_CHILD_STDOUT=(.*)$',test_log,re.M); assert len(child_rows)==1
            child=json.loads(child_rows[0]); inner=re.findall(r'^test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;',child,re.M)
            assert inner[-1]==(('0','1','0') if expected_failure else ('1','0','0'))
            measured=re.findall(r'PUBLICATION_READBACK fresh=(\d+) reopened=(\d+) payload=(\d+) changed_payload_refused=true',child)
            assert len(measured)==1; fresh,reopened,payload=map(int,measured[0]); assert payload==8*2**20 and reopened>=payload and fresh>=payload
            assert (fresh>payload+65536) == expected_failure
            counterfactual=dict(freshReadCharacters=fresh,reopenedReadCharacters=reopened,payloadBytes=payload,
                changedPayloadRefused=True,actualExpectedRegressionObserved=expected_failure)
        results[target]=dict(exit=code,actualNames=inventory,executed=executed,outerSummary=counts[-1],
            actualExpectedBaselineFailure=expected_failure,counterfactual=counterfactual,physicalImageSHA256=image['sha256'])
    after=source_view('after'); assert after==before
    save('actual-test-images.json',images)
    with zipfile.ZipFile(output/'actual-test-images.zip','x',compression=zipfile.ZIP_DEFLATED)as archive:
        for binary in bins.iterdir():archive.write(binary,binary.name)
        archive.writestr('images-manifest.json',json.dumps(images,indent=2))
    save('result.json',dict(exit=0,lane=lane,source=case['base_commit'],tree=case['tree'],nonce=binding['nonce'],
        results=results,actualPhysicalSourceAndImagesUnchangedThroughTests=True,
        actualCounterfactualKeptAsFailureRatherThanConvertedToPass=True,
        onlyNativeRuntimeAndUpdateLibraryScope=True,noShippingResourceRebootFullMatrixOrWholeGoalQualification=True,
        wholeGoalComplete=False))
except BaseException:
    save('failure.json',dict(exit=1,traceback=traceback.format_exc(),wholeGoalComplete=False))
    raise
