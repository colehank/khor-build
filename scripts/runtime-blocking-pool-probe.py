"""Run a declared leaf example against the verified source snapshot and pinned Tokio."""
from pathlib import Path
import datetime
import hashlib
import json
import os
import re
import shutil
import signal
import stat
import subprocess
import sys
import tarfile
import time
import traceback
import zipfile

NONCE = 'd0db141d47cb4455b63085279696ff60'
control = Path(__file__).resolve().parent.parent
assert sys.platform.startswith('linux')
assert os.environ['GITHUB_REPOSITORY'] == 'colehank/khor-build'
assert os.environ['BLOCKING_PROBE_REQUEST_ID'] == NONCE
case = json.loads((control / 'scripts/runtime-publication-binding.json').read_text())['cases']['candidate']
assert case['base_commit'] == '5ab7400ef7cd1ea6f8123b2e6377797a40f162b6'
assert case['snapshot_commit'] == '28f273867bae4db0960559f8df063d4364c53a44'
assert case['tree'] == '1f469566dc104d60eb6b24c2e1709b576dd5d39a'
checkout, output = [Path(v).resolve() for v in sys.argv[1:]]
source = checkout / 'source'
output.mkdir(mode=0o700)
reports = output / 'reports'
reports.mkdir(mode=0o700)
private = output / 'private'
private.mkdir(mode=0o700)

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
    assert reader.wait(timeout=15) == 0 and len(files) == 3585
    value = dict(source=case['base_commit'], tree=case['tree'], snapshot=case['snapshot_commit'],
        files=files, actualPhysicalTrackedBytesAndGitModesMatch=True,
        onlyTokioMechanismNotKhorProductOrGitHistoryQualification=True)
    save('source-' + label + '.json', value)
    return value


def step(label, command, seconds, env):
    assert shutil.disk_usage(output).free >= 6 * 2**30
    started = time.monotonic()
    with (reports / (label + '.stdout.log')).open('xb') as out, (reports / (label + '.stderr.log')).open('xb') as err:
        child = subprocess.Popen(command, cwd=source, env=env, stdin=subprocess.DEVNULL,
            stdout=out, stderr=err, start_new_session=True)
        born = Path('/proc', str(child.pid), 'stat').read_text().rsplit(')', 1)[1].split()[19]
        save(label + '-accepted.json', dict(pid=child.pid, birth=born, command=command,
            timeoutSeconds=seconds, hostUtc=datetime.datetime.now(datetime.timezone.utc).isoformat()))
        try:
            code = child.wait(timeout=seconds)
        except subprocess.TimeoutExpired:
            assert Path('/proc', str(child.pid), 'stat').read_text().rsplit(')', 1)[1].split()[19] == born
            os.killpg(child.pid, signal.SIGKILL)
            child.wait(timeout=20)
            save(label + '-timeout.json', dict(actualCommandDeadlineReached=True, pid=child.pid, birth=born,
                timeoutSeconds=seconds, command=command))
            raise
    receipt = dict(exit=code, pid=child.pid, birth=born, command=command,
        elapsedSeconds=time.monotonic()-started, timeoutSeconds=seconds, cargoJobs=1,
        defaultWorkerCountAndThreadStack=True)
    save(label + '-receipt.json', receipt)
    return receipt


