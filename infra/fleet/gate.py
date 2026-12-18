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
import secrets
import sys as platform_sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from admission import BOT, OWNER, verify_ticket


def macos_limits(policy, policy_path):
    import subprocess
    state_path = Path('/Users/Shared/KhorBuild/status/resource.json')
    state = json.loads(state_path.read_text(encoding='utf-8'))
    if time.time() - state['time'] > 5 or os.getuid() != 49920:
        raise PermissionError('Stale or foreign macOS supervisor')
    if state['policy_sha256'] != hashlib.sha256(policy_path.read_bytes()).hexdigest():
        raise PermissionError('Supervisor policy does not match the installed card')
    if state.get('memory_metric') != policy.get('memory_metric', 'rss_sum'):
        raise PermissionError('Supervisor memory metric does not match the machine card')
    supervisor_uid = subprocess.check_output(['/bin/ps', '-o', 'uid=', '-p', str(state['supervisor_pid'])], text=True).strip()
    if supervisor_uid != '0':
        raise PermissionError('Supervisor is not root controlled')
    cursor = os.getpid()
    for unused in range(32):
        if cursor == state['child_pid']:
            break
        cursor = int(subprocess.check_output(['/bin/ps', '-o', 'ppid=', '-p', str(cursor)], text=True).strip())
        if cursor <= 1:
            raise PermissionError('Job is not a descendant of the supervised runner')
    else:
        raise PermissionError('Unrecognized process ancestry')
    return state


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
    for line in Path('/proc/self/cgroup').read_text(encoding='utf-8').splitlines():
        _, controllers, path = line.split(':', 2)
        entries[controllers] = path
    cpu_path = next(value for key, value in entries.items() if 'cpu' in key.split(','))
    memory = Path('/sys/fs/cgroup/memory') / entries['memory'].lstrip('/')
    cpu = Path('/sys/fs/cgroup/cpu,cpuacct') / cpu_path.lstrip('/')
    quota = int((cpu / 'cpu.cfs_quota_us').read_text(encoding='utf-8'))
    period = int((cpu / 'cpu.cfs_period_us').read_text(encoding='utf-8'))
    return {'cpu_budget': quota / period if quota >= 0 else None,
            'memory_limit_bytes': int((memory / 'memory.limit_in_bytes').read_text(encoding='utf-8')),
            'memory_peak_bytes': int((memory / 'memory.max_usage_in_bytes').read_text(encoding='utf-8')),
            'memory_failcnt': int((memory / 'memory.failcnt').read_text(encoding='utf-8')),
            'cpu_stat': (cpu / 'cpu.stat').read_text(encoding='utf-8'), 'memory_cgroup': str(memory),
            'cpu_cgroup': str(cpu), 'cpu_shares': int((cpu / 'cpu.shares').read_text(encoding='utf-8'))}


def read_windows_state(path):
    # Windows may deny an open briefly while SYSTEM replaces the snapshot.
    # Keep the freshness/identity checks below; persistent denial still fails.
    for attempt in range(20):
        try:
            return json.loads(path.read_text(encoding='utf-8'))
        except (PermissionError, FileNotFoundError):
            if attempt == 19:
                raise
            time.sleep(0.025)


