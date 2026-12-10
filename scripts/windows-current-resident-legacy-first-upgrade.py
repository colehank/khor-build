"""Observe the actual official legacy keeper first upgrading to this package.

The official legacy keeper starts once. A real MSI upgrade must select the
+dedicated node and current private keeper while preserving old durable work.
+First-upgrade failed-boot rollback and resource gates remain separate.
"""
from pathlib import Path
import importlib.util
import json
import os
import shutil
import socket
import subprocess
import sys
import time
import traceback
import types
import urllib.request
import uuid

CONTROL = Path(__file__).resolve().parent
PREFIX = 'runtime-windows-current-resident-legacy-move-first-diagnostic'
PRIVATE = Path(os.environ['RUNNER_TEMP']) / (PREFIX + '-private')
REPORT = Path(os.environ['RUNNER_TEMP']) / (PREFIX + '-evidence')
spec = importlib.util.spec_from_file_location('original_current_msi_source_fixture',
    CONTROL / 'windows-current-resident-cold-hot.py')
cold = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cold)
cold.PREFIX, cold.PRIVATE, cold.REPORT, cold.SOURCE = PREFIX, PRIVATE, REPORT, PRIVATE / 'source'


def write(path, value):
    with Path(path).open('x', encoding='utf-8') as stream:
        json.dump(value, stream, indent=2)
        stream.write('\n')


def controls():
    result = cold.control_inputs()
    result[Path(__file__).name] = cold.digest(__file__)
    result['windows-msi-upgrade-sequence-transform.py'] = cold.digest(CONTROL / 'windows-msi-upgrade-sequence-transform.py')
    result['windows-msi-move-first-transform.py'] = cold.digest(CONTROL / 'windows-msi-move-first-transform.py')
    assert len(result) == 8
    return result


def download_baseline():
    folder = PRIVATE / 'baseline'
    folder.mkdir(mode=0o700)
    for pin in cold.CONFIG['baselineAssets']:
        assert Path(pin['name']).name == pin['name'] and pin['url'].startswith(
            'https://github.com/colehank/khor/releases/download/' + cold.CONFIG['baselineTag'] + '/')
        path = folder / pin['name']
        request = urllib.request.Request(pin['url'], headers={'User-Agent': 'Khor native MSI acceptance'})
        with urllib.request.urlopen(request, timeout=60) as response, path.open('xb') as stream:
            shutil.copyfileobj(response, stream, 1024 * 1024)
            stream.flush()
            os.fsync(stream.fileno())
        assert path.stat().st_size == pin['bytes'] and cold.digest(path) == pin['sha256']
    write(REPORT / 'baseline-physical-inputs.json', dict(assets=cold.CONFIG['baselineAssets'],
        tag=cold.CONFIG['baselineTag'], source=cold.CONFIG['baselineSource'],
        noNewSignatureVerificationClaim=True))


def discover(fixture):
    parents = fixture.process_parents()
    roots = {process.pid for process, _ in fixture.keepers}
    for process, _ in fixture.keepers:
        assert cold.birth(process._handle) == fixture.owned[process.pid]['birth']
    descendants = set(roots)
    while True:
        expanded = descendants | {pid for pid, parent in parents.items() if parent in descendants}
        if expanded == descendants:
            break
        descendants = expanded
    rows = []
    runtime = (fixture.root / 'runtime').resolve()
    for pid in sorted(descendants - roots):
        observed = fixture.identity(pid, physical=False)
        if observed is None:
            continue
        path = Path(observed['image']).resolve()
        if not path.is_relative_to(runtime) or path.name.lower() not in ['khor.exe', 'khor-server.exe']:
            continue
        row = fixture.identity(pid)
        if row is None:
            continue
        assert row['birth'] == observed['birth'] and row['sha256'] in fixture.config['permittedResidentSHA256']
        fixture.adopt(row)
        rows.append(row)
    return rows


def original_work_alive(fixture, pair, producer):
    for row in pair['terminalHost'] + pair['dialogHost'] + [producer]:
        fixture.same(row)


def continuity(fixture, pair, producer):
    original_work_alive(fixture, pair, producer)
    assert fixture.host_info(pair['terminal']) == pair['terminalHost']
    assert fixture.host_info(pair['dialog']) == pair['dialogHost']
    assert fixture.generation(pair['terminal']) == pair['generation']


