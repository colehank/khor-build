"""Exercise actual foreground exit semantics with one frozen Khor MSI payload.

The console helper is separately qualified on native owned Python processes.
All Khor operations, session hosts, PTY echoes and ACP replies remain real.
"""
from pathlib import Path
import importlib.util
import json
import os
import runpy
import subprocess
import sys
import time
import traceback
import uuid

CONTROL = Path(__file__).resolve().parent
PREFIX = 'runtime-windows-current-resident-foreground'
PRIVATE = Path(os.environ['RUNNER_TEMP']) / (PREFIX + '-private')
REPORT = Path(os.environ['RUNNER_TEMP']) / (PREFIX + '-evidence')
spec = importlib.util.spec_from_file_location('frozen_current_resident_fixture',
    CONTROL / 'windows-current-resident-cold-hot.py')
cold = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cold)
# These are private test paths only. The original package/source verifier and
# all product functions, protocol replies, assertions and budgets are intact.
cold.PREFIX, cold.PRIVATE, cold.REPORT, cold.SOURCE = PREFIX, PRIVATE, REPORT, PRIVATE / 'source'
HELPER = CONTROL / 'windows-owned-console-action.py'
Api = runpy.run_path(str(HELPER))['Api']


def write(path, value):
    with Path(path).open('x', encoding='utf-8') as stream:
        json.dump(value, stream, indent=2)
        stream.write('\n')


def controls():
    result = cold.control_inputs()
    for path in [Path(__file__), HELPER]:
        result[path.name] = cold.digest(path)
    assert len(result) == 7
    return result


def continuity(fixture, pair):
    assert fixture.host_info(pair['terminal']) == pair['terminalHost']
    assert fixture.host_info(pair['dialog']) == pair['dialogHost']
    assert fixture.generation(pair['terminal']) == pair['generation']


def deliver(fixture, client, target, action, pair, keeper, node, report):
    protected = set(fixture.protected)
    protected.update(row['pid'] for row in [keeper, node, *pair['terminalHost'], *pair['dialogHost']])
    assert target['pid'] not in protected
    api = Api()
    plan = dict(schema=1, nonce=uuid.uuid4().hex, action=action, privateRoot=str(PRIVATE),
        kind='owned-khor-foreground', target=target, spawner=api.identity(os.getpid(), False),
        protectedPids=sorted(protected), helperSHA256=cold.digest(HELPER))
    assert os.getpid() in protected and fixture.canary.pid in protected
    plan_path = fixture.root / 'foreground-console-plan.json'
    output = fixture.root / 'foreground-console-result.json'
    write(plan_path, plan)
    log = (fixture.root / 'console-helper.private.log').open('xb')
    fixture.logs.append(log)
    command = [sys.executable, '-B', '-S', str(HELPER), str(plan_path), str(output)]
    helper = subprocess.Popen(command, cwd=fixture.home, env=fixture.env,
        stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT,
        creationflags=subprocess.DETACHED_PROCESS | subprocess.CREATE_NEW_PROCESS_GROUP)
    helper_identity = fixture.adopt(fixture.identity(helper.pid, physical=False))
    try:
        assert helper.wait(timeout=20) == 0
    except subprocess.TimeoutExpired:
        fixture.stop(helper_identity)
        helper.wait(timeout=10)
        raise
    result = json.loads(output.read_text())
    write(report / 'console-action-plan.json', plan)
    write(report / 'console-action-result.json', result)
    assert result['exit'] == 0 and result['nonce'] == plan['nonce']
    assert result['helperPid'] == helper.pid and result['targetBefore'] == target
    assert result['helperSHA256'] == plan['helperSHA256']
    assert result['helperStartedDetached'] and result['helperEndedDetached']
    assert result['exactOwnedTargetAndSpawnerBirthVerified'] and result['noProtectedProcessAttached']
    assert set(result['consoleMembersBefore']) == {client.pid, helper.pid}
    assert not (set(result['consoleMembersBefore']) & protected)
    if action == 'console_close':
        assert result['helperDetachedBeforeWindowClose']
    else:
        assert result['actualConsoleControlEvent'] == (0 if action == 'ctrl_c' else 1)
    fixture.record('exact_owned_foreground_console_action', action=action, result=result,
        helperPid=helper.pid, helperBirth=helper_identity['birth'], helperExit=helper.returncode)
    return result


