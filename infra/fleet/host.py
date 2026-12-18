#!/usr/bin/python3 -S
"""Root host operations reached only after hostctl verified an owner signature."""
import json
import os
from pathlib import Path
import secrets
import re
import subprocess
import sys
import time
from network import probe as network_probe
from storage_linux import snapshot as storage_snapshot

CURRENT = Path('/opt/khor-build/current')
CONTROL = Path('/var/lib/khor-build/control')
SERVICE = 'khor-build-runner.service'


def active():
    return subprocess.run(['/bin/systemctl', 'is-active', '--quiet', SERVICE]).returncode == 0


def unit_properties():
    return ['User=khor-build', 'Group=khor-build', 'NoNewPrivileges=yes',
            'CapabilityBoundingSet=', 'ProtectSystem=strict', 'ProtectHome=yes',
            'ProtectControlGroups=yes', 'RestrictSUIDSGID=yes', 'PrivateTmp=yes',
            'UMask=0077', 'KillMode=control-group', 'TasksMax=64', 'MemoryAccounting=yes',
            'CPUAccounting=yes', 'RuntimeMaxSec=20', 'TimeoutStopSec=5']


def transient(name, argv, cpu, memory):
    command = ['/usr/bin/systemd-run', '--unit=' + name, '--wait', '--pipe']
    for value in unit_properties() + ['CPUQuota=' + str(cpu * 100) + '%',
                                      'MemoryLimit=' + str(memory)]:
        command.extend(['--property', value])
    command.extend(argv)
    return subprocess.run(command, capture_output=True, text=True, timeout=35)


def show(unit):
    result = subprocess.run(['/bin/systemctl', 'show', unit, '--property=Result,ActiveState,SubState,ControlGroup,ExecMainCode,ExecMainStatus,CPUUsageNSec,MemoryCurrent'],
                            check=True, capture_output=True, text=True)
    return dict(line.split('=', 1) for line in result.stdout.splitlines() if '=' in line)


def worker_run(policy, argv, token=None):
    env = CONTROL / ('worker-env-' + secrets.token_hex(8))
    text = Path('/etc/khor-build/runner.env').read_text()
    if token:
        if not re.fullmatch(r'[A-Za-z0-9_=-]{10,256}', token):
            raise ValueError('Invalid runner registration token')
        text += 'ACTIONS_RUNNER_INPUT_TOKEN=' + token + '\n'
    env.write_text(text)
    env.chmod(0o600)
    name = 'khor-setup-' + secrets.token_hex(6)
    command = ['/usr/bin/systemd-run', '--unit=' + name, '--wait', '--pipe', '--collect']
    properties = [value for value in unit_properties() if not value.startswith(('RuntimeMaxSec=', 'TasksMax='))]
    properties += ['RuntimeMaxSec=800', 'TasksMax=4096', 'PrivateDevices=yes', 'Nice=10',
                   'EnvironmentFile=' + str(env), 'WorkingDirectory=/opt/khor-build/runner',
                   'ReadWritePaths=/opt/khor-build/runner /var/lib/khor-build/home /nfs/t1',
                   'CPUQuota=' + str(policy['cpu_budget'] * 100) + '%',
                   'MemoryLimit=' + str(int(policy['memory_gib'] * 1024**3))]
    for value in properties:
        command += ['--property', value]
    command += ['/usr/bin/flock', '--exclusive', '--nonblock', '/var/lib/khor-build/runner.lock'] + argv
    try:
        result = subprocess.run(command, capture_output=True, text=True, timeout=820)
        print((result.stdout+result.stderr).replace(token, '[redacted]') if token else result.stdout+result.stderr)
        if result.returncode:
            raise RuntimeError('Bounded worker setup failed; see preceding diagnostic')
    finally:
        env.unlink()


