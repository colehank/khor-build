#!/usr/bin/python3 -S
"""Small, disposable kernel probe; never allocates against production budgets."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import time

from gate import linux_limits


def snapshot():
    result = linux_limits()
    result['uid'] = os.getuid()
    result['cpu_usage_ns'] = int((Path(result['cpu_cgroup']) / 'cpuacct.usage').read_text())
    result['can_write_cpu_cap'] = os.access(Path(result['cpu_cgroup']) / 'cpu.cfs_quota_us', os.W_OK)
    result['can_write_memory_cap'] = os.access(Path(result['memory_cgroup']) / 'memory.limit_in_bytes', os.W_OK)
    return result


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('mode', choices=['snapshot', 'cpu', 'oom', 'burn'])
    parser.add_argument('--cpu', type=float, default=0.5)
    parser.add_argument('--memory', type=int, default=96 * 1024**2)
    args = parser.parse_args()
    if args.mode == 'burn':
        end = time.monotonic() + 2.0
        value = 0
        while time.monotonic() < end:
            value = (value + 1) % 1000003
        return
    before = snapshot()
    assert before['uid'] == 49920, before
    assert before['cpu_budget'] == args.cpu, before
    assert before['memory_limit_bytes'] == args.memory, before
    assert not before['can_write_cpu_cap'] and not before['can_write_memory_cap'], before
    if args.mode == 'snapshot':
        print(json.dumps(before), flush=True)
        return
    if args.mode == 'oom':
        # Disposable 96 MiB unit only. mlock fails before allocation can exceed
        # the cap; allocation/touch instead exercises the memory controller.
        print('KHOR_OOM_PROBE_START', flush=True)
        chunks = []
        for unused in range(256):
            chunks.append(bytearray(1024 * 1024))
        raise RuntimeError('Disposable memory cap did not stop the probe')
    child = json.loads(subprocess.check_output([
        sys.executable, '-S', __file__, 'snapshot', '--cpu', str(args.cpu),
        '--memory', str(args.memory)]))
    assert child['cpu_cgroup'] == before['cpu_cgroup'], child
    assert child['memory_cgroup'] == before['memory_cgroup'], child
    start = time.monotonic()
    subprocess.run([sys.executable, '-S', __file__, 'burn'], check=True, timeout=10)
    elapsed = time.monotonic() - start
    after = snapshot()
    cpu_seconds = (after['cpu_usage_ns'] - before['cpu_usage_ns']) / 1e9
    assert cpu_seconds / elapsed <= args.cpu + 0.15, (cpu_seconds, elapsed)
    print(json.dumps({'before': before, 'after': after, 'child': child,
                      'elapsed_seconds': elapsed, 'cpu_seconds': cpu_seconds,
                      'measured_cpu_equivalent': cpu_seconds / elapsed}), flush=True)


if __name__ == '__main__':
    main()