def windows_limits(policy, policy_path):
    import ctypes
    from ctypes import wintypes as w
    import subprocess
    state = read_windows_state(Path(r'C:\ProgramData\KhorBuild\status\resource.json'))
    if not 0 <= time.time() - state['time'] <= 5:
        raise PermissionError('Stale Windows supervisor')
    if state['policy_sha256'] != hashlib.sha256(policy_path.read_bytes()).hexdigest():
        raise PermissionError('Windows supervisor policy mismatch')
    identity = subprocess.check_output([r'C:\Windows\System32\whoami.exe', '/user', '/fo', 'csv', '/nh'], text=True)
    if policy['account_sid'] not in identity or ctypes.windll.shell32.IsUserAnAdmin():
        raise PermissionError('Expected the isolated non-administrator service account')
    class Basic(ctypes.Structure):
        _fields_ = [('process_time', ctypes.c_longlong), ('job_time', ctypes.c_longlong),
                    ('flags', w.DWORD), ('min_ws', ctypes.c_size_t), ('max_ws', ctypes.c_size_t),
                    ('active', w.DWORD), ('affinity', ctypes.c_size_t),
                    ('priority', w.DWORD), ('scheduling', w.DWORD)]
    class Io(ctypes.Structure):
        _fields_ = [(key, ctypes.c_ulonglong) for key in ('read', 'write', 'other', 'read_bytes', 'write_bytes', 'other_bytes')]
    class Extended(ctypes.Structure):
        _fields_ = [('basic', Basic), ('io', Io), ('process_memory', ctypes.c_size_t),
                    ('job_memory', ctypes.c_size_t), ('peak_process', ctypes.c_size_t), ('peak_job', ctypes.c_size_t)]
    class Cpu(ctypes.Structure):
        _fields_ = [('flags', w.DWORD), ('rate', w.DWORD)]
    query = ctypes.WinDLL('kernel32', use_last_error=True).QueryInformationJobObject
    query.argtypes = [w.HANDLE, ctypes.c_int, ctypes.c_void_p, w.DWORD, ctypes.c_void_p]
    query.restype = w.BOOL
    limits, cpu = Extended(), Cpu()
    for kind, value in [(9, limits), (15, cpu)]:
        if not query(None, kind, ctypes.byref(value), ctypes.sizeof(value), None):
            raise ctypes.WinError(ctypes.get_last_error())
    if cpu.flags & 5 != 5 or limits.basic.flags & 0x2200 != 0x2200 or limits.basic.flags & 0x1800:
        raise PermissionError('Kernel job hard caps/kill-on-close/no-breakaway are missing')
    if not limits.job_memory or not cpu.rate:
        raise PermissionError('Windows hard limits are absent')
    state.update(cpu_budget=cpu.rate * state['logical_processors'] / 10000,
                 memory_limit_bytes=limits.job_memory, peak_job_memory_bytes=limits.peak_job)
    return state


