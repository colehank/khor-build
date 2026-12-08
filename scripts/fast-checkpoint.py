"""Pause the same original fast shell while its completed-stage evidence uploads."""
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys

from hosted_checkpoints import barrier, digest, publish, read

if os.environ.get('FAST_RUNTIME_CHECKPOINTS') != '1':
    raise SystemExit(0)

report = Path(sys.argv[1]).resolve(strict=True)
control_pid, phase = int(sys.argv[2]), sys.argv[3]
assert phase in ('bootstrap', 'frontend')
identity = dict(source=read(report / 'source.json'))
resources = dict(platform=platform.system(), machine=platform.machine(), loadAverage=os.getloadavg(),
    diskAvailableBytes=shutil.disk_usage(report).free, onlyTwoBoundarySnapshotsNotPeakMeasurements=True)
try:
    if platform.system() == 'Darwin':
        resources['memoryBytes'] = int(subprocess.check_output(['sysctl', '-n', 'hw.memsize'], text=True, timeout=10))
        resources['vmStat'] = subprocess.check_output(['vm_stat'], text=True, timeout=10)
    else:
        resources['memoryInfo'] = Path('/proc/meminfo').read_text()
    resources['originalControlProcess'] = subprocess.check_output(['ps', '-p', str(control_pid),
        '-o', 'pid=,ppid=,rss=,stat=,lstart='], text=True, timeout=10)
except (OSError, ValueError, subprocess.SubprocessError) as error:
    resources['observationErrorClass'] = type(error).__name__
resource_path = report / ('fast-' + phase + '-resources.json')
publish(resource_path, resources)
barrier(report, identity, {phase: dict(exit=0, controlFlowReached=True,
    resourcesSHA256=digest(resource_path))}, phase, control_pid=control_pid)
