"""Diagnose an idle HTTP connection on the original installed candidate.

This does not run or qualify the three-round resource matrix. Original
installation, ownership, session identity, and native sampler checks are reused.
"""
import datetime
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
    root = driver.private(Path(os.environ['RUNNER_TEMP']) / 'mac-connection-run')
    report = driver.private(Path(os.environ['RUNNER_TEMP']) / 'mac-connection-evidence')
    home, run, tmp = [driver.private(root / name) for name in ('control-home', 'control-run', 'control-tmp')]
    environment = dict(os.environ, HOME=str(home), KHOR_HOME=str(home / 'store'),
        KHOR_RUNTIME_DIR=str(run), XDG_RUNTIME_DIR=str(run), TMPDIR=str(tmp))
    environment.pop('GH_TOKEN', None)
    environment.pop('GITHUB_TOKEN', None)
    commands = driver.Commands(report, environment)
    result = dict(runId=os.environ['GITHUB_RUN_ID'], diagnosticOnly=True,
        sourceUnchanged=True, fullMacResourceMatrixQualified=False, wholeGoalComplete=False)
    installer = fixture = None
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
        fixture = driver.Fixture('candidate-connection', 'candidate', seed, root, workspace, report,
            commands, sampler, config['protocol'], gui, metadata, quit_app)
        fixture.serve(True)
        fixture.open_shell()
        fixture.attach()
        fixture.assert_work()
        original = dict(node=fixture.node, host=fixture.host, child=fixture.child,
            generation=fixture.generation, owner=fixture.original_owner)
        sock = fixture.connection_socket
        endpoints = dict(local=list(sock.getsockname()), peer=list(sock.getpeername()))
        started = time.monotonic()
        readable = []
        # MSG_PEEK observes a FIN or response without consuming it or sending a
        # heartbeat. Reproduce the original full window, below the 180s view TTL.
        while time.monotonic() - started < 121:
            fixture.sampler.check()
            if not readable and select.select([sock], [], [], 0)[0]:
                prefix = sock.recv(256, socket.MSG_PEEK)
                readable.append(dict(elapsedSeconds=time.monotonic()-started,
                    eof=prefix == b'', responsePrefix=prefix.decode('ascii', errors='replace')))
            time.sleep(.2)
        result['idle'] = dict(seconds=time.monotonic()-started, firstReadable=readable, endpoints=endpoints)
        try:
            fixture.api('sessions', by='recent')
        except (OSError, http.client.HTTPException, AssertionError) as error:
            result['idle']['requestErrorClass'] = type(error).__name__
            result['idle']['requestErrno'] = getattr(error, 'errno', None)
        else:
            result['idle']['requestSucceeded'] = True
        # This explicit, recorded diagnostic reconnection is never a matrix
        # recovery. It checks whether the same node and original PTY still work.
        fixture.connection.close()
        fixture.connection = http.client.HTTPConnection('127.0.0.1', fixture.port, timeout=8)
        fixture.connection.connect()
        fixture.connection_socket = fixture.connection.sock
        fixture.assert_work()
        recovery = fixture.echo()
        assert original == dict(node=fixture.node, host=fixture.host, child=fixture.child,
            generation=fixture.generation, owner=fixture.original_owner)
        active_socket = fixture.connection_socket
        pulses = []
        started = time.monotonic()
        while time.monotonic() - started < 32:
            fixture.assert_work()
            fixture.api('term_stream', id=fixture.session, lease=fixture.lease, since=fixture.cursor)
            assert fixture.connection.sock is active_socket
            pulses.append(time.monotonic()-started)
            fixture.sampler.wait(4)
        assert len(pulses) >= 8 and pulses[-1] >= 28
        result.update(source=source, original=original,
            explicitDiagnosticReconnectOnly=True, originalPtyEchoAfterReconnect=recovery,
            activeConnection=dict(pulseElapsedSeconds=pulses, sameSocket=True,
                finalEcho=fixture.echo()), actualNodeHostChildGenerationAndOwnerUnchanged=True,
            noResourceOrGuiLifecycleAcceptanceFromThisDiagnostic=True)
        fixture.close()
        installer.remove()
        assert not commands.run('source-clean-after', ['git', '-C', product, 'status', '--porcelain']).strip()
        result['exit'] = 0
    except BaseException as error:
        result.update(exit=1, errorClass=type(error).__name__, error=str(error))
        if fixture and not fixture.closed:
            fixture.abort()
        raise
    finally:
        result['commands'] = commands.rows
        result['utc'] = datetime.datetime.now(datetime.timezone.utc).isoformat()
        driver.save(report / 'connection-diagnostic.json', result)


if __name__ == '__main__':
    main()