def main():
    is_mac = platform_sys.platform == 'darwin'
    is_win = platform_sys.platform == 'win32'
    policy_path = Path(r'C:\ProgramData\KhorBuild\config\policy.json' if is_win else '/Users/Shared/KhorBuild/config/policy.json' if is_mac else '/etc/khor-build/policy.json')
    policy = json.loads(policy_path.read_text(encoding='utf-8'))
    if not is_mac and not is_win:
        storage = json.loads(Path('/var/lib/khor-build/status/storage.json').read_text(encoding='utf-8'))
        if (not storage['ready'] or time.time()-storage['time'] > 25 or
                storage['policy_sha256'] != hashlib.sha256(policy_path.read_bytes()).hexdigest()):
            raise PermissionError('Shared storage guard is stale or not ready')
    action = sys.argv[1]
    run_id = os.environ.get('GITHUB_RUN_ID', '')
    attempt = os.environ.get('GITHUB_RUN_ATTEMPT', '')
    if not re.fullmatch(r'[0-9]+', run_id) or not re.fullmatch(r'[0-9]+', attempt):
        raise PermissionError('Missing GitHub run identity')
    log_root = Path(policy['storage_root']) / 'logs' / policy['machine']
    active_path = log_root / 'active-job.json'
    job = re.sub('[^a-zA-Z0-9_-]', '_', os.environ.get('GITHUB_JOB', 'job'))[:100]
    if action == 'start':
        directory = log_root / (run_id + '-' + attempt + '-' + job + '-' + secrets.token_hex(6))
    else:
        active = json.loads(active_path.read_text(encoding='utf-8'))
        if active['run_id'] != run_id or active['attempt'] != attempt:
            raise PermissionError('Completion does not match the admitted run')
        directory = log_root / active['directory']
        if directory.parent != log_root or not directory.name.startswith(run_id + '-' + attempt + '-'):
            raise PermissionError('Invalid resource receipt path')
    limits = windows_limits(policy, policy_path) if is_win else macos_limits(policy, policy_path) if is_mac else linux_limits()
    if limits['cpu_budget'] is None or limits['cpu_budget'] > policy['cpu_budget'] + 0.001:
        raise RuntimeError('CPU cap is absent or looser than the machine card')
    if limits['memory_limit_bytes'] > policy['memory_gib'] * 1024 ** 3:
        raise RuntimeError('Memory cap is absent or looser than the machine card')
    if action == 'start':
        event = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text(encoding='utf-8'))
        ticket = event.get('inputs', {}).get('admission_ticket', '')
        if ticket:
            if (os.environ.get('GITHUB_REPOSITORY') != policy['repository'] or
                os.environ.get('GITHUB_EVENT_NAME') != 'workflow_dispatch' or
                os.environ.get('GITHUB_REF') != 'refs/heads/main' or
                int(os.environ.get('GITHUB_ACTOR_ID', 0)) not in {OWNER, BOT}):
                raise PermissionError('Unexpected executor event/repository/actor')
            data = verify_ticket(ticket, Path(__file__).parent / 'dispatcher-public-key.pem', os.environ['GITHUB_SHA'])
            if event['inputs']['source_sha'] != data['source_sha'] or event['inputs']['request_id'] != data['request_id']:
                raise PermissionError('Dispatched inputs differ from the signed request')
        else:
            url = 'https://api.github.com/repos/' + policy['repository'] + '/actions/runs/' + run_id
            request = urllib.request.Request(url, headers={'Accept': 'application/vnd.github+json', 'User-Agent': 'khor-resource-gate'})
            with urllib.request.urlopen(request, timeout=20) as response:
                run = json.load(response)
            authorize(policy, os.environ, run)
        directory.mkdir(parents=True, exist_ok=False)
        active_path.write_text(json.dumps({'run_id': run_id, 'attempt': attempt, 'directory': directory.name}))
        # Hooks have file commands. Keep the machine card's compiler/test
        # parallelism when reusable workflows specify generic hosted defaults.
        if os.environ.get('GITHUB_ENV'):
            with open(os.environ['GITHUB_ENV'], 'a') as output:
                output.write('CARGO_BUILD_JOBS=' + str(policy['cargo_jobs']) + '\n')
                output.write('RUST_TEST_THREADS=' + str(policy['test_threads']) + '\n')
                if is_mac:
                    # The OS account remains nologin; its CI terminals use a real shell.
                    output.write('SHELL=/bin/zsh\n')
                    output.write('PLAYWRIGHT_DOWNLOAD_HOST=https://npmmirror.com/mirrors/playwright\n')
    elif action != 'complete' or not (directory / 'start.json').is_file():
        raise PermissionError('Missing admission receipt')
    if action == 'complete':
        event = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text(encoding='utf-8'))
        ticket = event.get('inputs', {}).get('admission_ticket', '')
        if ticket:
            import subprocess
            approved = verify_ticket(ticket, Path(__file__).parent / 'dispatcher-public-key.pem', os.environ['GITHUB_SHA'])
            git = r'C:\Program Files\Git\cmd\git.exe' if is_win else '/usr/bin/git'
            checked_out = subprocess.check_output([git, '-C', os.environ['GITHUB_WORKSPACE'], 'rev-parse', 'HEAD'], text=True).strip()
            if checked_out != approved['source_sha']:
                raise PermissionError('Completed job checked out a different product revision')
    receipt = {'machine': policy['machine'], 'run_id': run_id, 'attempt': attempt,
               'time': time.time(), 'policy_sha256': hashlib.sha256(policy_path.read_bytes()).hexdigest(),
               'limits': limits, 'action': action, 'memory_metric': 'job aggregate private commit (hard; not RSS)' if is_win else 'sampled kernel physical-footprint sum plus host pressure (soft)' if is_mac else 'cgroup-v1 aggregate including cache',
               'peak_scope': 'runner-service lifetime; never represented as a per-job reset peak'}
    (directory / (action + '.json')).write_text(json.dumps(receipt, indent=2))
    print(json.dumps(receipt))


if __name__ == '__main__':
    try:
        main()
    except Exception as error:
        print('Khor admission rejected: ' + str(error), file=sys.stderr)
        raise SystemExit(1)
