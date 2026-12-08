"""Exercise cross-step checkpoint IPC using the same original shell and real exits."""
import ast
import hashlib
import json
import os
from pathlib import Path
import shlex
import signal
import subprocess
import sys
import tempfile

from hosted_checkpoints import read

scripts = Path(__file__).resolve().parent
shell = (scripts / 'development.sh').read_text()
for phase in ('bootstrap', 'frontend'):
    added = '    python3 "$SOURCE_PACKAGE/fast-checkpoint.py" "$REPORT_DIR" "$$" ' + phase + '\n'
    assert shell.count(added) == 1
    shell = shell.replace(added, '', 1)
assert hashlib.sha256(shell.encode()).hexdigest() == '2f07624c042918768534c6bac437367df0e1e9a05e37f4ba8f9bf727d0b5bc37'
for name in ['hosted_checkpoints.py', 'hosted-task-supervise.py', 'hosted-task-checkpoint.py',
             'fast-checkpoint.py', 'fast-checkpoint-check.py']:
    ast.parse((scripts / name).read_text(), filename=name)
workflow = (scripts.parent / '.github/workflows/development.yml').read_text()
job = workflow.split('  development:\n', 1)[1].split('\n  windows-frontend:', 1)[0]
assert job.count('timeout-minutes: 240') == 1 and 'runs-on: macos-26-intel' in job
assert "CARGO_BUILD_JOBS: '1'" in job and 'cancel-in-progress: false' in job
for phase in ('bootstrap', 'frontend'):
    assert job.index('name: dev-fast-' + phase + '-checkpoint') < job.index('resume ' + phase)
assert job.index('resume bootstrap') < job.index('wait frontend') < job.index('name: dev-fast-frontend-checkpoint')
assert job.index('resume frontend') < job.index('wait terminal') < job.index('name: dev-evidence')
assert job.count('hosted-task-supervise.py') == 1
environment = dict(os.environ, FAST_RUNTIME_CHECKPOINTS='1',
    GITHUB_RUN_ID=os.environ.get('GITHUB_RUN_ID', 'fast-checkpoint-controls'),
    GITHUB_RUN_ATTEMPT=os.environ.get('GITHUB_RUN_ATTEMPT', '1'))


def check(report, operation, phase, success=True):
    r = subprocess.run([sys.executable, '-B', str(scripts / 'hosted-task-checkpoint.py'),
        str(report), operation, phase], env=environment, text=True, capture_output=True, timeout=20)
    assert (r.returncode == 0) == success, (operation, phase, r.stdout, r.stderr)


with tempfile.TemporaryDirectory(prefix='fast-checkpoint-controls-') as temporary:
    root = Path(temporary)
    fake = root / 'original-shell.sh'
    command = shlex.quote(sys.executable) + ' -B ' + shlex.quote(str(scripts / 'fast-checkpoint.py'))
    fake.write_text('#!/bin/bash\nset -euo pipefail\n' + command + ' "$1" "$$" bootstrap\n' +
        command + ' "$1" "$$" frontend\n')
    for label, argv in [('success', ['/bin/bash', str(fake)]),
                         ('failure', [sys.executable, '-c', 'raise SystemExit(17)'])]:
        report = root / label
        report.mkdir(mode=0o700)
        (report / 'source.json').write_text(json.dumps(dict(schema=1, isolatedControlFixture=True)))
        (report / 'fast-source-before.json').write_text('{}\n')
        if label == 'success':
            argv = [*argv, str(report)]
        with (root / (label + '.log')).open('wb') as log:
            process = subprocess.Popen([sys.executable, '-B', str(scripts / 'hosted-task-supervise.py'),
                str(report), *argv], env=environment, stdout=log, stderr=subprocess.STDOUT,
                stdin=subprocess.DEVNULL, start_new_session=True)
            try:
                if label == 'success':
                    check(report, 'wait', 'bootstrap')
                    bootstrap = read(report / 'fast-bootstrap-checkpoint.json')
                    check(report, 'resume', 'bootstrap')
                    check(report, 'wait', 'frontend')
                    frontend = read(report / 'fast-frontend-checkpoint.json')
                    child = read(report / 'fast-control-child.json')
                    assert bootstrap['originalControlPid'] == frontend['originalControlPid'] == child['pid']
                    assert bootstrap['originalControlStart'] == frontend['originalControlStart'] == child['start']
                    for phase, receipt in [('bootstrap', bootstrap), ('frontend', frontend)]:
                        stage = receipt['originalResultsSoFar'][phase]
                        assert stage['exit'] == 0 and stage['controlFlowReached']
                        assert stage['resourcesSHA256'] == hashlib.sha256((report / ('fast-' + phase + '-resources.json')).read_bytes()).hexdigest()
                    check(report, 'resume', 'frontend')
                    check(report, 'wait', 'terminal')
                    assert process.wait(timeout=10) == 0
                else:
                    check(report, 'wait', 'terminal', success=False)
                    assert process.wait(timeout=10) == 1
                    assert read(report / 'fast-control-terminal.json')['exit'] == 17
                    assert not (report / 'fast-bootstrap-checkpoint.json').exists()
            finally:
                if process.poll() is None:
                    assert os.getpgid(process.pid) == process.pid
                    os.killpg(process.pid, signal.SIGTERM)
                    process.wait(timeout=10)
print(json.dumps(dict(originalFastShellRestoredByRemovingOnlyTwoInsertions=True,
    actualSameShellBootstrapAndFrontendCheckpointsPassed=True,
    actualOriginalChildFailure17RetainedAndPropagated=True,
    original240MinuteJobAllFastCommandsAndDefaultStacksKept=True,
    noProductBuildOrBrowserCheckRun=True, wholeGoalComplete=False)))
