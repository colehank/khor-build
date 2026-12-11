"""Observe the first official legacy upgrade, genuine 30-second rollback and native retry.

Start the official legacy keeper exactly once, and keep the original durable
work alive through the new owner's real bootstrap, candidate failure and retry.
"""
from pathlib import Path
import importlib.util
import json
import os
import runpy
import shutil
import socket
import subprocess
import sys
import time
import traceback
import urllib.request
import uuid

CONTROL = Path(__file__).resolve().parent
PREFIX = 'runtime-windows-legacy-first-failed-boot-de4'
PRIVATE = Path(os.environ['RUNNER_TEMP']) / (PREFIX + '-private')
REPORT = Path(os.environ['RUNNER_TEMP']) / (PREFIX + '-evidence')
spec = importlib.util.spec_from_file_location('original_current_msi_source_fixture',
    CONTROL / 'windows-current-resident-cold-hot.py')
cold = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cold)
cold.PREFIX, cold.PRIVATE, cold.REPORT, cold.SOURCE = PREFIX, PRIVATE, REPORT, PRIVATE / 'source'
FAULT = runpy.run_path(str(CONTROL / 'windows-legacy-first-unready-fault.py'))


def write(path, value):
    with Path(path).open('x', encoding='utf-8') as stream:
        json.dump(value, stream, indent=2)
        stream.write('\n')


def controls():
    result = cold.control_inputs()
    for name in [Path(__file__).name, 'windows-legacy-first-unready-fault.py',
            'windows-unready-node-fault.py', 'windows-owned-process-pause.py', 'windows-owned-console-action.py']:
        result[name] = cold.digest(CONTROL / name)
    assert len(result) == 10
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