try:
    source_before = source_view('before')
    env = dict(os.environ)
    original_home = Path(env['HOME'])
    for key in list(env):
        if key.startswith(('KHOR_', 'CARGO_PROFILE_', 'CARGO_BUILD_')) or key.endswith(('_TOKEN', '_API_KEY')) or key in [
            'RUST_MIN_STACK', 'TOKIO_WORKER_THREADS', 'RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS', 'RUSTDOCFLAGS',
            'RUSTC_WRAPPER', 'RUSTC_WORKSPACE_WRAPPER', 'PYTHONPATH', 'PYTHONHOME', 'SSH_AUTH_SOCK']:
            env.pop(key)
    for part, key in [('home', 'HOME'), ('run', 'XDG_RUNTIME_DIR'), ('tmp', 'TMPDIR'),
        ('cargo', 'CARGO_HOME'), ('target', 'CARGO_TARGET_DIR')]:
        folder = private / part
        folder.mkdir(mode=0o700)
        env[key] = str(folder)
    env.update(RUSTUP_HOME=os.environ.get('RUSTUP_HOME', str(original_home / '.rustup')),
        CARGO_BUILD_JOBS='1', CARGO_INCREMENTAL='0', KHOR_BUILD_SOURCE=case['base_commit'],
        KHOR_HOME=str(private / 'home/.khor'), KHOR_RUNTIME_DIR=str(private / 'run'))
    save('binding.json', dict(nonce=NONCE, builder=os.environ['GITHUB_SHA'],
        run=os.environ['GITHUB_RUN_ID'], case=case, probeSourceSHA256=digest(control / 'scripts/runtime-blocking-pool-probe.rs'),
        sourceHelperSHA256=digest(Path(__file__)), onlyMechanismProbe=True, productionPolicyUnchanged=True,
        defaultWorkerCountAndStacks=True, wholeGoalComplete=False))
    # This one declared untracked example does not change any tracked source or lock file.
    example = source / 'crates/acp/examples/runtime_blocking_pool_probe.rs'
    assert not example.exists()
    example.parent.mkdir(exist_ok=True)
    shutil.copyfile(control / 'scripts/runtime-blocking-pool-probe.rs', example)
    assert digest(example) == '5a2f06378989a6fe75f522fec9e6f94e0dec0c2b0c4d0bf1ec91bcd971b1d86d'
    save('declared-extra-input.json', dict(path=str(example.relative_to(source)), bytes=example.stat().st_size,
        sha256=digest(example), noTrackedFileChanged=True))
    command = ['cargo', 'build', '--locked', '-j1', '--release', '-p', 'khor-acp',
        '--example', 'runtime_blocking_pool_probe', '--message-format=json']
    built = step('build', command, 1200, env)
    assert built['exit'] == 0
    rows = [json.loads(line) for line in (reports / 'build.stdout.log').read_text().splitlines()]
    assert rows[-1] == dict(reason='build-finished', success=True)
    artifacts = [r for r in rows if r.get('reason') == 'compiler-artifact' and
        r['target']['name'] == 'runtime_blocking_pool_probe' and r.get('executable')]
    assert len(artifacts) == 1
    artifact = artifacts[0]
    assert artifact['profile']['opt_level'] == '3' and not artifact['profile']['debug_assertions']
    assert not artifact['profile']['test'] and not artifact['features']
    assert artifact['manifest_path'] == str(source / 'crates/acp/Cargo.toml')
    binaries = output / 'bin'
    binaries.mkdir(mode=0o700)
    binary = binaries / 'runtime_blocking_pool_probe'
    shutil.copy2(artifact['executable'], binary)
    binary.chmod(0o500)
    image = dict(artifact=artifact, bytes=binary.stat().st_size, sha256=digest(binary))
    save('physical-image.json', image)
    with zipfile.ZipFile(reports / 'actual-probe-image.zip', 'x', compression=zipfile.ZIP_DEFLATED) as archive:
        archive.write(binary, 'runtime_blocking_pool_probe')
    # Check the actual downloaded Tokio crate against the lock, then retain its pool implementation.
    tokio_lock = re.search(r'name = "tokio"\nversion = "1\.54\.1"\nsource = [^\n]+\nchecksum = "([a-f0-9]+)"',
        (source / 'Cargo.lock').read_text())
    assert tokio_lock and tokio_lock.group(1) == 'b52fd3255258d26fac7264ab5a76b53c13367136dc011d3d6ad4f8ed070396a3'
    crates = list((private / 'cargo/registry/cache').glob('*/tokio-1.54.1.crate'))
    assert len(crates) == 1 and digest(crates[0]) == tokio_lock.group(1)
    with tarfile.open(crates[0]) as archive:
        implementation = archive.extractfile('tokio-1.54.1/src/runtime/blocking/pool.rs').read()
        license_text = archive.extractfile('tokio-1.54.1/LICENSE').read()
    (reports / 'tokio-blocking-pool.rs').open('xb').write(implementation)
    (reports / 'tokio-LICENSE').open('xb').write(license_text)
    tokio_artifacts = [r for r in rows if r.get('reason') == 'compiler-artifact' and r['target']['name'] == 'tokio']
    assert tokio_artifacts
    save('tokio-source.json', dict(version='1.54.1', crateSHA256=digest(crates[0]),
        poolImplementationSHA256=hashlib.sha256(implementation).hexdigest(), artifacts=tokio_artifacts,
        packageMatchesActualSourceLock=True, noKhorNodeCallerAttributionClaimed=True))
    measurements = {}
    receipts = {}
    for mode in ['original_default', 'keep_alive_1s']:
        assert digest(binary) == image['sha256']
        receipt = step(mode, [str(binary), mode], 75, env)
        assert receipt['exit'] == 0
        measured = [json.loads(line) for line in (reports / (mode + '.stdout.log')).read_text().splitlines()]
        assert len(measured) == 16
        assert [r['phase'] for r in measured] == ['created'] + ['baseline']*3 + ['burst_completed'] + ['steady']*10 + ['shutdown']
        assert [r['completedJobs'] for r in measured] == [0, 1, 2, 3, 7] + list(range(8, 18)) + [17]
        assert all(r['mode'] == mode and r['pid'] == receipt['pid'] and r['birth'] == receipt['birth'] for r in measured)
        assert all(r['namedThreads'] == len(r['threadRows']) and r['defaultWorkerCountAndThreadStack'] for r in measured)
        assert measured[-1]['namedThreads'] == 0
        assert all(r['declaredKeepAliveMilliseconds'] == (1000 if mode == 'keep_alive_1s' else None) for r in measured)
        assert measured[-2]['elapsedMilliseconds'] - measured[4]['elapsedMilliseconds'] >= 18000
        measurements[mode], receipts[mode] = measured, receipt
    source_after = source_view('after')
    assert source_after['files'] == source_before['files'] and digest(example) == digest(control / 'scripts/runtime-blocking-pool-probe.rs')
    status = subprocess.check_output(['git', '-C', str(checkout), 'status', '--porcelain', '--untracked-files=all'], text=True)
    assert status.splitlines() == ['?? source/crates/acp/examples/runtime_blocking_pool_probe.rs'], status
    summary = {}
    for mode, measured in measurements.items():
        base = [r['namedThreads'] for r in measured if r['phase'] == 'baseline']
        last = [r['namedThreads'] for r in measured if r['phase'] == 'steady'][-4:]
        summary[mode] = dict(baselineRange=[min(base), max(base)], lateSteadyRange=[min(last), max(last)],
            completedJobs=17, allOwnedThreadsExited=True)
    observed = (summary['original_default']['lateSteadyRange'][0] > summary['original_default']['baselineRange'][1]
        and summary['keep_alive_1s']['lateSteadyRange'][1] <= summary['keep_alive_1s']['baselineRange'][1])
    save('result.json', dict(exit=0, nonce=NONCE, builder=os.environ['GITHUB_SHA'], run=os.environ['GITHUB_RUN_ID'],
        source=case['base_commit'], tree=case['tree'], actualProbeImage=image, variants=summary,
        defaultPeriodicWorkRetainsMoreIdleThreadsMechanismObserved=observed,
        bothActualProcessesCompletedAll17JobsAndRetired=True,
        hypothesisOutcomeDoesNotDetermineExperimentExecutionSuccess=True,
        onlyTokioMechanismNotKhorNodeCallerResourceOrWholeGoalQualification=True,
        productionPolicyUnchanged=True, wholeGoalComplete=False))
except BaseException:
    save('failure.json', dict(exit=1, traceback=traceback.format_exc(), wholeGoalComplete=False))
    raise
