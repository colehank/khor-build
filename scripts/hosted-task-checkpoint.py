"""Wait for or acknowledge one exact checkpoint; never start or retry a control."""
import os
from pathlib import Path
import sys
import time

from hosted_checkpoints import digest, process_start, publish, read, validate_owner

report = Path(sys.argv[1]).resolve(strict=True)
operation, phase = sys.argv[2:]
assert operation in ('wait', 'resume') and phase in ('bootstrap', 'frontend', 'terminal')
started = time.monotonic()
while not (report / 'fast-control-owner.json').exists():
    assert operation == 'wait' and time.monotonic() - started < 30, 'No checkpoint supervisor receipt'
    time.sleep(0.1)
owner = validate_owner(report)
checkpoint = report / ('fast-' + phase + '-checkpoint.json')
if operation == 'resume':
    assert phase != 'terminal' and process_start(owner['pid']) == owner['start']
    receipt = read(checkpoint)
    assert receipt['phase'] == phase and receipt['binding'] == owner['binding']
    assert receipt['controllerOwnerSHA256'] == digest(report / 'fast-control-owner.json')
    publish(report / ('fast-' + phase + '-ack.json'), dict(phase=phase, binding=owner['binding'],
        checkpointSHA256=digest(checkpoint)))
else:
    while True:
        terminal = report / 'fast-control-terminal.json'
        if terminal.exists():
            value = read(terminal)
            assert value['owner'] == owner
            assert value['exit'] == 0 and value['error'] is None, value
            assert phase == 'terminal', 'Original control ended before the requested checkpoint'
            for expected_phase in ('bootstrap', 'frontend'):
                earlier = report / ('fast-' + expected_phase + '-checkpoint.json')
                assert read(report / ('fast-' + expected_phase + '-ack.json')) == dict(
                    phase=expected_phase, binding=owner['binding'], checkpointSHA256=digest(earlier))
            break
        assert process_start(owner['pid']) == owner['start'], 'Original supervisor disappeared; inspect the same handle'
        if checkpoint.exists():
            value = read(checkpoint)
            assert phase != 'terminal' and value['phase'] == phase and value['binding'] == owner['binding']
            assert value['controllerOwnerSHA256'] == digest(report / 'fast-control-owner.json')
            break
        time.sleep(0.2)
print(operation, phase, 'observed; no control restart', flush=True)