def upgraded_runtime(fixture, legacy_owner):
    """Read actual readiness and process roles; never start or stop a process."""
    def ready():
        try:
            endpoint = json.loads((fixture.store / 'endpoint.json').read_text())
            if endpoint.get('ipc_cookie'):
                fixture.secrets.add(endpoint['ipc_cookie'])
            node = fixture.identity(endpoint['pid'])
            if node is None or node['sha256'] not in {
                    cold.CONFIG['currentCliSHA256'], cold.CONFIG['currentServerSHA256']}:
                return None
            assert Path(node['image']).resolve().is_relative_to(fixture.root.resolve())
            socket.create_connection(('127.0.0.1', endpoint['ipc_port']), timeout=0.25).close()
            socket.create_connection(('127.0.0.1', fixture.port), timeout=0.25).close()
            parents = fixture.process_parents()
            owner = fixture.identity(parents[node['pid']], physical=False)
            if owner is None:
                return None
            if owner['pid'] == legacy_owner['pid']:
                # MSI can replace the named installed file while this retained
                # Popen/FILETIME still identifies the original executing image.
                # A post-upgrade file hash cannot relabel that old process.
                assert owner['birth'] == legacy_owner['birth']
                mode = 'original_legacy_foreground_keeper'
            else:
                physical_owner = fixture.identity(owner['pid'])
                if physical_owner is None:
                    return None
                assert physical_owner['birth'] == owner['birth']
                assert Path(physical_owner['image']).resolve() == Path(owner['image']).resolve()
                owner = physical_owner
                assert Path(owner['image']).resolve().is_relative_to((fixture.root / 'runtime').resolve())
                assert Path(owner['image']).name.lower() == 'khor.exe'
                assert owner['sha256'] == cold.CONFIG['currentCliSHA256']
                mode = 'current_private_keeper'
            assert int((fixture.store / 'serve.pid').read_text()) == owner['pid']
            assert fixture.process_parents().get(node['pid']) == owner['pid']
            fixture.same(node)
            fixture.same(owner, physical=mode == 'current_private_keeper')
            fixture.adopt(node)
            fixture.adopt(owner)
            return dict(node=node, owner=owner, ownerMode=mode,
                        sourceVerifiedDedicatedNode=(node['sha256'] == cold.CONFIG['currentServerSHA256']
                            and Path(node['image']).name.lower() == 'khor-server.exe'),
                        recordedKeeperPid=owner['pid'], realPrivateIpcAndWebListening=True,
                        originalKeeperSourceAtSpawn=cold.CONFIG['baselineSource'],
                        originalKeeperPhysicalShaAtSpawn=cold.CONFIG['oldCliSHA256'],
                        replacedNamedFileHashDoesNotRelabelOriginalExecutingProcess=True)
        except (FileNotFoundError, KeyError, ValueError, ConnectionError, TimeoutError):
            return None
    return fixture.wait_for(ready, 'actual selected runtime after first native upgrade', 85)


def legacy_observation(fixture, entry, original_owner, original_node):
    """Observe retained identities even when MSI has removed their named files."""
    def process_state(original):
        result = dict(pid=original['pid'], birth=original['birth'])
        try:
            actual = fixture.identity(original['pid'], physical=False)
            result.update(alive=actual is not None,
                          sameBirth=actual is not None and actual['birth'] == original['birth'],
                          observed=actual)
        except OSError as error:
            result.update(observationError=type(error).__name__, winerror=getattr(error, 'winerror', None))
        return result
    result = dict(legacyEntryPid=entry.pid, legacyEntryBirth=cold.birth(entry._handle),
                  legacyEntryExit=entry.poll(), keeper=process_state(original_owner),
                  originalResident=process_state(original_node), mutableExecutableNotRead=True)
    try:
        result['registeredKeeperPid'] = int((fixture.store / 'serve.pid').read_text())
    except (OSError, ValueError) as error:
        result['receiptObservationError'] = type(error).__name__
    return result


