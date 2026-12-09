"""Run the exact portable queue and its tests; no Node or product qualification."""
from pathlib import Path
import ctypes
from ctypes import wintypes
import datetime
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

if os.name != 'nt':
    raise SystemExit('This standalone mechanism runs only on the Windows CI runner')
root = Path(__file__).resolve().parents[1]
fixture = root / 'fixtures/runtime-storage-worker-queue'
proof = json.loads((fixture / 'source-proof.json').read_text())
sha = lambda path: hashlib.sha256(Path(path).read_bytes()).hexdigest()
for name, digest in proof['standaloneSourceSHA256'].items():
    assert sha(fixture / name) == digest
tracked = subprocess.check_output(['git', 'ls-tree', '-rz', 'HEAD'], cwd=root).split(b'\0')
paths = [row.split(b'\t', 1)[1].decode() for row in tracked if row]
assert len(paths) == 59
before = {name: sha(root / name) for name in paths}
head = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=root, text=True).strip()
output = root / 'evidence/storage-worker-queue'
output.mkdir(parents=True)
rustc = Path(subprocess.check_output(['rustup', 'which', 'rustc'], text=True).strip())
compiler = subprocess.check_output([str(rustc), '-vV'], text=True)
assert 'host: x86_64-pc-windows-msvc' in compiler
(output / 'rustc.txt').write_text(compiler)
vswhere = Path(os.environ['ProgramFiles(x86)']) / 'Microsoft Visual Studio/Installer/vswhere.exe'
installation = subprocess.check_output([str(vswhere), '-latest', '-products', '*', '-requires',
    'Microsoft.VisualStudio.Component.VC.Tools.x86.x64', '-property', 'installationPath'], text=True).strip()
batch = Path(installation) / 'VC/Auxiliary/Build/vcvars64.bat'
assert batch.is_file()
# Do not log the inherited environment; only import the compiler search paths.
command_line = '"' + str(Path(os.environ['SystemRoot']) / 'System32/cmd.exe') + '" /d /s /c ""' + str(batch) + '" >nul && set"'
settings = subprocess.check_output(command_line, text=True, errors='replace')
native_env = dict(os.environ)
for line in settings.splitlines():
    key, separator, value = line.partition('=')
    if separator and key.upper() in ['PATH', 'INCLUDE', 'LIB', 'LIBPATH']:
        native_env[key.upper()] = value
assert shutil.which('link.exe', path=native_env['PATH'])
get_times = ctypes.WinDLL('kernel32', use_last_error=True).GetProcessTimes
get_times.argtypes = [wintypes.HANDLE] + [ctypes.POINTER(wintypes.FILETIME)] * 4
get_times.restype = wintypes.BOOL


def birth(child):
    values = [wintypes.FILETIME() for _ in range(4)]
    assert get_times(wintypes.HANDLE(int(child._handle)), *(ctypes.byref(v) for v in values))
    return (values[0].dwHighDateTime << 32) | values[0].dwLowDateTime


def run(command, label, environment, cwd, limit):
    began = time.monotonic()
    with (output / (label + '.stdout.log')).open('xb') as stdout, (output / (label + '.stderr.log')).open('xb') as stderr:
        child = subprocess.Popen(command, cwd=cwd, env=environment, stdin=subprocess.DEVNULL,
                                 stdout=stdout, stderr=stderr)
        started = birth(child)
        try:
            code = child.wait(timeout=limit)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait(timeout=5)
            raise
        assert birth(child) == started
    return dict(command=command, pid=child.pid, creationFileTime=started, exit=code,
        elapsedSeconds=time.monotonic() - began, originalLimitSeconds=limit,
        defaultThreadStacks=all(k not in environment for k in ['RUST_MIN_STACK', 'RUST_BACKTRACE', 'TOKIO_WORKER_THREADS']))


results = {}
with tempfile.TemporaryDirectory(prefix='khor-storage-queue-', dir=os.environ['RUNNER_TEMP']) as temporary:
    private = Path(temporary)
    for label in ['before', 'after']:
        home = private / label
        home.mkdir()
        environment = dict(native_env, HOME=str(home), USERPROFILE=str(home),
            TMP=str(home), TEMP=str(home), TMPDIR=str(home))
        for key in ['RUST_MIN_STACK', 'RUST_BACKTRACE', 'TOKIO_WORKER_THREADS']:
            environment.pop(key, None)
        executable = output / (label + '.exe')
        command = [str(rustc), '--edition=2024', '--test', '-C', 'opt-level=3',
            '-C', 'codegen-units=1', '-C', 'lto=thin', str(fixture / (label + '.rs')), '-o', str(executable)]
        build = run(command, label + '-build', environment, home, 300)
        assert build['exit'] == 0
        image_sha = sha(executable)
        tests = run([str(executable), '--show-output', '--test-threads=1'],
                    label + '-tests', environment, home, 60)
        assert sha(executable) == image_sha
        log = (output / (label + '-tests.stdout.log')).read_text(errors='replace')
        rows = re.findall(r'^test (tests::\S+) \.\.\. (ok|FAILED)$', log, re.M)
        assert len(rows) == len(set(name for name, _ in rows)) == 5
        assert {name for name, _ in rows} == set(proof['expectedTests'])
        results[label] = dict(build=build, tests=tests, executed=rows,
            executableSHA256=image_sha, executableBytes=executable.stat().st_size,
            failedMessagePresent='completed burst workers stayed alive during light periodic work' in log)
after = {name: sha(root / name) for name in paths}
assert before == after
failed = [name for name, status in results['before']['executed'] if status == 'FAILED']
ready = (results['before']['tests']['exit'] == 101
    and failed == ['tests::' + proof['regressionTest']]
    and results['before']['failedMessagePresent']
    and results['after']['tests']['exit'] == 0
    and all(status == 'ok' for _, status in results['after']['executed']))
receipt = dict(ready=ready, controlHead=head, runId=os.environ['GITHUB_RUN_ID'],
    sourceProof=proof, sourceBefore=before, sourceAfter=after, results=results,
    noCargoOrProductNodeBuild=True, noNodeWorkloadOrInstalledState=True,
    scope='exact portable WorkerQueue code and five queue tests on Windows only',
    fullNodeLanesLinuxResourceAndAllOtherOriginalGatesStillRequired=True,
    wholeGoalComplete=False, utc=datetime.datetime.now(datetime.timezone.utc).isoformat())
for name in ['before.rs', 'after.rs', 'source-proof.json']:
    shutil.copyfile(fixture / name, output / name)
shutil.copyfile(Path(__file__), output / 'controller.py')
with (output / 'results.json').open('x') as stream:
    json.dump(receipt, stream, indent=2)
    stream.write('\n')
print(json.dumps(dict(ready=ready, baselineExit=results['before']['tests']['exit'],
    candidateExit=results['after']['tests']['exit'], fullNodeAndResourceQualified=False)))
raise SystemExit(0 if ready else 1)
