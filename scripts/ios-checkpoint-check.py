"""Check actual checkpoint IPC and failure propagation without a product build."""
import ast
import hashlib
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile

from mobile_checkpoints import read

scripts = Path(__file__).resolve().parent
control = (scripts / 'mobile-runtime.py').read_text()
boot_start = "    # Start the dedicated device's OS migration while the original frontend\n"
boot_end = '    # Warm the original generator with the same frontend command used by the SDK\n'
assert control.count(boot_start) == control.count(boot_end) == 1
begin, end = control.index(boot_start), control.index(boot_end)
assert begin < end
boot_preparation = control[begin:end]
assert hashlib.sha256(boot_preparation.encode()).hexdigest() == '906a86185640b80b13a0085189ec451e0b42fd099dd4b131c0a467e961a565df'
control = control[:begin] + control[end:]
prerequisite = '''    run("install-idevice-tools", [sys.executable, str(package / "install-idevice-tools.py"),
                                 str(builder / "ios-tools"), str(report / "upstream-idevice-tools.json")], 900)
    device_tools = json.loads((report / "upstream-idevice-tools.json").read_text())
    assert device_tools["exit"] == 0 and device_tools["makeJobs"] == 1
    environment["PATH"] = device_tools["binDir"] + os.pathsep + environment["PATH"]
'''
for addition in [prerequisite, '        "libimobiledevice": output("idevicesyslog", "--version"),\n']:
    assert control.count(addition) == 1
    control = control.replace(addition, '', 1)
for addition in ['\nfrom mobile_checkpoints import barrier\n',
                 '    barrier(report, identity, results, "bootstrap")\n',
                 '    barrier(report, identity, results, "frontend")\n']:
    assert control.count(addition) == 1
    control = control.replace(addition, '', 1)
assert hashlib.sha256(control.encode()).hexdigest() == 'e9f6e1076b73f1b745b10b1cc745817002f43f1f6257fac75121368942df9e15'
for name in ['mobile_checkpoints.py', 'mobile-runtime.py', 'mobile-runtime-supervise.py',
             'mobile-runtime-checkpoint.py', 'ios-checkpoint-check.py',
             'install-idevice-tools.py', 'ios-tools-check.py']:
    ast.parse((scripts / name).read_text(), filename=name)
workflow = (scripts.parent / '.github/workflows/development.yml').read_text()
job = workflow.split('  development:\n', 1)[1].split('\n  windows-frontend:', 1)[0]
native_arm_runner = "runs-on: ${{ inputs.task == 'mobile-runtime' && 'macos-26' || 'macos-26-intel' }}"
assert job.count(native_arm_runner) == 1
job = job.replace(native_arm_runner, 'runs-on: macos-26-intel', 1)
assert job.count('timeout-minutes: 240') == 1 and 'runs-on: macos-26-intel' in job
assert "CARGO_BUILD_JOBS: '1'" in job
for phase in ('bootstrap', 'frontend'):
    upload = job.index('name: dev-ios-' + phase + '-checkpoint')
    resume = job.index('resume ' + phase)
    assert upload < resume
assert job.index('resume bootstrap') < job.index('wait frontend') < job.index('name: dev-ios-frontend-checkpoint')
assert job.index('resume frontend') < job.index('wait terminal') < job.index('name: dev-evidence')
assert job.count('mobile-runtime-supervise.py') == 1

environment = dict(os.environ, MOBILE_RUNTIME_CHECKPOINTS='1',
    GITHUB_RUN_ID=os.environ.get('GITHUB_RUN_ID', 'checkpoint-control-self-test'),
    GITHUB_RUN_ATTEMPT=os.environ.get('GITHUB_RUN_ATTEMPT', '1'))

def check(report, operation, phase, expected=0):
    value = subprocess.run([sys.executable, '-B', str(scripts / 'mobile-runtime-checkpoint.py'),
        str(report), operation, phase], env=environment, capture_output=True, text=True, timeout=20)
    assert (value.returncode == 0) == (expected == 0), (operation, phase, value.stdout, value.stderr)
    return value


with tempfile.TemporaryDirectory(prefix='ios-checkpoint-controls-') as temporary:
    root = Path(temporary)
    fake = root / 'original-control.py'
    fake.write_text('import sys, json\nfrom pathlib import Path\nsys.path.insert(0, ' + repr(str(scripts)) + ')\n'
        'from mobile_checkpoints import barrier, read\n'
        'report = Path(sys.argv[1])\nidentity = dict(source=read(report / "source.json"))\nresults = {}\n'
        'barrier(report, identity, results, "bootstrap")\n'
        'results["frontend-build"] = dict(exit=0)\n'
        'barrier(report, identity, results, "frontend")\n')
    for label, command in [('success', [sys.executable, '-B', str(fake)]),
                           ('failure', [sys.executable, '-c', 'raise SystemExit(17)'])]:
        report = root / label
        report.mkdir(mode=0o700)
        (report / 'source.json').write_text(json.dumps(dict(schema=1, isolatedControlFixture=True)))
        (report / 'mobile-runtime-source-before.json').write_text('{}\n')
        args = command + ([str(report)] if label == 'success' else [])
        with (root / (label + '.log')).open('wb') as log:
            child = subprocess.Popen([sys.executable, '-B', str(scripts / 'mobile-runtime-supervise.py'),
                str(report), *args], env=environment, stdout=log, stderr=subprocess.STDOUT,
                stdin=subprocess.DEVNULL, start_new_session=True)
            try:
                if label == 'success':
                    check(report, 'wait', 'bootstrap')
                    bootstrap = read(report / 'ios-bootstrap-checkpoint.json')
                    assert bootstrap['originalResultsSoFar'] == {}
                    check(report, 'resume', 'bootstrap')
                    check(report, 'wait', 'frontend')
                    frontend = read(report / 'ios-frontend-checkpoint.json')
                    assert frontend['originalResultsSoFar']['frontend-build']['exit'] == 0
                    assert bootstrap['originalControlPid'] == frontend['originalControlPid']
                    assert bootstrap['originalControlStart'] == frontend['originalControlStart']
                    check(report, 'resume', 'frontend')
                    check(report, 'wait', 'terminal')
                    assert child.wait(timeout=10) == 0
                else:
                    check(report, 'wait', 'terminal', expected=1)
                    assert child.wait(timeout=10) == 1
                    assert read(report / 'ios-control-terminal.json')['exit'] == 17
                    assert not (report / 'ios-bootstrap-checkpoint.json').exists()
            finally:
                if child.poll() is None:
                    assert os.getpgid(child.pid) == child.pid
                    os.killpg(child.pid, signal.SIGTERM)
                    child.wait(timeout=10)
print(json.dumps(dict(originalControlAllBytesRestoredAfterDeclaredToolAndCheckpointInsertions=True,
    actualSameChildBootstrapAndFrontendCheckpointsPassed=True,
    actualOriginalChildFailure17RetainedAndPropagated=True,
    original240MinuteJobAndAllOriginalProductProbeBudgetsKept=True,
    productBuildOrSimulatorNotRun=True, wholeGoalComplete=False)))