def native_case():
    fixture = None
    installed = None
    checker = None
    result = dict(exit=1, source=cold.CONFIG['source'], tree=cold.CONFIG['tree'],
        restartManagerDiagnosticOnly=True, notAnUnmodifiedInstallerAcceptance=True,
        initialTestServeLaunchCount=0, legacyFirstSuccessfulUpgradeQualified=False,
        firstUpgradeThirtySecondFailureRollbackQualified=False,
        formalSignedCandidateQualified=False, actualInstalledFileOpenBusyQualified=False,
        noProductBuild=True, wholeGoalComplete=False, transactions=[])
    try:
        for name, expected in cold.CONFIG['canonicalSourceSHA256'].items():
            assert cold.digest(cold.SOURCE / name) == expected
        sys.path.insert(0, str(cold.SOURCE / 'scripts'))
        checker_path = cold.SOURCE / 'scripts/check-desktop-installer.py'
        spec = importlib.util.spec_from_file_location('unchanged_actual_native_installer', checker_path)
        checker = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(checker)
        assert checker.invoke_msi.__code__.co_filename == str(checker_path)
        assert checker.same_programs.__code__.co_filename == str(checker_path)
        package = Path(os.environ['RUNNER_TEMP']) / 'current-resident-frozen-package'
        candidate = PRIVATE / 'candidate' / cold.CONFIG['members'][0]['name']
        candidate.parent.mkdir(parents=True)
        shutil.copyfile(package / cold.CONFIG['members'][0]['name'], candidate)
        assert cold.digest(candidate) == cold.CONFIG['members'][0]['sha256']
        transform_spec = importlib.util.spec_from_file_location('owned_sequence_transform',
            CONTROL / 'windows-msi-move-first-transform.py')
        transform_module = importlib.util.module_from_spec(transform_spec)
        transform_spec.loader.exec_module(transform_module)
        upgrade_transform = transform_module.prepare_transform(candidate,
            cold.CONFIG['members'][0]['sha256'], PRIVATE / 'sequence-transform', REPORT)
        baseline = PRIVATE / 'baseline' / cold.CONFIG['baselineAssets'][0]['name']
        assert cold.digest(baseline) == cold.CONFIG['baselineAssets'][0]['sha256']
        folder = PRIVATE / 'Installed Khor'

        def transaction(action, package_path, label, destination=None):
            assert package_path.resolve().is_relative_to(PRIVATE.resolve())
            pin = cold.CONFIG['baselineAssets'][0] if package_path == baseline else cold.CONFIG['members'][0]
            assert package_path.stat().st_size == pin['bytes'] and cold.digest(package_path) == pin['sha256']
            captures = []
            def observed(frame, event, value):
                if event == 'return' and frame.f_code is subprocess.Popen.__init__.__code__:
                    process = frame.f_locals['self']
                    assert process.pid is not None and hasattr(process, '_handle')
                    captures.append(dict(pid=process.pid, birth=cold.birth(process._handle), argv=process.args))
            assert sys.getprofile() is None
            began = time.monotonic()
            sys.setprofile(observed)
            try:
                if label == 'first-real-native-upgrade':
                    original_module = checker.subprocess
                    called = []
                    def diagnostic_run(command, **kwargs):
                        assert isinstance(command, str) and kwargs == dict(timeout=600)
                        assert 'MSIRESTARTMANAGERCONTROL' not in command and 'TRANSFORMS=' not in command
                        assert str(package_path) in command and action == '/i'
                        altered = command + ' MSIRESTARTMANAGERCONTROL=Disable TRANSFORMS="' + str(upgrade_transform) + '"'
                        called.append(altered)
                        return subprocess.run(altered, **kwargs)
                    checker.subprocess = types.SimpleNamespace(run=diagnostic_run)
                    try:
                        value = checker.invoke_msi(action, package_path, destination)
                    finally:
                        checker.subprocess = original_module
                    assert len(called) == 1
                else:
                    value = checker.invoke_msi(action, package_path, destination)
            finally:
                sys.setprofile(None)
            assert len(captures) == 1
            row = dict(label=label, action=action, exit=value.returncode,
                elapsedSeconds=time.monotonic() - began, packageSHA256=pin['sha256'],
                originalCanonicalInvokeMsi=True, actualProcess=captures[0])
            log = Path(os.environ['RUNNER_TEMP']) / 'khor-installer-logs' / (
                package_path.stem + ('.install.log' if action == '/i' else '.uninstall.log'))
            assert log.is_file()
            target = REPORT / (label + '.msi.log')
            with target.open('xb') as output, log.open('rb') as source:
                shutil.copyfileobj(source, output, 1024 * 1024)
            row['rawMsiLog'] = dict(name=target.name, bytes=target.stat().st_size, sha256=cold.digest(target))
            if label == 'first-real-native-upgrade':
                row.update(diagnosticOnlyMsiProperty=dict(MSIRESTARTMANAGERCONTROL='Disable', TRANSFORMS=str(upgrade_transform)),
                    onlyNativeQualifiedMoveFirstTransformAndRmArgumentsAdded=True, noAcceptanceQualification=True)
            result['transactions'].append(row)
            write(REPORT / (label + '.transaction.json'), row)
            assert value.returncode in [0, 3010], 'Real MSI transaction failed'

        def installed_source(source, dedicated, label):
            actual = checker.same_programs(folder, source, require_server=dedicated)
            cli = folder / 'khor.exe'
            assert cold.digest(cli) == (cold.CONFIG['currentCliSHA256'] if dedicated else cold.CONFIG['oldCliSHA256'])
            if dedicated:
                assert cold.digest(folder / 'khor-server.exe') == cold.CONFIG['currentServerSHA256']
                assert cold.digest(folder / 'khor-session-host.exe') == cold.CONFIG['currentHostSHA256']
            write(REPORT / (label + '.installed-source.json'), dict(actual=actual, source=source,
                dedicated=dedicated, physical={p.name: dict(bytes=p.stat().st_size, sha256=cold.digest(p))
                    for p in folder.iterdir() if p.name in ['khor.exe', 'khor-gui.exe', 'khor-server.exe', 'khor-session-host.exe']}))

        installed = baseline
        transaction('/i', baseline, 'initial-official-legacy-install', folder)
        installed_source(cold.CONFIG['baselineSource'], False, 'initial-official-legacy')
        spec = importlib.util.spec_from_file_location('original_legacy_first_work_fixture',
            CONTROL / 'runtime-windows-live-fixture.py')
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        fixture = module.Fixture(checker_path)
        fixture.program = folder / 'khor.exe'
        fixture.env['KHOR_RUNTIME_INSTALL_SOURCE'] = str(fixture.program)
        os.environ['MSI_LIVE_STUB'] = str(package / cold.CONFIG['members'][2]['name'])
        fixture.store.mkdir(mode=0o700, exist_ok=True)
        (fixture.store / 'relays.json').write_text('{"relays":[],"only_mine":true}\n', encoding='utf-8')
        legacy_entry = fixture.launch('official-legacy-first-upgrade')
        result['initialTestServeLaunchCount'] += 1
        old_node = fixture.resident(cold.CONFIG['oldCliSHA256'], dedicated=False)
        legacy_owner = fixture.same(fixture.keepers[0][1])
        assert legacy_entry.pid == legacy_owner['pid'] != old_node['pid']
        assert legacy_owner['sha256'] == cold.CONFIG['oldCliSHA256']
        assert cold.birth(legacy_entry._handle) == legacy_owner['birth']
        fixture.client = fixture.browser()
        pair = fixture.open_pair('legacy-first-original-official')
        for key in ['terminalHost', 'dialogHost']:
            assert pair[key][0]['sha256'] == cold.CONFIG['oldCliSHA256']
        nonce = uuid.uuid4().hex
        script, receipt = fixture.root / 'tick-producer.py', fixture.root / 'tick-producer.json'
        script.write_text('import json,os,time\nfrom pathlib import Path\n'
            + 'Path(' + repr(str(receipt)) + ').write_text(json.dumps(dict(pid=os.getpid(),nonce=' + repr(nonce) + ')))\n'
            + "for i in range(1200):\n print('WINDOWS_TICK:'+str(i),flush=True)\n time.sleep(1)\n", encoding='utf-8')
        with fixture.client.attach(pair['terminal']) as view:
            fixture.client.api('term_key', keys='start "" /b "' + sys.executable + '" -B -S "' + str(script) + '"\r', **view)
            tick = fixture.tick(fixture.client, view, -1)
        fixture.wait_for(lambda: True if receipt.exists() else None, 'owned producer receipt', 10)
        value = json.loads(receipt.read_text())
        assert value['nonce'] == nonce
        producer = fixture.adopt(fixture.identity(value['pid']))
        assert Path(producer['image']).resolve() == Path(sys.executable).resolve()
        chat = fixture.chat(fixture.client, pair['dialog'])
        ask = fixture.pending(fixture.client, chat, 'legacy-first-upgrade-pending')
        result.update(originalKeeper=legacy_owner, originalNode=old_node, originalPair=pair,
            originalProducer=producer, initialTick=tick)
        fixture.record('legacy_first_original_work_ready', keeper=legacy_owner, node=old_node,
            pair=pair, producer=producer, pendingAsk=ask, initialTestServeLaunchCount=1)
        installed = candidate
        transaction('/i', candidate, 'first-real-native-upgrade', folder)
        witness = dict(legacy=legacy_observation(fixture, legacy_entry, legacy_owner, old_node),
            diagnosticOnlyMsiProperty=dict(MSIRESTARTMANAGERCONTROL='Disable', TRANSFORMS=str(upgrade_transform)),
            actualInstalledFiles={p.name: dict(bytes=p.stat().st_size, sha256=cold.digest(p))
                for p in folder.iterdir() if p.name in ['khor.exe','khor-server.exe','khor-session-host.exe']},
            retainedBackupFiles={p.name: dict(bytes=p.stat().st_size, sha256=cold.digest(p))
                for p in folder.glob('khor-retained-*.exe')},
            originalDurableWork=[])
        for original in pair['terminalHost'] + pair['dialogHost'] + [producer]:
            actual = fixture.identity(original['pid'], physical=False)
            witness['originalDurableWork'].append(dict(original=original, actual=actual,
                aliveWithSameBirth=actual is not None and actual['birth'] == original['birth']))
        try:
            with fixture.client.attach(pair['terminal']) as view:
                fixture.echo(fixture.client, view, 'UpgradeSequenceDiagnosticExistingWebOnly')
                witness['existingWebPtyTick'] = fixture.tick(fixture.client, view, tick)
            witness['existingWebPtyQueryPassed'] = True
        except BaseException as error:
            witness['existingWebPtyQueryPassed'] = False
            witness['existingWebPtyQueryErrorType'] = type(error).__name__
        result['diagnosticAfterNativeTransactionBeforePhysicalSourceAssertion'] = witness
        write(REPORT / 'upgrade-sequence-diagnostic-witness.json', witness)
        installed_source(cold.CONFIG['packageBuildSource'], True, 'first-upgraded-current')
        result['legacyImmediatelyAfterInstall'] = legacy_observation(fixture, legacy_entry, legacy_owner, old_node)
        fixture.record('legacy_first_after_install_processes', **result['legacyImmediatelyAfterInstall'])
        readiness_began = time.monotonic()
        try:
            observed = upgraded_runtime(fixture, legacy_owner)
        finally:
            result['legacyAtReadinessObservationEnd'] = legacy_observation(fixture, legacy_entry, legacy_owner, old_node)
            result['readinessObservationElapsedSeconds'] = time.monotonic() - readiness_began
            fixture.record('legacy_first_readiness_observation_ended', **result['legacyAtReadinessObservationEnd'],
                elapsedSeconds=result['readinessObservationElapsedSeconds'])
        assert (observed['node']['pid'], observed['node']['birth']) != (old_node['pid'], old_node['birth'])
        result.update(observedFirstUpgrade=observed, legacyForegroundExit=legacy_entry.poll())
        fixture.record('legacy_first_actual_runtime_observed', **observed,
            legacyForegroundExit=legacy_entry.poll(), noTestServeStopOrKillSinceInitialLaunch=True)
        fixture.client = fixture.browser()
        continuity(fixture, pair, producer)
        with fixture.client.attach(pair['terminal']) as view:
            fixture.echo(fixture.client, view, 'AfterLegacyFirstNativeUpgrade')
            after_tick = fixture.tick(fixture.client, view, tick)
        answer = fixture.finish(fixture.client, fixture.chat(fixture.client, pair['dialog']), ask)
        current_pair = fixture.open_pair('legacy-first-fresh-current')
        current_roles = []
        for key in ['terminalHost', 'dialogHost']:
            host = current_pair[key][0]
            current_roles.append(host['sha256'] == cold.CONFIG['currentHostSHA256']
                and Path(host['image']).name.lower() == 'khor-session-host.exe')
        current_chat = fixture.chat(fixture.client, current_pair['dialog'])
        current_answer = fixture.finish(fixture.client, current_chat,
            fixture.pending(fixture.client, current_chat, 'legacy-first-fresh-current-interactive'))
        for retained in [pair, current_pair]:
            continuity(fixture, retained, producer)
        result.update(originalWorkSurvivedAndReattached=True, onceOnlyOriginalPendingApproval=answer,
            afterTick=after_tick, freshCurrentPair=current_pair, freshCurrentAnswer=current_answer,
            freshCurrentDedicatedHosts=all(current_roles),
            noTestServeStopOrKillDuringFirstUpgrade=True)
        fixture.record('legacy_first_upgrade_work_and_roles_recorded', observed=observed,
            originalPair=pair, freshCurrentPair=current_pair, answer=answer,
            currentAnswer=current_answer, afterTick=after_tick,
            currentDedicatedHostRoles=current_roles, noTestServeStopOrKillSinceInitialLaunch=True)
        assert observed['sourceVerifiedDedicatedNode'], \
            'First upgrade left the current resident in khor.exe instead of khor-server.exe'
        assert observed['ownerMode'] == 'current_private_keeper', \
            'First upgrade did not transfer supervision to the current private keeper'
        assert legacy_entry.poll() == 0, 'The original legacy foreground keeper did not finish cleanly'
        assert all(current_roles), 'New sessions did not use the current dedicated session-host roles'
        assert result['initialTestServeLaunchCount'] == 1
        result.update(exit=0, diagnosticOriginalAssertionsReached=True, legacyFirstSuccessfulUpgradeQualified=False,
            actualDedicatedNodeAndCurrentPrivateKeeperObserved=True,
            originalLegacyKeeperGracefullyRetired=True)
    except BaseException as error:
        result.update(errorType=type(error).__name__, stack=traceback.format_tb(error.__traceback__))
    finally:
        errors = []
        if fixture is not None:
            try:
                discover(fixture)
            except BaseException as error:
                errors.append(cold.cleanup_error('record_owned_product_descendants', error, fixture))
            for _, row in fixture.keepers:
                try:
                    fixture.stop(row)
                except BaseException as error:
                    errors.append(cold.cleanup_error('stop_keeper_after_all_observations', error, fixture))
            fixture.program = None
            try:
                fixture.close()
            except BaseException as error:
                errors.append(cold.cleanup_error('owned_close', error, fixture))
        if installed is not None and checker is not None:
            try:
                transaction('/x', installed, 'final-owned-package-uninstall')
            except BaseException as error:
                errors.append(dict(phase='final-owned-package-uninstall', errorType=type(error).__name__))
        result['ownedCleanupAndUninstallPassed'] = fixture is not None and not errors
        if errors:
            result.update(exit=1, cleanupErrors=errors)
        write(REPORT / 'legacy-first-upgrade-result.json', result)
    return result['exit']

