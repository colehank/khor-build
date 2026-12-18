#!/usr/bin/python3 -S
"""Root supervisor: one build UID, RSS/free-space guard, soft CPU throttling.

Darwin offers no cgroup-style process-tree memory cap. RSS is a conservative sum
including shared pages more than once; sampling and PID exits permit overshoot.
These are explicitly soft limits, never advertised as kernel hard limits.
"""
import fcntl
import hashlib
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import time

ROOT = Path('/Users/Shared/KhorBuild')
UID = 49920


def processes():
    result = subprocess.check_output(['/bin/ps', '-axo', 'uid=,pid=,rss=,time='], text=True)
    found = {}
    for line in result.splitlines():
        fields = line.split()
        if len(fields) != 4 or fields[0] != str(UID):
            continue
        cpu = 0.0
        for field in fields[3].replace('-', ':').split(':'):
            cpu = cpu * 60 + float(field)
        found[int(fields[1])] = {'rss': int(fields[2]) * 1024, 'cpu': cpu}
    return found


def send(pids, sig):
    for pid in pids:
        try:
            os.kill(pid, sig)
        except ProcessLookupError:
            pass


def environment(policy):
    values = {'HOME': str(ROOT / 'home'), 'USER': 'khor-build', 'LOGNAME': 'khor-build',
              'PATH': str(ROOT / 'tools/bin') + ':' + str(ROOT / 'cache/cargo/bin') + ':/usr/bin:/bin:/usr/sbin:/sbin',
              'LANG': 'en_US.UTF-8', 'TMPDIR': str(ROOT / 'tmp'),
              'CARGO_HOME': str(ROOT / 'cache/cargo'), 'RUSTUP_HOME': str(ROOT / 'cache/rustup'),
              'CARGO_TARGET_DIR': str(ROOT / 'cache/targets'), 'npm_config_cache': str(ROOT / 'cache/npm'),
              'AGENT_TOOLSDIRECTORY': str(ROOT / 'cache/toolcache'), 'BUN_INSTALL_CACHE_DIR': str(ROOT / 'cache/bun'), 'RUNNER_TOOL_CACHE': str(ROOT / 'cache/toolcache'),
              'CARGO_BUILD_JOBS': str(policy['cargo_jobs']), 'RUST_TEST_THREADS': str(policy['test_threads']),
              'RUSTUP_DIST_SERVER': 'https://rsproxy.cn', 'RUSTUP_UPDATE_ROOT': 'https://rsproxy.cn/rustup',
              'npm_config_registry': 'https://registry.npmmirror.com',
              'PIP_INDEX_URL': 'https://mirrors.aliyun.com/pypi/simple/',
              'PIP_CACHE_DIR': str(ROOT / 'cache/pip'), 'PIP_DISABLE_PIP_VERSION_CHECK': '1',
              'ACTIONS_RUNNER_ACTION_ARCHIVE_CACHE': str(ROOT / 'tools/action-cache'),
              'ACTIONS_RUNNER_SYMLINK_CACHED_ACTIONS': 'true',
              'GIT_TERMINAL_PROMPT': '0', 'DEVELOPER_DIR': '/Applications/Xcode.app/Contents/Developer',
              'GIT_SSH_COMMAND': '/usr/bin/ssh -F /dev/null -i /Users/Shared/KhorBuild/config/github-source-key -o BatchMode=yes -o IdentitiesOnly=yes -o IdentityAgent=none -o StrictHostKeyChecking=yes -o UserKnownHostsFile=/opt/khor-build/current/github-known-hosts -o GlobalKnownHostsFile=/dev/null',
              'ACTIONS_RUNNER_HOOK_JOB_STARTED': '/opt/khor-build/current/job-started.sh',
              'ACTIONS_RUNNER_HOOK_JOB_COMPLETED': '/opt/khor-build/current/job-completed.sh'}
    for key, value in os.environ.items():
        if key.startswith('ACTIONS_RUNNER_INPUT_'):
            values[key] = value
    return values


def directory_bytes(path):
    return int(subprocess.check_output(['/usr/bin/du', '-sk', str(path)], text=True).split()[0]) * 1024


