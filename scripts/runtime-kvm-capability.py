"""Check real hosted KVM execution in a private 2 MiB guest."""
from pathlib import Path
import datetime
import grp
import hashlib
import json
import os
import platform
import pwd
import shutil
import signal
import subprocess
import sys
import time
import traceback

output, head, run_id, nonce, image_version = sys.argv[1:]
root = Path(output).resolve()
root.mkdir(mode=0o700)
source = Path(__file__).with_suffix('.c')
def save(name, value):
    with (root / name).open('x') as stream:
        json.dump(value, stream, indent=2)
def digest(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()
env = dict(os.environ)
for key in list(env):
    if key.startswith('KHOR_') or key.endswith('_TOKEN') or key.endswith('_API_KEY') or key in [
        'SSH_AUTH_SOCK', 'PYTHONPATH', 'PYTHONHOME', 'RUST_MIN_STACK', 'TOKIO_WORKER_THREADS']:
        env.pop(key)
for part, variable in [('home', 'HOME'), ('run', 'XDG_RUNTIME_DIR'), ('tmp', 'TMPDIR')]:
    path = root / 'private' / part
    path.mkdir(mode=0o700, parents=True)
    env[variable] = str(path)

def step(label, command, seconds):
    started = time.monotonic()
    with (root / (label + '.stdout.log')).open('xb') as out, (root / (label + '.stderr.log')).open('xb') as err:
        child = subprocess.Popen(command, env=env, stdin=subprocess.DEVNULL, stdout=out, stderr=err, start_new_session=True)
        birth = Path('/proc', str(child.pid), 'stat').read_text().rsplit(')', 1)[1].split()[19]
        try:
            code = child.wait(timeout=seconds)
        except subprocess.TimeoutExpired:
            os.killpg(child.pid, signal.SIGKILL)
            child.wait(timeout=10)
            save(label + '-timeout.json', dict(pid=child.pid, birth=birth, seconds=seconds))
            raise
    value = dict(command=command, exit=code, pid=child.pid, birth=birth,
        elapsedSeconds=time.monotonic() - started, timeoutSeconds=seconds)
    save(label + '-receipt.json', value)
    return code, (root / (label + '.stdout.log')).read_text()

try:
    assert platform.machine() == 'x86_64'
    assert subprocess.check_output(['git', '-C', str(source.parent.parent), 'rev-parse', 'HEAD'], text=True).strip() == head
    memory = int(next(line.split()[1] for line in Path('/proc/meminfo').read_text().splitlines() if line.startswith('MemAvailable:'))) * 1024
    device = Path('/dev/kvm')
    save('admission.json', dict(head=head, run=int(run_id), nonce=nonce, imageVersion=image_version,
        kernel=platform.platform(), machine=platform.machine(), uid=os.getuid(), groups=os.getgroups(),
        diskFree=shutil.disk_usage(root).free, memoryAvailable=memory,
        kvmExists=device.exists(), directRead=os.access(device, os.R_OK), directWrite=os.access(device, os.W_OK),
        workerSHA256=digest(Path(__file__)), cSourceSHA256=digest(source),
        noHostPermissionGroupOrPackageChanges=True, onlyPrivateEnvironmentCapabilityNotKhorQualification=True))
    assert device.exists()
    code, version = step('compiler-version', ['cc', '--version'], 10)
    assert code == 0
    program = root / 'kvm-probe'
    code, _ = step('compile', ['cc', '-std=c11', '-O2', '-Wall', '-Wextra', '-Werror', str(source), '-o', str(program)], 60)
    assert code == 0
    save('probe-image.json', dict(sha256=digest(program), bytes=program.stat().st_size, compiler=version))
    command = [str(program)]
    if not (os.access(device, os.R_OK) and os.access(device, os.W_OK)):
        group = grp.getgrgid(device.stat().st_gid).gr_name
        user = pwd.getpwuid(os.getuid()).pw_name
        code, _ = step('sudo-root-policy', ['sudo', '-n', '--', 'true'], 10)
        assert code == 0
        helper = '/usr/sbin/runuser'
        assert Path(helper).is_file()
        command = ['sudo', '-n', '--', helper, '-u', user, '-g', group, '--', 'env',
            'HOME=' + env['HOME'], 'XDG_RUNTIME_DIR=' + env['XDG_RUNTIME_DIR'], 'TMPDIR=' + env['TMPDIR'], str(program)]
    code, log = step('guest', command, 10)
    assert code == 0
    guest = json.loads(log)
    assert guest['uid'] == guest['effectiveUid'] == os.getuid()
    assert guest['kvmApiVersion'] == 12 and guest['guestBytes'] == 2 * 2**20
    assert guest['guestOutputObserved'] and guest['guestHaltObserved'] and guest['privateVmAndVcpuClosed']
    assert digest(program) == json.loads((root / 'probe-image.json').read_text())['sha256']
    save('result.json', dict(exit=0, head=head, run=int(run_id), nonce=nonce, guest=guest,
        actualKvmGuestInstructionsExecutedAndExited=True, noPersistentVmOrHostConfigurationChanges=True,
        noKhorPayloadBuildExecutionOrOperatingSystemRebootOrResourceQualification=True,
        wholeGoalComplete=False, localUtc=datetime.datetime.now(datetime.timezone.utc).isoformat()))
except BaseException:
    save('failure.json', dict(exit=1, traceback=traceback.format_exc(), wholeGoalComplete=False))
    raise
