"""Sample the combined T1 budget; root guards stop runners on stale/over-budget data.

This is a sampled soft budget, not an NFS filesystem quota. The meter runs as
the directory owner because this export root-squashes and has no POSIX ACLs.
"""
import hashlib
from concurrent.futures import FIRST_COMPLETED, ThreadPoolExecutor, wait
from collections import deque
from contextlib import contextmanager
import fcntl
import json
import os
import re
from pathlib import Path
import signal
import shutil
import stat
import subprocess
import sys
import time

POLICY = Path('/etc/khor-build/policy.json')
CONTROL = Path('/var/lib/khor-build/control')
STATUS = Path('/var/lib/khor-build/status')
SERVICE = 'khor-build-runner.service'
SCAN_WORKERS = 4
SCAN_DEPTH = 3
PART_TIMEOUT = 20
MEASURE_TIMEOUT = 240


def remaining(deadline):
    value = deadline - time.monotonic()
    if value <= 0:
        raise TimeoutError('Shared storage scan exceeded its total deadline')
    return value


def scan_plan(roots, deadline=None):
    """Partition at directory boundaries without following symbolic links."""
    pending = [(Path(root), 0) for root in roots]
    frontier, directory_bytes = [], 0
    while pending:
        if deadline is not None:
            remaining(deadline)
        path, depth = pending.pop()
        try:
            metadata = path.lstat()
        except FileNotFoundError:
            if depth == 0:
                raise
            continue
        if not stat.S_ISDIR(metadata.st_mode):
            directory_bytes += metadata.st_blocks * 512
            continue
        if depth >= SCAN_DEPTH:
            frontier.append(path)
            continue
        try:
            with os.scandir(path) as entries:
                children = [Path(entry.path) for entry in entries]
        except PermissionError:
            frontier.append(path)
            continue
        directory_bytes += metadata.st_blocks * 512
        pending.extend((child, depth + 1) for child in children)
    return frontier, directory_bytes


def scan_part(path, root, deadline):
    result = subprocess.run(['/usr/bin/du', '-sk', '--', str(path)], capture_output=True,
                            text=True, timeout=min(PART_TIMEOUT, remaining(deadline)), env=dict(os.environ, LC_ALL='C'))
    if result.returncode not in (0, 1):
        raise RuntimeError('Storage traversal failed')
    private, missing = [], []
    for line in result.stderr.splitlines():
        match = re.fullmatch(r"/usr/bin/du: cannot read directory '(.*)': Permission denied", line)
        vanished = re.fullmatch(r"/usr/bin/du: cannot (?:access|read directory) '(.*)': No such file or directory", line)
        if not match and not vanished:
            raise RuntimeError('Incomplete storage traversal: ' + line)
        child = Path((match or vanished).group(1))
        if '..' in child.parts or not str(child).startswith(str(root) + '/'):
            raise PermissionError('Unexpected storage traversal path')
        if child != path and not str(child).startswith(str(path) + '/'):
            raise PermissionError('Storage diagnostic escaped the scanned subtree')
        (private if match else missing).append(str(child))
    if result.returncode and not private and not missing:
        raise RuntimeError('Incomplete storage traversal without a recognized cause')
    if not result.stdout.strip() and str(path) in missing:
        return 0, private
    total = re.fullmatch(r'(\d+)\s+' + re.escape(str(path)) + r'\n?', result.stdout)
    if total is None:
        raise RuntimeError('Invalid storage allocation total')
    return int(total.group(1)) * 1024, private


def scan(policy):
    if os.getuid() not in (1110, 49920):
        raise PermissionError('Storage traversal must use the directory owner or worker')
    request = json.load(sys.stdin)
    root = Path(policy['storage_root'])
    roots = [Path(path) for path in request['roots']]
    if not roots or any(path != root and (not str(path).startswith(str(root) + '/') or '..' in path.parts)
                        for path in roots):
        raise PermissionError('Invalid storage scan root')
    deadline = time.monotonic() + min(float(request['timeout']), MEASURE_TIMEOUT)
    frontier, used = scan_plan(roots, deadline)
    private = []
    pending, running = deque(frontier), {}
    with ThreadPoolExecutor(max_workers=SCAN_WORKERS) as pool:
        while pending or running:
            while pending and len(running) < SCAN_WORKERS:
                path = pending.popleft()
                running[pool.submit(scan_part, path, root, deadline)] = path
            done, _ = wait(running, timeout=remaining(deadline), return_when=FIRST_COMPLETED)
            if not done:
                raise TimeoutError('Shared storage scan exceeded its total deadline')
            for future in done:
                path = running.pop(future)
                try:
                    allocated, denied = future.result()
                except subprocess.TimeoutExpired:
                    # A large Rust target must not monopolize one serial walk.
                    # Discard its incomplete subtotal and count smaller parts.
                    children, allocated = scan_plan([path], deadline)
                    if children == [path]:
                        raise RuntimeError('Cannot subdivide the stalled storage scan')
                    pending.extend(children)
                    denied = []
                used += allocated
                private.extend(denied)
    remaining(deadline)
    print(json.dumps({'used_bytes': used, 'private': private}), flush=True)