def observe_bootstrapped_runtime(fixture, keeper, expected, dedicated):
    """Prove the adopted new owner directly; retain the real original Popen separately."""
    assert fixture.owned[keeper['pid']]['birth'] == keeper['birth']
    assert keeper['sha256'] == cold.CONFIG['currentCliSHA256']
    runtime = (fixture.root / 'runtime').resolve(strict=True)
    assert Path(keeper['image']).resolve(strict=True).is_relative_to(runtime)
    def ready():
        try:
            fixture.same(keeper)
            endpoint = json.loads((fixture.store/'endpoint.json').read_text())
            if endpoint.get('ipc_cookie'):
                fixture.secrets.add(endpoint['ipc_cookie'])
            node = fixture.identity(endpoint['pid'])
            if node is None or node['sha256'] != expected:
                return None
            assert node['pid'] not in fixture.protected
            path = Path(node['image']).resolve(strict=True)
            assert path.is_relative_to(runtime)
            assert path.name.lower() == ('khor-server.exe' if dedicated else 'khor.exe')
            assert fixture.process_parents().get(node['pid']) == keeper['pid']
            assert int((fixture.store/'serve.pid').read_text()) == keeper['pid']
            selected = FAULT['original']['read_selection'](FAULT['original']['selection_path'](fixture))
            if selected['pending'] is not None or selected['ready'] is None:
                return None
            image_id = selected['ready']['images']['server' if dedicated else 'cli']
            if image_id != path.parent.name:
                return None
            socket.create_connection(('127.0.0.1',endpoint['ipc_port']),timeout=.25).close()
            socket.create_connection(('127.0.0.1',fixture.port),timeout=.25).close()
            foreground = []
            for process,_ in fixture.keepers:
                entry = fixture.owned[process.pid]
                assert cold.birth(process._handle) == entry['birth']
                current = fixture.identity(process.pid,physical=False)
                assert current is None or current['birth'] == entry['birth']
                assert current is not None or process.poll() is not None
                foreground.append(dict(original=entry,current=current,exit=process.poll(),
                    originalNativePopenHandleBirthVerified=True))
            fixture.same(node);fixture.same(keeper)
            assert fixture.process_parents().get(node['pid']) == keeper['pid']
            assert int((fixture.store/'serve.pid').read_text()) == keeper['pid']
            after = FAULT['original']['read_selection'](FAULT['original']['selection_path'](fixture))
            assert after['ready'] == selected['ready'] and after['pending'] is None
            fixture.adopt(node)
            fixture.record('first_legacy_bootstrapped_roles_proved',resident=node,keeper=keeper,
                originalForegroundEntries=foreground,selection=after,dedicated=dedicated,
                independentlyAdoptedNewKeeperReservedByNativeBirthHandle=True,
                noFakePopenOrForgedParentRelationship=True,noProcessStartedOrStoppedByObservation=True)
            return node
        except (FileNotFoundError,KeyError,ValueError,ConnectionError,TimeoutError):
            return None
    return fixture.wait_for(ready,'actual durably selected runtime under the bootstrapped private keeper',85)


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
    fault = None
    installed = None
    checker = None
    result = dict(exit=1, source=cold.CONFIG['source'], tree=cold.CONFIG['tree'],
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

        durable = pair['terminalHost'] + pair['dialogHost'] + [producer]
        fault = FAULT['FirstLegacyFault'](fixture, legacy_owner, folder/'khor-server.exe', durable, REPORT).arm()
        installed = candidate
        transaction('/i', candidate, 'first-real-native-upgrade-with-unready-candidate', folder)
        installed_source(cold.CONFIG['packageBuildSource'], True, 'first-upgraded-current-before-readiness')
        result['legacyImmediatelyAfterInstall'] = legacy_observation(fixture, legacy_entry, legacy_owner, old_node)
        observed_fault = fault.wait()
        write(REPORT/'first-legacy-unready-fault-result.json', observed_fault)
        inner = observed_fault['originalFault']
        assert observed_fault['firstUpgradeBootstrappedAndConfirmedRealOldImageBeforeNewCandidate']
        assert observed_fault['initialSelectionFiles'] == 0 and observed_fault['noTestSeededSelection']
        assert inner['validInjectionConfirmed'] and inner['productionRetiredCandidateWhileTestHeldAllThreads']
        assert inner['noCandidateReadinessCommitBeforeProductionRetirement'] and len(inner['samples']) >= 20
        keeper = fault.keeper
        fixture.same(keeper)
        assert keeper['sha256'] == cold.CONFIG['currentCliSHA256']
        fallback = observe_bootstrapped_runtime(fixture,keeper,cold.CONFIG['oldCliSHA256'],False)
        assert fixture.process_parents()[fallback['pid']] == keeper['pid']
        assert (fallback['pid'],fallback['birth']) != (observed_fault['bootstrapNode']['pid'],observed_fault['bootstrapNode']['birth'])
        state_path = Path(observed_fault['originalFault']['selectionPath'])
        selection = FAULT['original']['read_selection'](state_path)
        assert selection['ready'] == fault.old_ready and selection['pending'] is None
        assert selection['rejected'] == inner['selectionBeforePause']['pending']['installation']
        public_reason = FAULT['public_timeout_reason'](fixture)
        fixture.wait_for(lambda: True if legacy_entry.poll() == 0 else None,
            'original legacy keeper graceful retirement without another test launch',85)
        fixture.client = fixture.browser()
        continuity(fixture,pair,producer)
        with fixture.client.attach(pair['terminal'])as view:
            fixture.echo(fixture.client,view,'AfterFirstLegacyUnreadyRollback')
            fallback_tick=fixture.tick(fixture.client,view,tick)
        original_answer=fixture.finish(fixture.client,fixture.chat(fixture.client,pair['dialog']),ask)
        stable=[]
        for _ in range(12):
            fixture.same(keeper,physical=False);fixture.same(fallback,physical=False)
            current=FAULT['original']['read_selection'](state_path)
            assert current['ready']==fault.old_ready and current['pending'] is None and current['rejected']==selection['rejected']
            continuity(fixture,pair,producer)
            stable.append(dict(monotonic=time.monotonic(),selection=current,
                keeper=fixture.identity(keeper['pid'],physical=False),fallback=fixture.identity(fallback['pid'],physical=False)))
            time.sleep(1)
        write(REPORT/'first-legacy-rejection-stability.json',stable)
        fixture.record('first_legacy_unready_candidate_retired_and_authenticated_previous_runtime_returned',
            keeper=keeper,bootstrapNode=observed_fault['bootstrapNode'],candidate=inner['target'],
            fallback=fallback,pair=pair,producer=producer,originalPendingApproval=original_answer,
            fallbackTick=fallback_tick,publicTimeoutReason=public_reason,
            legacyEntryExit=legacy_entry.poll(),noTestServeStopOrKillSinceInitialLaunch=True)
        retry_ask=fixture.pending(fixture.client,fixture.chat(fixture.client,pair['dialog']),
            'first-legacy-real-installer-retry')
        transaction('/x',candidate,'remove-rejected-first-current-installation')
        installed=None
        original_work_alive(fixture,pair,producer)
        installed=candidate
        transaction('/i',candidate,'new-real-current-installation-after-first-failure',folder)
        installed_source(cold.CONFIG['packageBuildSource'],True,'first-legacy-real-retry')
        restored=observe_bootstrapped_runtime(fixture,keeper,cold.CONFIG['currentServerSHA256'],True)
        assert fixture.process_parents()[restored['pid']]==keeper['pid']
        assert (restored['pid'],restored['birth'])!=(inner['target']['pid'],inner['target']['birth'])
        fixture.same(keeper)
        def retry_committed():
            state=FAULT['original']['read_selection'](state_path)
            return state if state['pending']is None and state['rejected']is None and state['ready']['images']['server']is not None else None
        retry_selection=fixture.wait_for(retry_committed,'new MSI generation committed after first failure',85)
        assert retry_selection['ready']['installation'] != selection['rejected']
        fixture.client=fixture.browser()
        continuity(fixture,pair,producer)
        with fixture.client.attach(pair['terminal'])as view:
            fixture.echo(fixture.client,view,'AfterFirstLegacyRealInstallerRetry')
            retry_tick=fixture.tick(fixture.client,view,fallback_tick)
        retry_answer=fixture.finish(fixture.client,fixture.chat(fixture.client,pair['dialog']),retry_ask)
        current_pair=fixture.open_pair('first-legacy-retry-fresh-current')
        for key in ['terminalHost','dialogHost']:
            host=current_pair[key][0]
            assert host['sha256']==cold.CONFIG['currentHostSHA256'] and Path(host['image']).name.lower()=='khor-session-host.exe'
        current_answer=fixture.finish(fixture.client,fixture.chat(fixture.client,current_pair['dialog']),
            fixture.pending(fixture.client,fixture.chat(fixture.client,current_pair['dialog']),'first-legacy-retry-new-current-approval'))
        for retained in [pair,current_pair]:continuity(fixture,retained,producer)
        assert result['initialTestServeLaunchCount']==1 and legacy_entry.poll()==0
        result.update(exit=0,firstUpgradeThirtySecondFailureRollbackQualified=True,
            firstRealLegacyBootstrapObserved=True,noFabricatedReadyPredecessor=True,
            failedCandidate=inner['target'],unreadyCandidateLifetimeSeconds=inner['candidateLifetimeSecondsFromWindowsBirth'],
            bootstrapKeeper=keeper,bootstrapNode=observed_fault['bootstrapNode'],fallback=fallback,
            originalWorkSurvivedAndReattached=True,onceOnlyOriginalPendingApproval=original_answer,
            rejectionStableSamples=12,restoredCurrent=restored,newInstallationSelection=retry_selection,
            retryTick=retry_tick,retryAnswer=retry_answer,freshCurrentPair=current_pair,freshCurrentAnswer=current_answer,
            freshCurrentDedicatedHosts=True,legacyForegroundExit=legacy_entry.poll(),
            noTestServeStopOrKillDuringFirstFailureRollbackOrRealRetry=True)
        fixture.record('first_legacy_failed_boot_and_new_installer_generation_retry_completed',
            keeper=keeper,fallback=fallback,restored=restored,originalPair=pair,currentPair=current_pair,
            originalAnswer=original_answer,retryAnswer=retry_answer,currentAnswer=current_answer,
            noTestServeStopOrKillSinceInitialLaunch=True)
    except BaseException as error:
        result['primaryFailure'] = cold.cleanup_error('first_legacy_failed_boot_observation',error,fixture)
    finally:
        errors = []
        if fault is not None:
            try:
                fault.close()
            except BaseException as error:
                errors.append(dict(phase='release_owned_first_unready_fault',errorType=type(error).__name__))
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
        write(REPORT / 'legacy-first-failed-boot-result.json', result)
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
        timeoutSeconds=1800, sourceUnchanged=True, actualTenConsumedControlsUnchanged=True,
        defaultStacks=True, noProductBuild=True, failedBootRollbackStillUnqualified=True,
        legacyFirstFailedBootScopeNeedsRawIndependentAudit=True, wholeGoalComplete=False))
    raise SystemExit(code)