if __name__ == '__main__':
    if sys.argv[1:] == ['--native-case']:
        raise SystemExit(native_case())
    before = cold.prepare()
    controls_before = controls()
    for key in list(os.environ):
        if key.endswith('_TOKEN') or key.endswith('_API_KEY') or key.startswith('KHOR_'):
            os.environ.pop(key, None)
    os.environ.update(HOME=str(PRIVATE / 'home'), USERPROFILE=str(PRIVATE / 'home'),
        TMP=str(PRIVATE / 'tmp'), TEMP=str(PRIVATE / 'tmp'), TMPDIR=str(PRIVATE / 'tmp'))
    download_baseline()
    startup = subprocess.STARTUPINFO()
    startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
    startup.wShowWindow = subprocess.SW_HIDE
    with (PRIVATE / 'controller.stdout.private').open('xb') as out, (PRIVATE / 'controller.stderr.private').open('xb') as err:
        child = subprocess.Popen([sys.executable, '-B', '-S', str(Path(__file__).resolve()), '--native-case'],
            stdin=subprocess.DEVNULL, stdout=out, stderr=err,
            creationflags=subprocess.CREATE_NEW_CONSOLE, startupinfo=startup)
        born = cold.birth(child._handle)
        try:
            code = child.wait(timeout=1800)
        except subprocess.TimeoutExpired:
            assert cold.birth(child._handle) == born
            child.kill()
            child.wait(timeout=15)
            code = 124
    after = cold.source_inventory()
    write(REPORT / 'source-after.json', after)
    controls_after = controls()
    write(REPORT / 'control-before.json', controls_before)
    write(REPORT / 'control-after.json', controls_after)
    assert before == after and controls_before == controls_after
    write(REPORT / 'controller-result.json', dict(exit=code, pid=child.pid, birth=born,
        timeoutSeconds=1800, sourceUnchanged=True, actualEightConsumedControlsUnchanged=True,
        defaultStacks=True, noProductBuild=True, failedBootRollbackStillUnqualified=True,
        legacyFirstUpgradeScopeNeedsRawIndependentAudit=True, wholeGoalComplete=False))
    raise SystemExit(code)
