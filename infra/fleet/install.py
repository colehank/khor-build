#!/usr/bin/python3 -S
"""Install a signed Linux fleet release without starting or registering a runner."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import pwd
from network import environment as network_environment, install as install_network

parser = argparse.ArgumentParser()
parser.add_argument('--host', required=True)
parser.add_argument('--release', type=Path, required=True)
args = parser.parse_args()
policy = json.loads((args.release / 'policy.json').read_text())
assert os.geteuid() == 0 and policy['machine'] == args.host
assert policy['cpu_budget'] > 0 and policy['memory_gib'] > 0 and policy['heavy_slots'] == 1
root = Path('/opt/khor-build')
config = Path('/etc/khor-build')
bootstrap = json.loads((config / 'bootstrap.json').read_text())
assert bootstrap['host'] == args.host
operator = pwd.getpwuid(bootstrap['operator_uid']).pw_name
subprocess.run(['/usr/sbin/usermod', '-a', '-G', 'khor-build', operator], check=True)
state = subprocess.run(['/bin/systemctl', 'is-active', 'khor-build-runner.service'], capture_output=True)
if state.returncode == 0:
    raise RuntimeError('Stop the idle runner explicitly before deploying a new policy')
(config / 'policy.json').write_text(json.dumps(policy, indent=2) + '\n')
(config / 'policy.json').chmod(0o644)
current = root / 'current'
temporary = root / 'current.new'
if temporary.is_symlink() or temporary.exists():
    temporary.unlink()
temporary.symlink_to(args.release)
temporary.replace(current)
home = Path('/var/lib/khor-build/home')
for name in ['tmp', 'logs']:
    path = home / name
    path.mkdir(mode=0o700, exist_ok=True)
    os.chown(path, 49920, 49920)
lock = Path('/var/lib/khor-build/runner.lock')
lock.touch(exist_ok=True)
os.chown(lock, 0, 49920)
lock.chmod(0o660)
memory = str(int(policy['memory_gib'] * 1024 ** 3))
cpu = str(int(policy['cpu_budget'] * 100)) + '%'
slice_text = '[Unit]\nDescription=Khor build resource envelope\n[Slice]\nCPUAccounting=yes\nMemoryAccounting=yes\nCPUQuota=' + cpu + '\nMemoryLimit=' + memory + '\nTasksMax=4096\n'
Path('/etc/systemd/system/khor-build.slice').write_text(slice_text)
service = '''[Unit]
Description=Owner-controlled Khor build runner
After=network-online.target remote-fs.target
Wants=network-online.target
StartLimitIntervalSec=300
StartLimitBurst=3

[Service]
Type=simple
User=khor-build
Group=khor-build
Slice=khor-build.slice
WorkingDirectory=/opt/khor-build/runner
EnvironmentFile=/etc/khor-build/runner.env
ExecStart=/usr/bin/flock --exclusive --nonblock /var/lib/khor-build/runner.lock /opt/khor-build/runner/runsvc.sh
Restart=on-failure
RestartSec=15
KillMode=control-group
TimeoutStopSec=60
NoNewPrivileges=yes
CapabilityBoundingSet=
ProtectSystem=strict
ProtectHome=yes
ProtectControlGroups=yes
RestrictSUIDSGID=yes
PrivateTmp=yes
UMask=0007
ReadWritePaths=/opt/khor-build/runner/_diag /var/lib/khor-build/home
ReadWritePaths={nfs_root}
CPUAccounting=yes
MemoryAccounting=yes
CPUQuota={cpu}
MemoryLimit={memory}
TasksMax=4096
OOMPolicy=stop

[Install]
WantedBy=multi-user.target
'''.format(nfs_root='/nfs/t1', cpu=cpu, memory=memory)
Path('/etc/systemd/system/khor-build-runner.service').write_text(service)
work = policy['storage_root'] + '/work/' + args.host
cache = policy['storage_root'] + '/cache/hosts/' + args.host
values = {
    'HOME': str(home), 'USER': 'khor-build', 'LOGNAME': 'khor-build',
    'LANG': 'C.UTF-8', 'PATH': '/opt/khor-build/node/bin:/usr/local/bin:/usr/bin:/bin',
    'TMPDIR': work + '/tmp', 'CARGO_HOME': cache + '/cargo',
    'RUSTUP_HOME': cache + '/rustup', 'CARGO_TARGET_DIR': policy['nfs_target_root'],
    'CARGO_BUILD_JOBS': str(policy['cargo_jobs']), 'RUST_TEST_THREADS': str(policy['test_threads']),
    'npm_config_cache': cache + '/npm', 'BUN_INSTALL_CACHE_DIR': cache + '/bun',
    'PIP_CACHE_DIR': cache + '/pip',
    'AGENT_TOOLSDIRECTORY': cache + '/toolcache', 'RUNNER_TOOL_CACHE': cache + '/toolcache',
    'ACTIONS_RUNNER_HOOK_JOB_STARTED': '/opt/khor-build/current/job-started.sh',
    'ACTIONS_RUNNER_HOOK_JOB_COMPLETED': '/opt/khor-build/current/job-completed.sh',
    'KHOR_POLICY_FILE': '/etc/khor-build/policy.json', 'KHOR_MACHINE': args.host,
    'GIT_TERMINAL_PROMPT': '0',
}
values.update(network_environment(args.host))
(config / 'runner.env').write_text(''.join(key + '=' + value + '\n' for key, value in values.items()))
(config / 'runner.env').chmod(0o644)
subprocess.run(['/bin/systemctl', 'daemon-reload'], check=True)
install_network(args.host, bootstrap['operator_uid'])
print(json.dumps({'installed': args.host, 'cpu_quota': cpu, 'memory_limit_bytes': int(memory),
                  'runner_started': False, 'service': 'khor-build-runner.service'}))
