"""Capture native V4 counters from actual candidate node startups.

This does not run or qualify the three-round resource matrix. Original
installation, ownership, session identity, and native sampler checks are reused.
"""
import datetime
import ctypes
import threading
import traceback
import http.client
import importlib.util
import json
import os
from pathlib import Path
import platform
import select
import shutil
import socket
import sys
import time


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def main():
    assert sys.platform == 'darwin' and platform.machine() == 'arm64'
    assert os.environ['RUNNER_ENVIRONMENT'] == 'github-hosted'
    assert os.environ['RUNNER_ARCH'] == 'ARM64'
    assert not any(n in os.environ for n in ('RUST_MIN_STACK', 'TOKIO_WORKER_THREADS', 'MALLOC_CONF', 'MALLOC_ARENA_MAX'))
    os.umask(0o077)
    sys.dont_write_bytecode = True
    package = Path(os.environ['RUNNER_TEMP']) / 'source-package'
    driver = load('original_matrix', package / 'mac-resource-matrix.py')
    sampler = load('original_sampler', package / 'mac-resource-sample.py')
    config = json.loads((package / 'mac-resource-matrix.json').read_text())
    admission = json.loads((package / 'mac-resource-matrix-admission.json').read_text())
    assert admission['ready'] and admission['allOriginalLinuxFieldAcceptanceStillRequired']
    assert admission['actualCurrentCandidateLargePackageOnT1Verified']
    assert admission['actualNative64ShortControlChildrenAndReferenceAndGuiRetirementIndependentlyVerified']
    assert driver.digest(package / 'mac-resource-observer.py') == config['originalNativeObserverSHA256']
    root = driver.private(Path(os.environ['RUNNER_TEMP']) / 'mac-node-counter-run')
    report = driver.private(Path(os.environ['RUNNER_TEMP']) / 'mac-node-counter-evidence')
    home, run, tmp = [driver.private(root / name) for name in ('control-home', 'control-run', 'control-tmp')]
    environment = dict(os.environ, HOME=str(home), KHOR_HOME=str(home / 'store'),
        KHOR_RUNTIME_DIR=str(run), XDG_RUNTIME_DIR=str(run), TMPDIR=str(tmp))
    environment.pop('GH_TOKEN', None)
    environment.pop('GITHUB_TOKEN', None)
    commands = driver.Commands(report, environment)
    result = dict(runId=os.environ['GITHUB_RUN_ID'], diagnosticOnly=True,
        sourceUnchanged=True, fullMacResourceMatrixQualified=False, wholeGoalComplete=False)
    installer = fixture = None
    raw_stream = None
    original_usage = sampler.native.usage
    try:
        assert int(commands.run('physical-memory', ['sysctl', '-n', 'hw.memsize'])) >= 7 * 2**30
        assert shutil.disk_usage(root).free >= 20 * 2**30
        source = json.loads((package / 'source.json').read_text())
        assert source['snapshot_commit'] == os.environ['EXPECTED_SNAPSHOT']
        assert source['base_commit'] == config['expectedSource'] and source['tree'] == config['expectedTree'] and not source['dirty']
        product = root / 'source'
        commands.run('source-clone', ['git', 'clone', '--no-hardlinks', package / 'source.git', product])
        assert commands.run('source-tree', ['git', '-C', product, 'rev-parse', 'HEAD^{tree}']).strip() == source['tree']
        assert not commands.run('source-clean-before', ['git', '-C', product, 'status', '--porcelain']).strip()
        quit_app = driver.sdk_tools(package, root, report, commands)
        versions = driver.packages(config, root, report)
        installer = driver.Installer(commands, product, root, report, versions)
        gui, metadata = installer.install('candidate')
        workspace = driver.private(root / 'workspace')
        seed = driver.private(root / 'initial-data')
        dot = driver.private(seed / '.khor')
        (dot / 'relays.json').write_text('{"relays":[{"url":"http://127.0.0.1:9"}],"only_mine":true}\n')
        rows, trials, active_trial = [], [], [0]
        raw_lock = threading.Lock()
        raw_stream = (report / 'raw-native-v4.jsonl').open('x')
        def logged_usage(pid):
            value = original_usage(pid)
            assert ctypes.sizeof(value) == 296
            raw = ctypes.string_at(ctypes.byref(value), ctypes.sizeof(value))
            row = dict(trial=active_trial[0], monotonic=time.monotonic(), pid=pid,
                startAbstime=int(value.started), physicalFootprintBytes=int(value.footprint),
                lifetimePeakBytes=int(value.lifetime_peak), rawV4Hex=raw.hex())
            with raw_lock:
                rows.append(row)
                raw_stream.write(json.dumps(row) + '\n')
                raw_stream.flush()
            # Return the unmodified original kernel structure to every original
            # identity and peak assertion. This is observation, not a workaround.
            return value
        sampler.native.usage = logged_usage
        for trial in range(1, 13):
            active_trial[0] = trial
            label = 'candidate-node-counter-%02d' % trial
            record = dict(trial=trial, originalAssertionsUnchanged=True)
            fixture = driver.Fixture(label, 'candidate', seed, root, workspace, report,
                commands, sampler, config['protocol'], gui, metadata, quit_app)
            try:
                fixture.serve(True)
                fixture.sampler.wait(1)
                record['originalBindAndSamplerPassed'] = True
            except BaseException as error:
                record.update(errorClass=type(error).__name__, error=str(error),
                    traceback=traceback.format_exc(), samplerError=fixture.sampler.error,
                    samplerErrorTraceback=fixture.sampler.error_traceback)
            try:
                owner = fixture.owner()
                pid = owner['pid']
                executable = sampler.native.executable(pid)
                assert driver.digest(Path(executable)) == metadata['node']['sha256']
                record.update(owner=owner, actualNodeExecutable=executable,
                    actualNodeExecutableSHA256=metadata['node']['sha256'])
                # Preserve a short sequence of actual V4 structures from the
                # same published process after the original observer result.
                for _ in range(100):
                    logged_usage(pid)
                    time.sleep(.01)
                observed = [r for r in rows if r['trial'] == trial and r['pid'] == pid]
                assert observed and len({r['startAbstime'] for r in observed}) == 1
                record['nodeStartAbstime'] = observed[0]['startAbstime']
                record['actualNodeRawSnapshots'] = len(observed)
                record['actualNodePeakBelowCurrentSnapshots'] = sum(r['lifetimePeakBytes'] < r['physicalFootprintBytes'] for r in observed)
            finally:
                try:
                    if 'errorClass' in record:
                        fixture.abort()
                        record['failedFixtureNormallyQualified'] = False
                    else:
                        fixture.close()
                        record['normalFixtureRetirementPassed'] = True
                except BaseException as cleanup_error:
                    record.update(cleanupErrorClass=type(cleanup_error).__name__,
                        cleanupError=str(cleanup_error), cleanupTraceback=traceback.format_exc())
                trials.append(record)
                driver.save(report / (label + '-result.json'), record)
            if 'errorClass' in record or 'cleanupErrorClass' in record:
                break
        sampler.native.usage = original_usage
        raw_stream.close()
        raw_stream = None
        result.update(source=source, trials=trials, actualRawSnapshotCount=len(rows),
            actualOwnedNodePeakBelowCurrentSnapshots=sum(t.get('actualNodePeakBelowCurrentSnapshots', 0) for t in trials),
            originalNativeIdentityPeakAssertionsAndAllSamplerRulesUnchanged=True,
            rawV4IsOriginalUnmodifiedKernelStructure=True,
            diagnosticAssertionsDoNotGrantResourceOrLifecycleAcceptance=True)
        installer.remove()
        assert not commands.run('source-clean-after', ['git', '-C', product, 'status', '--porcelain']).strip()
        result['exit'] = 0
    except BaseException as error:
        result.update(exit=1, errorClass=type(error).__name__, error=str(error))
        if fixture and not fixture.closed:
            fixture.abort()
        raise
    finally:
        sampler.native.usage = original_usage
        if raw_stream is not None:
            raw_stream.close()
        result['commands'] = commands.rows
        result['utc'] = datetime.datetime.now(datetime.timezone.utc).isoformat()
        driver.save(report / 'node-counter-diagnostic.json', result)


if __name__ == '__main__':
    main()