def register(policy, request):
    if active():
        raise RuntimeError('Stop the idle runner before registration/provisioning')
    storage_snapshot(policy)
    if abs(time.time()-request['issued_at']) > 60:
        raise RuntimeError('Host clock is not synchronized with the signed owner request')
    runner = Path('/opt/khor-build/runner').resolve()
    if request.get('source_key'):
        key = Path('/etc/khor-build/github-source-key')
        key.write_text(request['source_key'])
        os.chown(key, 0, 49920)
        key.chmod(0o640)
        env = dict(os.environ, HOME='/var/lib/khor-build/home')
        subprocess.run(['/usr/sbin/runuser', '-u', 'khor-build', '--', '/usr/bin/git', 'config', '--global',
                        'url.ssh://git@ssh.github.com:443/colehank/khor.insteadOf', 'https://github.com/colehank/khor'], env=env, check=True)
    if not (runner / '.runner').exists():
        os.chown(runner, 49920, 49920)
        try:
            worker_run(policy, [str(runner / 'bin/Runner.Listener'), 'configure', '--unattended',
                               '--url', 'https://github.com/colehank/khor-build',
                               '--name', 'khor-fleet-' + policy['machine'],
                               '--labels', 'khor-fleet,khor-linux-runtime,khor-linux-' + policy['machine'],
                               '--no-default-labels', '--disableupdate', '--work', policy['work_root']], request['token'])
        finally:
            os.chown(runner, 0, 49920)
            for name in ['.runner', '.credentials', '.credentials_rsaparams', '.env', '.path']:
                path = runner / name
                if path.exists():
                    os.chown(path, 0, 49920)
                    path.chmod(0o640)
    for setting, value in [('remote.origin.promisor', 'true'), ('remote.origin.partialclonefilter', 'blob:none')]:
        env = dict(os.environ, HOME='/var/lib/khor-build/home')
        subprocess.run(['/usr/sbin/runuser', '-u', 'khor-build', '--', '/usr/bin/git', 'config', '--global', setting, value], env=env, check=True)
    worker_run(policy, ['/opt/khor-build/tools/bin/rustup', 'set', 'auto-self-update', 'disable'])
    worker_run(policy, ['/opt/khor-build/tools/bin/rustup', 'toolchain', 'install', '1.95.0',
                        '--profile', 'minimal', '--component', 'rustfmt', '--component', 'clippy'])
    worker_run(policy, ['/opt/khor-build/tools/bin/rustup', 'default', '1.95.0'])
    print(json.dumps({'registered': policy['machine'], 'runner_started': False}))


def probe(policy):
    if active():
        raise RuntimeError('Probe only an idle, stopped runner')
    suffix = secrets.token_hex(6)
    units = []
    evidence = {'host': policy['machine'], 'time': time.time(), 'checks': {}}
    try:
        for mode, cpu, memory in [('snapshot', policy['cpu_budget'], int(policy['memory_gib'] * 1024**3)),
                                  ('cpu', 0.5, 96 * 1024**2)]:
            unit = 'khor-probe-' + mode + '-' + suffix
            units.append(unit)
            result = transient(unit, ['/usr/bin/python3', '-S', str(CURRENT / 'probe_linux.py'), mode,
                                      '--cpu', str(cpu), '--memory', str(memory)], cpu, memory)
            if result.returncode:
                raise RuntimeError(mode + ' probe failed: ' + result.stderr + result.stdout)
            evidence['checks'][mode] = json.loads(result.stdout)
        # A second process cannot acquire the same host lock while it is held.
        import fcntl
        with Path('/var/lib/khor-build/runner.lock').open('r') as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            result = subprocess.run(['/usr/sbin/runuser', '-u', 'khor-build', '--',
                                     '/usr/bin/flock', '--exclusive', '--nonblock',
                                     '/var/lib/khor-build/runner.lock', '/bin/true'])
            assert result.returncode == 1, 'Concurrent host slot was not rejected'
            evidence['checks']['second_slot_rejected'] = True
        # Swap may be enabled on these research hosts. The actual resident cap
        # is established by the kernel files above; do not pretend a large
        # virtual allocation alone proves an RSS limit or a committed cap.
        evidence['memory_semantics'] = 'cgroup-v1 resident+page-cache hard cap; swap separate, no Windows-style committed-memory claim'
        evidence['checks']['egress_recovery'] = network_probe(policy['machine'])
        evidence['passed'] = True
        output = CONTROL / ('probe-' + suffix + '.json')
        output.write_text(json.dumps(evidence, indent=2) + '\n')
        print(json.dumps(evidence))
    finally:
        for unit in units:
            subprocess.run(['/bin/systemctl', 'stop', unit], capture_output=True)
            subprocess.run(['/bin/systemctl', 'reset-failed', unit], capture_output=True)