def supervise(command, policy):
    def worker():
        os.setsid()
        os.setgroups([])
        os.setgid(UID)
        os.setuid(UID)
        os.nice(10)
    cache_limit = int(policy['cache_gib'] * 1024**3)
    cache_bytes = directory_bytes(ROOT / 'cache')
    if cache_bytes > cache_limit:
        target = ROOT / 'cache/targets'
        if target.is_symlink():
            target.unlink()
        elif target.is_dir():
            shutil.rmtree(target)
        cache_bytes = directory_bytes(ROOT / 'cache')
        if cache_bytes > cache_limit:
            raise RuntimeError('Persistent cache exceeds the machine card after disposable targets were evicted')
    last_storage_check = time.monotonic()
    previous = {}
    tokens = 0.0
    peak = 0
    policy_hash = hashlib.sha256((ROOT / 'config/policy.json').read_bytes()).hexdigest()
    child = subprocess.Popen(command, cwd=ROOT / 'home', env=environment(policy), preexec_fn=worker)
    last = time.monotonic()
    error = None
    stopping = False
    def request_stop(*unused):
        nonlocal stopping
        stopping = True
    signal.signal(signal.SIGTERM, request_stop)
    signal.signal(signal.SIGINT, request_stop)
    try:
        while child.poll() is None and not stopping:
            live = processes()
            now = time.monotonic()
            used = sum(max(0, value['cpu'] - previous.get(pid, 0)) for pid, value in live.items())
            previous = {pid: value['cpu'] for pid, value in live.items()}
            tokens = min(policy['cpu_budget'] * 0.5, tokens + policy['cpu_budget'] * (now-last) - used)
            last = now
            rss = sum(value['rss'] for value in live.values())
            peak = max(peak, rss)
            free = shutil.disk_usage(ROOT).free
            if now - last_storage_check >= 60:
                cache_bytes = directory_bytes(ROOT / 'cache')
                last_storage_check = now
            state = {'supervisor_pid': os.getpid(), 'child_pid': child.pid, 'uid': UID,
                     'policy_sha256': policy_hash, 'time': time.time(), 'rss_sum_bytes': rss,
                     'rss_sum_peak_bytes': peak, 'free_bytes': free, 'cpu_budget': policy['cpu_budget'],
                     'memory_limit_bytes': int(policy['memory_gib'] * 1024**3),
                     'cache_bytes': cache_bytes, 'cache_limit_bytes': cache_limit,
                     'enforcement': 'sampled soft CPU/RSS guard; shared RSS counted repeatedly'}
            temporary = ROOT / 'status/resource.new'
            temporary.write_text(json.dumps(state))
            temporary.chmod(0o644)
            temporary.replace(ROOT / 'status/resource.json')
            if cache_bytes > cache_limit:
                error = 'Persistent cache budget exceeded'
                break
            if rss > policy['memory_gib'] * 1024**3:
                error = 'RSS budget exceeded'
                break
            if free < policy['disk_reserve_gib'] * 1024**3:
                error = 'Free-space reserve reached'
                break
            if tokens < 0:
                send(live, signal.SIGSTOP)
                time.sleep(min(-tokens / policy['cpu_budget'], 0.5))
                send(live, signal.SIGCONT)
            time.sleep(0.25)
    finally:
        # A dedicated noninteractive UID makes detached descendants observable.
        live = processes()
        send(live, signal.SIGCONT)
        send(live, signal.SIGTERM)
        deadline = time.monotonic() + 2
        while processes() and time.monotonic() < deadline:
            time.sleep(0.1)
        send(processes(), signal.SIGKILL)
        child.wait(timeout=10)
    receipt = {'exit_code': child.returncode, 'error': error, 'rss_sum_peak_bytes': peak,
               'stopped': stopping, 'time': time.time()}
    (ROOT / 'control/last-exit.json').write_text(json.dumps(receipt))
    print(json.dumps(receipt), flush=True)
    return 1 if error else child.returncode


def main():
    if os.geteuid() != 0 or sys.platform != 'darwin':
        raise PermissionError('Root macOS supervisor required')
    policy = json.loads((ROOT / 'config/policy.json').read_text())
    with (ROOT / 'control/runner.lock').open('a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        if sys.argv[1:2] == ['--once']:
            command = sys.argv[2:]
        else:
            command = ['/opt/khor-build/runner/bin/Runner.Listener', 'run', '--startuptype', 'service']
        raise SystemExit(supervise(command, policy))


if __name__ == '__main__':
    main()
