"""Sample the combined T1 budget; root guards stop runners on stale/over-budget data.

This is a sampled soft budget, not an NFS filesystem quota. The meter runs as
the directory owner because this export root-squashes and has no POSIX ACLs.
"""
import hashlib
import json
import os
import re
from pathlib import Path
import shutil
import subprocess
import sys
import time

POLICY = Path('/etc/khor-build/policy.json')


def measure(policy):
    if os.getuid() != 0:
        raise PermissionError('Root must select the build UID for private-cache traversal')
    root = Path(policy['storage_root'])
    import pwd
    operator = pwd.getpwuid(1110).pw_name
    command = ['/usr/sbin/runuser', '-u', operator, '--', '/usr/bin/env', 'LC_ALL=C', '/usr/bin/du', '-sk', str(root)]
    result = subprocess.run(command, capture_output=True, text=True, timeout=80)
    used = int(result.stdout.split()[0]) * 1024
    private = []
    for line in result.stderr.splitlines():
        match = re.fullmatch(r"/usr/bin/du: cannot read directory '(.*)': Permission denied", line)
        if not match:
            raise RuntimeError('Incomplete storage traversal: ' + line)
        path = Path(match.group(1))
        if not str(path).startswith(str(root) + '/') or '..' in path.parts:
            raise PermissionError('Unexpected private storage traversal path')
        private.append(path)
    if result.returncode and not private:
        raise RuntimeError('Owner storage traversal failed')
    # Rustup deliberately makes its home private (0700), regardless of umask.
    # Count these subtrees as the worker without exposing them to the operator.
    # Directory blocks/hardlinks crossing scan boundaries count conservatively.
    for path in private:
        output = subprocess.check_output(['/usr/sbin/runuser', '-u', 'khor-build', '--',
                                          '/usr/bin/du', '-sk', str(path)], text=True, timeout=80)
        used += int(output.split()[0]) * 1024
    status = {'time': time.time(), 'used_bytes': used, 'free_bytes': shutil.disk_usage('/nfs/t1').free,
              'budget_bytes': policy['shared_soft_budget_bytes'], 'enforcement': 'sampled shared soft budget'}
    subprocess.run(['/usr/sbin/runuser', '-u', operator, '--', '/usr/bin/python3', '-I', '-S',
                    str(Path(__file__).resolve()), 'write'], input=json.dumps(status).encode(), check=True)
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


def watch(policy):
    if os.geteuid() != 0:
        raise PermissionError('Storage guard must be root controlled')
    directory = Path('/var/lib/khor-build/status')
    directory.mkdir(mode=0o755, exist_ok=True)
    while True:
        report = {'time': time.time(), 'policy_sha256': hashlib.sha256(POLICY.read_bytes()).hexdigest()}
        try:
            report['storage'] = snapshot(policy)
            report['ready'] = True
        except Exception as error:
            report.update(ready=False, error=str(error))
            subprocess.run(['/bin/systemctl', 'stop', 'khor-build-runner.service'], timeout=75)
        report['time'] = time.time()
        temporary = directory / 'storage.new'
        temporary.write_text(json.dumps(report))
        temporary.chmod(0o644)
        temporary.replace(directory / 'storage.json')
        time.sleep(10)


def install(host, operator_uid):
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
RuntimeMaxSec=90
TimeoutStartSec=300
'''.format(user=user))
        Path('/etc/systemd/system/khor-build-storage-meter.timer').write_text('''[Unit]
Description=Refresh combined Khor T1 usage
[Timer]
OnBootSec=5
OnUnitInactiveSec=60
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
    {'measure': measure, 'write': write, 'watch': watch}[sys.argv[1]](policy)
