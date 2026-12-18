#!/usr/bin/python3 -S
"""Root host operations reached only after hostctl verified an owner signature."""
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
import time
from network import probe as network_probe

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
        print(json.dumps({'host': policy['machine'], 'service': show(SERVICE),
                          'policy': policy, 'registered': Path('/opt/khor-build/runner/.runner').exists()}))
    else:
        raise RuntimeError('Runner registration/start operations are not enabled until host verification is complete')


if __name__ == '__main__':
    main()
