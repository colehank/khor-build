#!/usr/bin/python3 -S
"""Fail-closed job admission and resource receipt, installed outside checkouts."""
import hashlib
import json
import os
from pathlib import Path
import re
import ssl
import sys
import time
import urllib.request


def authorize(policy, env, run):
    if env.get('GITHUB_REPOSITORY') != policy['repository']:
        raise PermissionError('Unexpected caller repository')
    if env.get('GITHUB_EVENT_NAME') != 'workflow_dispatch' or env.get('GITHUB_REF') != 'refs/heads/main':
        raise PermissionError('Only the trusted main dispatch entrypoint may use this runner')
    if run.get('event') != 'workflow_dispatch' or run.get('head_branch') != 'main':
        raise PermissionError('GitHub run event/ref mismatch')
    if int(run['actor']['id']) != policy['owner_id'] or int(run['triggering_actor']['id']) != policy['owner_id']:
        raise PermissionError('Only the repository owner may start or rerun fleet jobs')
    if run.get('path', '').split('@')[0] != policy['workflow_path']:
        raise PermissionError('Unapproved workflow path')
    if run['head_sha'] != policy['workflow_commit'] or env.get('GITHUB_SHA') != run['head_sha']:
        raise PermissionError('Workflow commit is not the deployed owner-approved revision')
    if int(run['id']) != int(env['GITHUB_RUN_ID']) or run['status'] != 'in_progress':
        raise PermissionError('Run is not the active GitHub request')


def linux_limits():
    entries = {}
    for line in Path('/proc/self/cgroup').read_text().splitlines():
        _, controllers, path = line.split(':', 2)
        entries[controllers] = path
    cpu_path = next(value for key, value in entries.items() if 'cpu' in key.split(','))
    memory = Path('/sys/fs/cgroup/memory') / entries['memory'].lstrip('/')
    cpu = Path('/sys/fs/cgroup/cpu,cpuacct') / cpu_path.lstrip('/')
    quota = int((cpu / 'cpu.cfs_quota_us').read_text())
    period = int((cpu / 'cpu.cfs_period_us').read_text())
    return {'cpu_budget': quota / period if quota >= 0 else None,
            'memory_limit_bytes': int((memory / 'memory.limit_in_bytes').read_text()),
            'memory_peak_bytes': int((memory / 'memory.max_usage_in_bytes').read_text()),
            'memory_failcnt': int((memory / 'memory.failcnt').read_text()),
            'cpu_stat': (cpu / 'cpu.stat').read_text(), 'memory_cgroup': str(memory),
            'cpu_cgroup': str(cpu)}


def main():
    policy_path = Path('/etc/khor-build/policy.json')
    policy = json.loads(policy_path.read_text())
    action = sys.argv[1]
    run_id = os.environ.get('GITHUB_RUN_ID', '')
    attempt = os.environ.get('GITHUB_RUN_ATTEMPT', '')
    if not re.fullmatch(r'[0-9]+', run_id) or not re.fullmatch(r'[0-9]+', attempt):
        raise PermissionError('Missing GitHub run identity')
    directory = Path(policy['storage_root']) / 'logs' / policy['machine'] / (run_id + '-' + attempt)
    limits = linux_limits()
    if limits['cpu_budget'] is None or limits['cpu_budget'] > policy['cpu_budget'] + 0.001:
        raise RuntimeError('CPU cap is absent or looser than the machine card')
    if limits['memory_limit_bytes'] > policy['memory_gib'] * 1024 ** 3:
        raise RuntimeError('Memory cap is absent or looser than the machine card')
    if action == 'start':
        url = 'https://api.github.com/repos/' + policy['repository'] + '/actions/runs/' + run_id
        request = urllib.request.Request(url, headers={'Accept': 'application/vnd.github+json',
                                                       'User-Agent': 'khor-resource-gate'})
        with urllib.request.urlopen(request, timeout=20) as response:
            run = json.load(response)
        authorize(policy, os.environ, run)
        directory.mkdir(parents=True, exist_ok=False)
    elif action != 'complete' or not (directory / 'start.json').is_file():
        raise PermissionError('Missing admission receipt')
    receipt = {'machine': policy['machine'], 'run_id': run_id, 'attempt': attempt,
               'time': time.time(), 'policy_sha256': hashlib.sha256(policy_path.read_bytes()).hexdigest(),
               'limits': limits, 'action': action, 'memory_metric': 'cgroup-v1 aggregate including cache',
               'peak_scope': 'runner-service lifetime; never represented as a per-job reset peak'}
    (directory / (action + '.json')).write_text(json.dumps(receipt, indent=2))
    print(json.dumps(receipt))


if __name__ == '__main__':
    try:
        main()
    except Exception as error:
        print('Khor admission rejected: ' + str(error), file=sys.stderr)
        raise SystemExit(1)