def native_cases():
    spec = importlib.util.spec_from_file_location('original_foreground_live_fixture',
        CONTROL / 'runtime-windows-live-fixture.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    rows = []
    for action in ['ctrl_c', 'ctrl_break', 'console_close', 'client_exit']:
        fixture = None
        row = dict(action=action, exit=1, noMsiTransactionOrProductBuild=True, wholeGoalComplete=False)
        parent, report = PRIVATE / action, REPORT / action
        parent.mkdir(mode=0o700)
        report.mkdir(mode=0o700)
        os.environ.update(UPGRADE_PRIVATE=str(parent), REPORT_DIR=str(report))
        try:
            fixture = module.Fixture(cold.SOURCE / 'scripts/check-desktop-installer.py')
            fixture.program = PRIVATE / 'selected/khor.exe'
            fixture.env['KHOR_RUNTIME_INSTALL_SOURCE'] = str(fixture.program)
            package = Path(os.environ['RUNNER_TEMP']) / 'current-resident-frozen-package'
            os.environ['MSI_LIVE_STUB'] = str(package / cold.CONFIG['members'][2]['name'])
            fixture.store.mkdir(mode=0o700, exist_ok=True)
            (fixture.store / 'relays.json').write_text('{"relays":[],"only_mine":true}\n', encoding='utf-8')
            client = fixture.launch('foreground-' + action)
            node = fixture.resident(cold.CONFIG['currentServerSHA256'], dedicated=True)
            initial = cold.product_processes(fixture)
            assert len(initial['privateKeepers']) == len(initial['nodes']) == 1
            keeper = initial['privateKeepers'][0]
            assert initial['nodes'][0] == node
            target = fixture.same(fixture.identity(client.pid))
            assert target['sha256'] == cold.CONFIG['currentCliSHA256']
            assert initial['parentByPid'][node['pid']] == keeper['pid']
            assert initial['parentByPid'][keeper['pid']] == target['pid']
            assert len({target['pid'], keeper['pid'], node['pid']}) == 3
            receipt = fixture.store / 'serve.pid'
            registration = receipt.read_text()
            assert int(registration.strip()) == keeper['pid']
            fixture.client = fixture.browser()
            pair = fixture.open_pair('foreground-' + action)
            chat = fixture.chat(fixture.client, pair['dialog'])
            ask = fixture.pending(fixture.client, chat, 'foreground-' + action)
            continuity(fixture, pair)
            row.update(originalClient=target, originalKeeper=keeper, originalNode=node,
                initialProcesses=initial, originalPair=pair, originalServePid=registration,
                pendingAsk=ask, shutdownObservationBudgetSeconds=30)
            fixture.record('foreground_original_work_ready', **row)
            began = time.monotonic()
            if action == 'client_exit':
                fixture.stop(target)
                row['onlyExactOwnedClientTerminated'] = True
            else:
                row['consoleDelivery'] = deliver(fixture, client, target, action, pair, keeper, node, report)
            explicit_stop = action in ['ctrl_c', 'ctrl_break']
            if explicit_stop:
                # A single observation deadline includes event-helper time.
                deadline = began + 30
                while time.monotonic() < deadline:
                    if all(fixture.identity(record['pid'], physical=False) is None
                           for record in [target, keeper, node]):
                        break
                    time.sleep(.05)
                else:
                    raise TimeoutError('Explicit foreground interrupt did not stop client, keeper and node')
                assert client.wait(timeout=max(.1, deadline - time.monotonic())) == 0
                row['explicitStopSeconds'] = time.monotonic() - began
                # Read host identities directly while the node is absent.
                for record in pair['terminalHost'] + pair['dialogHost']:
                    fixture.same(record)
                time.sleep(2)
                assert not cold.product_processes(fixture)['privateKeepers']
                assert not cold.product_processes(fixture)['nodes']
                assert fixture.host_info(pair['terminal']) == pair['terminalHost']
                assert fixture.host_info(pair['dialog']) == pair['dialogHost']
                replacement = fixture.launch('foreground-explicit-restart-' + action)
                new_node = fixture.resident(cold.CONFIG['currentServerSHA256'], dedicated=True)
                after = cold.product_processes(fixture)
                assert len(after['privateKeepers']) == len(after['nodes']) == 1
                assert after['nodes'][0] == new_node
                assert new_node['pid'] != node['pid'] or new_node['birth'] != node['birth']
                assert after['privateKeepers'][0]['pid'] != keeper['pid'] or after['privateKeepers'][0]['birth'] != keeper['birth']
                assert replacement.poll() is None
                row.update(explicitStopPreservedBothHostsAndChildren=True,
                    manualRestartClient=fixture.same(fixture.owned[replacement.pid], physical=False),
                    manualRestartNode=new_node, afterManualRestartProcesses=after)
            else:
                client.wait(timeout=15)
                assert fixture.identity(target['pid'], physical=False) is None
                snapshots = []
                for _ in range(3):
                    fixture.same(keeper)
                    fixture.same(node)
                    assert receipt.read_text() == registration
                    actual = cold.product_processes(fixture)
                    assert actual['privateKeepers'] == [keeper] and actual['nodes'] == [node]
                    snapshots.append(dict(elapsedSeconds=time.monotonic() - began, processes=actual))
                    time.sleep(1)
                assert fixture.resident(cold.CONFIG['currentServerSHA256'], dedicated=True) == node
                row.update(detachPreservedOriginalKeeperNodeAndRegistration=True,
                           detachSnapshots=snapshots, originalClientExit=client.returncode)
            # A fresh browser and fresh attachments must reach the same actual
            # hosts after the event, including the already pending approval.
            fixture.client = fixture.browser()
            continuity(fixture, pair)
            with fixture.client.attach(pair['terminal']) as view:
                fixture.echo(fixture.client, view, 'AfterForeground' + action)
            fresh_chat = fixture.chat(fixture.client, pair['dialog'])
            approval = fixture.finish(fixture.client, fresh_chat, ask)
            continuity(fixture, pair)
            row.update(exit=0, afterEventRealPtyEchoPassed=True,
                sameHostsChildrenAndPtyGenerationRejoined=True, pendingApprovalProcessedOnce=approval,
                eventAndRejoinSeconds=time.monotonic() - began)
            fixture.record('foreground_lifecycle_and_original_work_verified', **row)
        except BaseException as error:
            row.update(errorType=type(error).__name__, stack=traceback.format_tb(error.__traceback__))
        finally:
            errors = []
            if fixture is not None:
                try:
                    cold.product_processes(fixture)
                except BaseException as error:
                    errors.append(cold.cleanup_error('record_owned_product_descendants', error, fixture))
                for _, record in fixture.keepers:
                    try:
                        fixture.stop(record)
                    except BaseException as error:
                        errors.append(cold.cleanup_error('stop_foreground_client', error, fixture))
                fixture.program = None
                try:
                    fixture.close()
                except BaseException as error:
                    errors.append(cold.cleanup_error('owned_close', error, fixture))
            row['ownedCleanupPassed'] = fixture is not None and not errors
            if errors:
                row.update(exit=1, cleanupErrors=errors)
            rows.append(row)
            write(report / 'foreground-result.json', row)
    os.environ.update(UPGRADE_PRIVATE=str(PRIVATE), REPORT_DIR=str(REPORT))
    value = dict(exit=0 if all(row['exit'] == 0 for row in rows) else 1, cases=rows,
        allFourRealKhorForegroundCasesRequired=True, noMsiTransactionOrProductBuild=True, wholeGoalComplete=False)
    write(REPORT / 'foreground-results.json', value)
    return value['exit']


if __name__ == '__main__':
    if sys.argv[1:] == ['--native-case']:
        raise SystemExit(native_cases())
    before = cold.prepare()
    controls_before = controls()
    startup = subprocess.STARTUPINFO()
    startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
    startup.wShowWindow = subprocess.SW_HIDE
    with (PRIVATE / 'controller.stdout.private').open('xb') as out, (PRIVATE / 'controller.stderr.private').open('xb') as err:
        child = subprocess.Popen([sys.executable, '-B', '-S', str(Path(__file__).resolve()), '--native-case'],
            stdin=subprocess.DEVNULL, stdout=out, stderr=err,
            creationflags=subprocess.CREATE_NEW_CONSOLE, startupinfo=startup)
        child_birth = cold.birth(child._handle)
        try:
            code = child.wait(timeout=600)
        except subprocess.TimeoutExpired:
            assert cold.birth(child._handle) == child_birth
            child.kill()
            child.wait(timeout=15)
            code = 124
    after = cold.source_inventory()
    controls_after = controls()
    write(REPORT / 'source-after.json', after)
    write(REPORT / 'control-before.json', controls_before)
    write(REPORT / 'control-after.json', controls_after)
    assert before == after and controls_before == controls_after
    write(REPORT / 'controller-result.json', dict(exit=code, pid=child.pid, birth=child_birth,
        timeoutSeconds=600, sourceUnchanged=True, actualSevenConsumedControlsUnchanged=True,
        defaultStacks=True, noCompilerOrMsiTransaction=True, wholeGoalComplete=False))
    raise SystemExit(code)
