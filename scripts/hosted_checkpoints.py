"""Checkpoint transport for one disposable hosted fast control process."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def read(path):
    assert path.is_file() and not path.is_symlink(), path
    return json.loads(path.read_text())


def publish(path, value):
    temporary = path.with_suffix('.next')
    assert not path.exists() and not temporary.exists(), path
    with temporary.open('x') as stream:
        json.dump(value, stream, indent=2)
        stream.write('\n')
        stream.flush()
        os.fsync(stream.fileno())
    temporary.rename(path)


def process_start(pid):
    result = subprocess.run(['ps', '-p', str(pid), '-o', 'lstart='], capture_output=True, text=True)
    return result.stdout.strip() if result.returncode == 0 else None


def binding(report):
    return dict(runId=os.environ['GITHUB_RUN_ID'], attempt=os.environ['GITHUB_RUN_ATTEMPT'],
                sourceJSONSHA256=digest(report / 'source.json'))


def validate_owner(report):
    owner = read(report / 'fast-control-owner.json')
    assert owner['binding'] == binding(report)
    return owner


def barrier(report, identity, results, phase, control_pid=None):
    if os.environ.get('FAST_RUNTIME_CHECKPOINTS') != '1':
        return
    assert phase in ('bootstrap', 'frontend')
    report = Path(report)
    control_pid = control_pid or os.getpid()
    assert process_start(control_pid)
    owner = validate_owner(report)
    assert identity['source'] == read(report / 'source.json')
    checkpoint = report / ('fast-' + phase + '-checkpoint.json')
    publish(checkpoint, dict(phase=phase, binding=owner['binding'],
        controllerOwnerSHA256=digest(report / 'fast-control-owner.json'),
        originalControlPid=control_pid, originalControlStart=process_start(control_pid),
        originalResultsSoFar=results, originalSourceBeforeSHA256=digest(report / 'fast-source-before.json'),
        recordedUnixSeconds=time.time(), originalJob240MinutesStillBoundsTheWholeSequence=True,
        noProductRuntimeOrWholeGoalQualification=True))
    expected = dict(phase=phase, binding=owner['binding'], checkpointSHA256=digest(checkpoint))
    acknowledgment = report / ('fast-' + phase + '-ack.json')
    while not acknowledgment.exists():
        assert process_start(owner['pid']) == owner['start'], 'Checkpoint supervisor ended'
        time.sleep(0.2)
    assert read(acknowledgment) == expected, 'Checkpoint acknowledgment identity mismatch'