def as_user(user, action, payload, deadline):
    command = ['/usr/sbin/runuser', '-u', user, '--', '/usr/bin/python3', '-I', '-S',
               str(Path(__file__).resolve()), action]
    process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                               stderr=subprocess.PIPE, start_new_session=True)
    try:
        output, error = process.communicate(json.dumps(payload).encode(), timeout=remaining(deadline))
    except (subprocess.TimeoutExpired, TimeoutError):
        # runuser is a parent of both the scanner and its du children.
        # Killing only that parent leaves overlapping NFS scans behind.
        try:
            os.killpg(process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        try:
            process.communicate(timeout=5)
        except subprocess.TimeoutExpired:
            process.stdout.close()
            process.stderr.close()
        raise TimeoutError('Shared storage scan exceeded its total deadline') from None
    if process.returncode:
        raise RuntimeError('Storage ' + action + ' failed: ' + error.decode(errors='replace')[-2000:])
    return output


def measure(policy):
    if os.getuid() != 0:
        raise PermissionError('Root must select the build UID for private-cache traversal')
    root = Path(policy['storage_root'])
    import pwd
    operator = pwd.getpwuid(1110).pw_name
    deadline = time.monotonic() + MEASURE_TIMEOUT
    owned = json.loads(as_user(operator, 'scan', {'roots': [str(root)], 'timeout': remaining(deadline)}, deadline))
    used, private = owned['used_bytes'], owned['private']
    # Rustup deliberately makes its home private (0700), regardless of umask.
    # Count these subtrees as the worker without exposing them to the operator.
    # Directory blocks/hardlinks crossing scan boundaries count conservatively.
    if private:
        for path in private:
            if not str(path).startswith(str(root) + '/') or '..' in Path(path).parts:
                raise PermissionError('Unexpected private storage traversal path')
        worker = json.loads(as_user('khor-build', 'scan', {'roots': private, 'timeout': remaining(deadline)}, deadline))
        if worker['private']:
            raise PermissionError('Worker could not count all private storage')
        used += worker['used_bytes']
    status = {'time': time.time(), 'used_bytes': used, 'free_bytes': shutil.disk_usage('/nfs/t1').free,
              'budget_bytes': policy['shared_soft_budget_bytes'], 'enforcement': 'sampled shared soft budget'}
    as_user(operator, 'write', status, deadline)
    print(json.dumps(status), flush=True)


def write(policy):
    if os.getuid() != 1110:
        raise PermissionError('Only the NFS directory owner may publish a measurement')
    root = Path(policy['storage_root'])
    status = json.load(sys.stdin)
    directory = root / 'monitor'
    directory.mkdir(mode=0o2750, exist_ok=True)
    os.chown(directory, -1, 49920)
    directory.chmod(0o2750)
    temporary = directory / 'storage.new'
    temporary.write_text(json.dumps(status))
    os.chown(temporary, -1, 49920)
    temporary.chmod(0o640)
    temporary.replace(directory / 'storage.json')


def snapshot(policy):
    result = subprocess.run(['/usr/sbin/runuser', '-u', 'khor-build', '--', '/bin/cat',
                             policy['storage_root'] + '/monitor/storage.json'], capture_output=True, timeout=10)
    if result.returncode:
        raise RuntimeError('Storage report unreadable: ' + result.stderr.decode().strip())
    data = json.loads(result.stdout)
    if not 0 <= time.time()-data['time'] <= 300:
        raise RuntimeError('Shared storage meter is stale')
    if data['budget_bytes'] != policy['shared_soft_budget_bytes']:
        raise RuntimeError('Shared storage budget differs from installed policy')
    if not 0 <= data['used_bytes'] <= policy['shared_soft_budget_bytes']:
        raise RuntimeError('Combined T1 build budget exceeded')
    if data['free_bytes'] < 64 * 1024**3:
        raise RuntimeError('T1 filesystem has less than 64 GiB free')
    if shutil.disk_usage('/opt/khor-build').free < 4 * 1024**3:
        raise RuntimeError('Root infrastructure reserve is below 4 GiB')
    return data


@contextmanager
def runner_control():
    CONTROL.mkdir(mode=0o700, parents=True, exist_ok=True)
    with (CONTROL / 'storage-control.lock').open('a') as lock:
        os.chmod(lock.name, 0o600)
        fcntl.flock(lock, fcntl.LOCK_EX)
        yield CONTROL / 'storage-paused'


def clear_storage_pause():
    with runner_control() as marker:
        marker.unlink(missing_ok=True)


def stop_runner():
    # Serialize an explicit owner stop against the guard's automatic recovery.
    with runner_control() as marker:
        marker.unlink(missing_ok=True)
        subprocess.run(['/bin/systemctl', 'stop', SERVICE], check=True, timeout=75)


def start_runner():
    with runner_control() as marker:
        marker.unlink(missing_ok=True)
        subprocess.run(['/bin/systemctl', 'reset-failed', SERVICE], check=True)
        subprocess.run(['/bin/systemctl', 'enable', '--now', SERVICE], check=True)


def pause_runner():
    with runner_control() as marker:
        state = subprocess.check_output(['/bin/systemctl', 'show', SERVICE, '-p', 'ActiveState', '--value'], text=True).strip()
        if state in ('active', 'activating', 'reloading'):
            marker.write_text(json.dumps({'time': time.time()}))
            marker.chmod(0o600)
            subprocess.run(['/bin/systemctl', 'stop', SERVICE], check=True, timeout=75)


def resume_runner():
    with runner_control() as marker:
        if not marker.exists():
            return
        if subprocess.run(['/bin/systemctl', 'is-enabled', '--quiet', SERVICE]).returncode == 0:
            subprocess.run(['/bin/systemctl', 'start', SERVICE], check=True, timeout=75)
        marker.unlink()


def watch(policy):
    if os.geteuid() != 0:
        raise PermissionError('Storage guard must be root controlled')
    directory = STATUS
    directory.mkdir(mode=0o755, exist_ok=True)
    while True:
        report = {'time': time.time(), 'policy_sha256': hashlib.sha256(POLICY.read_bytes()).hexdigest()}
        try:
            report['storage'] = snapshot(policy)
            report['ready'] = True
        except Exception as error:
            report.update(ready=False, error=str(error))
            pause_runner()
        report['time'] = time.time()
        temporary = directory / 'storage.new'
        temporary.write_text(json.dumps(report))
        temporary.chmod(0o644)
        temporary.replace(directory / 'storage.json')
        if report['ready']:
            try:
                resume_runner()
            except Exception as error:
                print('Storage recovery could not restart the paused runner: ' + str(error), flush=True)
        time.sleep(10)


def install(host, operator_uid):
    # Deployments retain their explicit stopped/unregistered state.
    clear_storage_pause()
    unit = '''[Unit]
Description=Khor shared storage admission guard
After=remote-fs.target
StartLimitIntervalSec=0
[Service]
ExecStart=/usr/bin/python3 -I -S /opt/khor-build/current/storage_linux.py watch
Restart=always
RestartSec=5
Nice=19
CPUQuota=10%
MemoryLimit=64M
[Install]
WantedBy=multi-user.target
'''
    Path('/etc/systemd/system/khor-build-storage-guard.service').write_text(unit)
    if host == 'turing':
        import pwd
        user = pwd.getpwuid(operator_uid).pw_name
        Path('/etc/systemd/system/khor-build-storage-meter.service').write_text('''[Unit]
Description=Measure combined Khor T1 usage once across the cluster
After=remote-fs.target
[Service]
Type=oneshot
ExecStart=/usr/bin/python3 -I -S /opt/khor-build/current/storage_linux.py measure
Nice=19
IOSchedulingClass=idle
CPUQuota=25%
MemoryLimit=128M
TimeoutStartSec=270
'''.format(user=user))
        Path('/etc/systemd/system/khor-build-storage-meter.timer').write_text('''[Unit]
Description=Refresh combined Khor T1 usage
[Timer]
OnBootSec=5
OnUnitInactiveSec=30
AccuracySec=5
[Install]
WantedBy=timers.target
''')
    subprocess.run(['/bin/systemctl', 'daemon-reload'], check=True)
    if host == 'turing':
        subprocess.run(['/bin/systemctl', 'enable', '--now', 'khor-build-storage-meter.timer'], check=True)
        subprocess.run(['/bin/systemctl', 'restart', '--no-block', 'khor-build-storage-meter.service'], check=True)
    subprocess.run(['/bin/systemctl', 'enable', '--now', 'khor-build-storage-guard.service'], check=True)
    subprocess.run(['/bin/systemctl', 'restart', 'khor-build-storage-guard.service'], check=True)


if __name__ == '__main__':
    policy = json.loads(POLICY.read_text())
    {'measure': measure, 'scan': scan, 'write': write, 'watch': watch}[sys.argv[1]](policy)