def main():
    if os.geteuid() != 0:
        raise PermissionError('Root host controller required')
    request = json.load(sys.stdin)
    action = sys.argv[1]
    assert action == request['action']
    policy = json.loads(Path('/etc/khor-build/policy.json').read_text())
    assert request['host'] == policy['machine']
    if action == 'probe':
        probe(policy)
    elif action == 'verify':
        diag = Path('/opt/khor-build/runner/_diag')
        logs = sorted(diag.glob('Runner_*.log'))
        if logs:
            lines = [line for line in logs[-1].read_text(errors='replace').splitlines()
                     if ' ERR ' in line or ' WARN ' in line or 'Exception:' in line]
            print('\n'.join(lines[-15:]))
        result = subprocess.run(['/bin/journalctl', '-u', SERVICE, '-n', '10', '--no-pager'], capture_output=True, text=True)
        print(result.stdout)
        if policy['machine'] == 'turing':
            result = subprocess.run(['/bin/journalctl', '-u', 'khor-build-storage-meter.service', '-n', '15', '--no-pager'], capture_output=True, text=True)
            print(result.stdout)
        if request.get('check_proxy') and policy['machine'] == 'turing':
            for user in ['proxy', 'khor-build', 'zzl-zgh']:
                result = subprocess.run(['/usr/sbin/runuser', '-u', user, '--', '/usr/bin/curl', '-x', '',
                                     '--resolve', 'github.com:443:140.82.112.3', '-sS', '-I',
                                     '--connect-timeout', '5', '--max-time', '8', '-o', '/dev/null',
                                     '-w', '%{http_code}', 'https://github.com'], capture_output=True, text=True)
                print(json.dumps({'user': user, 'direct_tls_status': result.returncode, 'response': result.stdout, 'error': result.stderr}))
            for table in ['nat', 'mangle']:
                result = subprocess.run(['/usr/sbin/iptables', '-t', table, '-S', 'OUTPUT'], capture_output=True, text=True)
                print(result.stdout)
        print(json.dumps({'host': policy['machine'], 'service': show(SERVICE),
                          'policy': policy, 'registered': Path('/opt/khor-build/runner/.runner').exists()}))
        for command in [['/usr/bin/id'], ['/bin/cat', policy['storage_root']+'/monitor/storage.json']]:
            result = subprocess.run(['/usr/sbin/runuser', '-u', 'khor-build', '--']+command, capture_output=True, text=True)
            print(json.dumps({'check': command[0], 'status': result.returncode, 'stdout': result.stdout, 'stderr': result.stderr}))
    elif action == 'register':
        register(policy, request)
    elif action == 'start':
        if not Path('/opt/khor-build/runner/.runner').exists():
            raise RuntimeError('Runner is not registered')
        storage_snapshot(policy)
        guard = json.loads(Path('/var/lib/khor-build/status/storage.json').read_text())
        if not guard['ready'] or time.time()-guard['time'] > 25:
            raise RuntimeError('Storage guard is not ready')
        subprocess.run(['/bin/systemctl', 'reset-failed', SERVICE], check=True)
        subprocess.run(['/bin/systemctl', 'enable', '--now', SERVICE], check=True)
        print(json.dumps({'started': policy['machine'], 'service': show(SERVICE)}))
    elif action == 'stop':
        subprocess.run(['/bin/systemctl', 'stop', SERVICE], check=True)
        print(json.dumps({'stopped': policy['machine']}))
    else:
        raise RuntimeError('Runner registration/start operations are not enabled until host verification is complete')


if __name__ == '__main__':
    main()
