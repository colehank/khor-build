"""Check only the actual iOS dependency; do not build or run an application."""
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys

source, report = map(lambda s: Path(s).resolve(strict=True), sys.argv[1:])
package = Path(os.environ['SOURCE_PACKAGE']).resolve(strict=True)
builder = Path(os.environ['HOSTED_BUILDER_ROOT']).resolve(strict=True)
assert platform.system() == 'Darwin' and os.environ['RUNNER_ENVIRONMENT'] == 'github-hosted'
assert os.environ['RUNNER_OS'] == 'macOS' and os.environ['CARGO_BUILD_JOBS'] == '1'
assert Path.home().resolve() == builder / 'home'
assert Path(os.environ['XDG_RUNTIME_DIR']).resolve() == builder / 'run'
assert Path(os.environ['TMPDIR']).resolve() == builder / 'tmp'
assert 'RUST_MIN_STACK' not in os.environ and 'TOKIO_WORKER_THREADS' not in os.environ
memory = int(subprocess.check_output(['sysctl', '-n', 'hw.memsize'], text=True).strip())
assert memory >= 7 * 1024 ** 3 and shutil.disk_usage(builder).free >= 20 * 1024 ** 3


def state(phase):
    subprocess.run([sys.executable, str(package / 'portable-source-state.py'), str(source),
                    str(package / 'source.json'), str(report / ('ios-tools-source-' + phase + '.json')),
                    '--require-unchanged'], check=True)


state('before')
receipt = report / 'upstream-idevice-tools.json'
exit_code = 1
try:
    with (report / 'idevice-tools.log').open('wb') as log:
        result = subprocess.run([sys.executable, str(package / 'install-idevice-tools.py'),
            str(builder / 'ios-tools'), str(receipt)], cwd=source, stdout=log,
            stderr=subprocess.STDOUT, timeout=900)
    assert result.returncode == 0, 'Inspect idevice-tools.log and its real dependency receipt'
    installed = json.loads(receipt.read_text())
    assert installed['exit'] == 0 and installed['makeJobs'] == 1
    exit_code = 0
finally:
    state('after')
    (report / 'ios-tools-check.json').write_text(json.dumps(dict(exit=exit_code,
        runId=os.environ['GITHUB_RUN_ID'], attempt=os.environ['GITHUB_RUN_ATTEMPT'],
        source=json.loads((package / 'source.json').read_text()),
        installerSHA256=hashlib.sha256((package / 'install-idevice-tools.py').read_bytes()).hexdigest(),
        memoryBytes=memory, prerequisiteLimitSeconds=900,
        noProductBuildOrSimulatorOrLifecycleQualification=True, wholeGoalComplete=False), indent=2) + '\n')
assert exit_code == 0
(report / 'result.txt').write_text('iOS dependency check passed; simulator lifecycle was not exercised.\n')
