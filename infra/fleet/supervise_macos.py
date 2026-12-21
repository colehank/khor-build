#!/usr/bin/python3 -S
"""Root supervisor: one UID, physical-footprint/pressure guard and soft CPU cap.

RSS remains diagnostic: repeated shared mappings make it unsuitable as a
CoreSimulator budget. Per-process kernel footprint is also a sampled sum, not
unique whole-system physical memory. Critical host pressure is checked as well.
No part of this supervisor is advertised as kernel memory isolation.
"""
import ctypes
import errno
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



MEMORY_METRIC = 'phys_footprint_sum'


class RusageInfoV0(ctypes.Structure):
    # SDK sys/resource.h: RUSAGE_INFO_V0 has a 16-byte UUID and ten uint64s.
    _fields_ = [('uuid', ctypes.c_uint8 * 16)] + [
        (name, ctypes.c_uint64) for name in (
            'user_time', 'system_time', 'pkg_idle_wkups', 'interrupt_wkups',
            'pageins', 'wired_size', 'resident_size', 'phys_footprint',
            'proc_start_abstime', 'proc_exit_abstime')]


class DarwinMemory:
    def __init__(self):
        self.proc = ctypes.CDLL('/usr/lib/libproc.dylib', use_errno=True).proc_pid_rusage
        self.proc.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_void_p]
        self.proc.restype = ctypes.c_int
        self.sysctl = ctypes.CDLL('/usr/lib/libSystem.B.dylib', use_errno=True).sysctlbyname
        self.sysctl.argtypes = [ctypes.c_char_p, ctypes.c_void_p,
                               ctypes.POINTER(ctypes.c_size_t), ctypes.c_void_p, ctypes.c_size_t]
        self.sysctl.restype = ctypes.c_int

    def footprint(self, pid):
        value = RusageInfoV0()
        if self.proc(pid, 0, ctypes.byref(value)):
            error = ctypes.get_errno()
            if error == errno.ESRCH:
                return None  # Expected PID-exit race; never substitute zero for denial.
            raise OSError(error, 'Cannot read kernel memory footprint for PID ' + str(pid))
        return int(value.phys_footprint)

    def pressure(self):
        value = ctypes.c_int()
        length = ctypes.c_size_t(ctypes.sizeof(value))
        if self.sysctl(b'kern.memorystatus_vm_pressure_level', ctypes.byref(value),
                       ctypes.byref(length), None, 0):
            raise OSError(ctypes.get_errno(), 'Cannot read host memory pressure')
        if length.value != ctypes.sizeof(value) or value.value not in (1, 2, 4):
            raise RuntimeError('Unrecognized host memory pressure')
        return value.value


def memory_error(footprint, limit, pressure, critical_since, now):
    if footprint > limit:
        return 'Physical footprint budget exceeded', critical_since
    if pressure == 4:
        if critical_since is None:
            critical_since = now
        if now - critical_since >= 5:
            return 'Critical host memory pressure persisted for five seconds', critical_since
    else:
        critical_since = None
    return None, critical_since



def sample_memory(live, meter):
    measured = {}
    footprint = 0
    for pid, value in live.items():
        usage = meter.footprint(pid)
        if usage is not None:
            measured[pid] = value
            footprint += usage
    return measured, footprint, meter.pressure()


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
              'LANG': 'en_US.UTF-8', 'SHELL': '/bin/zsh', 'TMPDIR': str(ROOT / 'tmp'),
              'CARGO_HOME': str(ROOT / 'cache/cargo'), 'RUSTUP_HOME': str(ROOT / 'cache/rustup'),
              'CARGO_TARGET_DIR': str(ROOT / 'cache/targets'), 'npm_config_cache': str(ROOT / 'cache/npm'),
              'AGENT_TOOLSDIRECTORY': str(ROOT / 'cache/toolcache'), 'BUN_INSTALL_CACHE_DIR': str(ROOT / 'cache/bun'), 'RUNNER_TOOL_CACHE': str(ROOT / 'cache/toolcache'),
              'CARGO_BUILD_JOBS': str(policy['cargo_jobs']), 'RUST_TEST_THREADS': str(policy['test_threads']),
              'RUSTUP_DIST_SERVER': 'https://static.rust-lang.org', 'RUSTUP_UPDATE_ROOT': 'https://static.rust-lang.org/rustup',
              'npm_config_registry': 'https://registry.npmmirror.com',
              'PLAYWRIGHT_DOWNLOAD_HOST': 'https://npmmirror.com/mirrors/playwright',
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
    path = Path(path)
    if not path.is_dir():
        raise FileNotFoundError(path)
    result = subprocess.run(['/usr/bin/du', '-sk', str(path)], text=True,
                            capture_output=True, env=dict(os.environ, LC_ALL='C'))
    # Rust removes temporary descendants while du walks the live cache. Its
    # allocated-byte total remains useful when ONLY those descendants vanish.
    # Permission errors, missing roots and invalid totals still fail closed.
    warnings = result.stderr.splitlines()
    vanished = result.returncode == 1 and warnings and all(
        line.startswith('du: ' + str(path) + '/') and
        line.endswith(': No such file or directory') for line in warnings)
    if result.returncode and not vanished:
        raise subprocess.CalledProcessError(result.returncode, result.args,
                                            result.stdout, result.stderr)
    size, measured_root = result.stdout.rstrip('\n').split('\t')
    if not size.isdecimal() or measured_root != str(path):
        raise ValueError('Invalid cache size total')
    if not path.is_dir():
        raise FileNotFoundError(path)
    return int(size) * 1024


def supervise(command, policy):
    def worker():
        os.setsid()
        os.setgroups([])
        os.setgid(UID)
        os.setuid(UID)
        os.nice(int(policy.get('nice', 0)))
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
    footprint_peak = 0
    critical_since = None
    meter = DarwinMemory()
    if policy.get('memory_metric') != MEMORY_METRIC:
        raise RuntimeError('Machine card must select the physical-footprint metric')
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
            live, footprint, pressure = sample_memory(processes(), meter)
            footprint_peak = max(footprint_peak, footprint)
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
                     'phys_footprint_sum_bytes': footprint, 'phys_footprint_sum_peak_bytes': footprint_peak,
                     'memory_metric': MEMORY_METRIC, 'host_memory_pressure': pressure,
                     'memory_limit_bytes': int(policy['memory_gib'] * 1024**3),
                     'cache_bytes': cache_bytes, 'cache_limit_bytes': cache_limit,
                     'enforcement': 'sampled soft CPU/physical-footprint guard plus sustained critical host pressure'}
            temporary = ROOT / 'status/resource.new'
            temporary.write_text(json.dumps(state))
            temporary.chmod(0o644)
            temporary.replace(ROOT / 'status/resource.json')
            if cache_bytes > cache_limit:
                error = 'Persistent cache budget exceeded'
                break
            error, critical_since = memory_error(footprint, policy['memory_gib'] * 1024**3,
                                                   pressure, critical_since, now)
            if error:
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
               'phys_footprint_sum_peak_bytes': footprint_peak, 'memory_metric': MEMORY_METRIC,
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
