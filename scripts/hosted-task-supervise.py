"""Record the exit of the unchanged control command across workflow checkpoints."""
import os
from pathlib import Path
import subprocess
import sys

from hosted_checkpoints import binding, process_start, publish

report = Path(sys.argv[1]).resolve(strict=True)
command = sys.argv[2:]
assert command and os.environ['FAST_RUNTIME_CHECKPOINTS'] == '1'
owner = dict(pid=os.getpid(), start=process_start(os.getpid()), binding=binding(report))
assert owner['start']
publish(report / 'fast-control-owner.json', owner)
exit_code = 1
failure = None
try:
    child = subprocess.Popen(command, stdin=subprocess.DEVNULL)
    publish(report / 'fast-control-child.json', dict(pid=child.pid, start=process_start(child.pid),
        supervisor=owner, originalCommandUnchanged=True))
    exit_code = child.wait()
except Exception as error:
    failure = dict(error=type(error).__name__, details=str(error))
    raise
finally:
    publish(report / 'fast-control-terminal.json', dict(owner=owner, exit=exit_code, error=failure,
        originalCommandExitOnlyNotProductQualification=True))
sys.exit(0 if exit_code == 0 else 1)
