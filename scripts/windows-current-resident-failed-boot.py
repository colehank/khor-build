"""Observe a real 30-second unready boot, rollback, and new MSI retry with durable work.

The current private keeper starts once. No test launch, stop, or kill intervenes
between MSI transactions and authenticated work reattachment. A separately
qualified native pause holds only the new Node before its readiness commit.
"""
from pathlib import Path
import importlib.util
import json
import os
import runpy
import shutil
import subprocess
import sys
import time
import traceback
import urllib.request
import uuid

CONTROL = Path(__file__).resolve().parent
PREFIX = 'runtime-windows-current-resident-failed-boot'
PRIVATE = Path(os.environ['RUNNER_TEMP']) / (PREFIX + '-private')
REPORT = Path(os.environ['RUNNER_TEMP']) / (PREFIX + '-evidence')
spec = importlib.util.spec_from_file_location('original_current_msi_source_fixture',
    CONTROL / 'windows-current-resident-cold-hot.py')
cold = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cold)
cold.PREFIX, cold.PRIVATE, cold.REPORT, cold.SOURCE = PREFIX, PRIVATE, REPORT, PRIVATE / 'source'
FAULT = runpy.run_path(str(CONTROL / 'windows-unready-node-fault.py'))


def write(path, value):
    with Path(path).open('x', encoding='utf-8') as stream:
        json.dump(value, stream, indent=2)
        stream.write('\n')


def controls():
    result = cold.control_inputs()
    for name in [Path(__file__).name, 'windows-unready-node-fault.py', 'windows-owned-process-pause.py', 'windows-owned-console-action.py']:
        result[name] = cold.digest(CONTROL / name)
    assert len(result) == 9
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


def native_case():
    fixture = None
    fault = None
    output_capture = None
    installed = None
    checker = None
    result = dict(exit=1, source=cold.CONFIG['source'], tree=cold.CONFIG['tree'],
        initialTestServeLaunchCount=0, automaticNativeMsiHandoverQualified=False,
        failedBootThirtySecondRollbackQualified=False, legacyKeeperFirstUpgradeQualified=False,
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

        installed = candidate
        transaction('/i', candidate, 'initial-current-install', folder)
        installed_source(cold.CONFIG['packageBuildSource'], True, 'initial-current')
        spec = importlib.util.spec_from_file_location('original_automatic_msi_work_fixture',
            CONTROL / 'runtime-windows-live-fixture.py')
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        fixture = module.Fixture(checker_path)
        fixture.program = folder / 'khor.exe'
        fixture.env['KHOR_RUNTIME_INSTALL_SOURCE'] = str(fixture.program)
        os.environ['MSI_LIVE_STUB'] = str(package / cold.CONFIG['members'][2]['name'])
        fixture.store.mkdir(mode=0o700, exist_ok=True)
        (fixture.store / 'relays.json').write_text('{"relays":[],"only_mine":true}\n', encoding='utf-8')
        client = fixture.launch('automatic-msi-initial-current')
        result['initialTestServeLaunchCount'] += 1
        node = fixture.resident(cold.CONFIG['currentServerSHA256'], dedicated=True)
        keeper = fixture.same(fixture.keepers[0][1])
        assert len({client.pid, keeper['pid'], node['pid']}) == 3
        fixture.client = fixture.browser()
        pair = fixture.open_pair('automatic-msi-original-current')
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
        ask = fixture.pending(fixture.client, chat, 'automatic-native-downgrade')
        result.update(originalKeeper=keeper, originalNode=node, originalPair=pair, originalProducer=producer,
            initialForegroundClient=fixture.owned[client.pid], initialTick=tick)
        fixture.record('automatic_msi_original_work_ready', keeper=keeper, node=node, pair=pair,
            producer=producer, pendingAsk=ask, initialTestServeLaunchCount=1)
        output_capture = FAULT['OutputCapture'](fixture)
        transaction('/x', candidate, 'remove-current-for-native-downgrade')
        installed = None
        original_work_alive(fixture, pair, producer)
        fixture.same(keeper)
        installed = baseline
        transaction('/i', baseline, 'install-official-previous', folder)
        installed_source(cold.CONFIG['baselineSource'], False, 'official-previous')
        # resident() only reads the exact private endpoint and probes it. No
        # CLI/browser operation is made before the previous node is observed.
        old = fixture.resident(cold.CONFIG['oldCliSHA256'], dedicated=False)
        assert (old['pid'], old['birth']) != (node['pid'], node['birth'])
        assert fixture.process_parents()[old['pid']] == keeper['pid']
        fixture.same(keeper)
        assert int((fixture.store / 'serve.pid').read_text()) == keeper['pid']
        fixture.client = fixture.browser()
        continuity(fixture, pair, producer)
        with fixture.client.attach(pair['terminal']) as view:
            fixture.echo(fixture.client, view, 'AfterAutomaticNativeDowngrade')
            down_tick = fixture.tick(fixture.client, view, tick)
        answer = fixture.finish(fixture.client, fixture.chat(fixture.client, pair['dialog']), ask)
        fixture.record('automatic_native_downgrade_rejoined_original_work', keeper=keeper, node=old,
            pair=pair, producer=producer, latestTick=down_tick, answer=answer,
            noTestServeStopOrKillSinceInitialLaunch=True)
        previous_pair = fixture.open_pair('automatic-msi-fresh-previous')
        for key in ['terminalHost', 'dialogHost']:
            assert previous_pair[key][0]['sha256'] == cold.CONFIG['oldCliSHA256']
        previous_chat = fixture.chat(fixture.client, previous_pair['dialog'])
        previous_ask = fixture.pending(fixture.client, previous_chat, 'previous-host-before-automatic-restoration')
        continuity(fixture, pair, producer)
        result.update(freshPreviousPair=previous_pair, previousHostPendingAsk=previous_ask)
        return_chat = fixture.chat(fixture.client, pair['dialog'])
        return_ask = fixture.pending(fixture.client, return_chat, 'automatic-native-current-restoration')
        state_path = FAULT['selection_path'](fixture)
        def previous_selection_ready():
            state = FAULT['read_selection'](state_path)
            return state if state['pending'] is None and state['ready']['images']['server'] is None else None
        fixture.wait_for(previous_selection_ready, 'authenticated previous runtime selection committed', 85)
        durable = pair['terminalHost'] + pair['dialogHost'] + previous_pair['terminalHost'] + previous_pair['dialogHost'] + [producer]
        fault = FAULT['UnreadyFault'](fixture, keeper, node, durable, REPORT).arm()
        installed = candidate
        transaction('/i', candidate, 'install-current-for-real-unready-boot')
        installed_source(cold.CONFIG['packageBuildSource'], True, 'installed-but-unready-current')
        observed_fault = fault.wait()
        write(REPORT / 'unready-fault-result.json', observed_fault)
        assert observed_fault['validInjectionConfirmed'] and observed_fault['exit'] == 0
        assert observed_fault['productionRetiredCandidateWhileTestHeldAllThreads']
        assert observed_fault['noCandidateReadinessCommitBeforeProductionRetirement']
        assert len(observed_fault['samples']) >= 20
        fallback = fixture.resident(cold.CONFIG['oldCliSHA256'], dedicated=False)
        assert (fallback['pid'], fallback['birth']) != (old['pid'], old['birth'])
        assert fixture.process_parents()[fallback['pid']] == keeper['pid']
        fixture.same(keeper)
        assert int((fixture.store / 'serve.pid').read_text()) == keeper['pid']
        failed_selection = FAULT['read_selection'](state_path)
        assert failed_selection['ready'] == fault.old_ready and failed_selection['pending'] is None
        assert failed_selection['rejected'] == observed_fault['selectionBeforePause']['pending']['installation']
        timeout_reason = output_capture.timeout_reason()
        fixture.client = fixture.browser()
        for retained in [pair, previous_pair]:
            continuity(fixture, retained, producer)
            with fixture.client.attach(retained['terminal']) as view:
                fixture.echo(fixture.client, view, 'BothHostGenerationsAfterRealThirtySecondFallback')
        with fixture.client.attach(pair['terminal']) as view:
            fallback_tick = fixture.tick(fixture.client, view, down_tick)
        original_fallback_answer = fixture.finish(fixture.client, fixture.chat(fixture.client, pair['dialog']), return_ask)
        previous_fallback_answer = fixture.finish(fixture.client, fixture.chat(fixture.client, previous_pair['dialog']), previous_ask)
        stable = []
        for _ in range(12):
            fixture.same(keeper, physical=False)
            fixture.same(fallback, physical=False)
            current = FAULT['read_selection'](state_path)
            assert current['ready'] == fault.old_ready and current['pending'] is None
            assert current['rejected'] == failed_selection['rejected']
            stable.append(dict(monotonic=time.monotonic(), keeper=fixture.identity(keeper['pid'], physical=False),
                fallback=fixture.identity(fallback['pid'], physical=False), selection=current))
            time.sleep(1)
        fixture.record('real_unready_current_timed_out_and_previous_runtime_rejoined_both_hosts',
            keeper=keeper, candidate=observed_fault['target'], fallback=fallback,
            candidateLifetimeSeconds=observed_fault['candidateLifetimeSecondsFromWindowsBirth'],
            oldAndCurrentPairs=[pair, previous_pair], onceOnlyAnswers=[original_fallback_answer, previous_fallback_answer],
            publicTimeoutReasonReceipts=timeout_reason, rejectedInstallationStayedStableForTwelveSeconds=True,
            noTestServeStopOrKillDuringFailedStartupOrFallback=True)
        # Retry only by a new real installer transaction/file generation. The
        # test never edits selection state, a rejection stamp, or a readiness reply.
        retry_chat = fixture.chat(fixture.client, pair['dialog'])
        retry_ask = fixture.pending(fixture.client, retry_chat, 'current-host-before-real-installer-retry')
        retry_old_chat = fixture.chat(fixture.client, previous_pair['dialog'])
        retry_old_ask = fixture.pending(fixture.client, retry_old_chat, 'previous-host-before-real-installer-retry')
        transaction('/x', candidate, 'remove-rejected-current-installation')
        installed = None
        original_work_alive(fixture, pair, producer)
        original_work_alive(fixture, previous_pair, producer)
        installed = candidate
        transaction('/i', candidate, 'new-native-current-installation-after-failed-boot', folder)
        installed_source(cold.CONFIG['packageBuildSource'], True, 'real-current-installation-retry')
        restored = fixture.resident(cold.CONFIG['currentServerSHA256'], dedicated=True)
        assert (restored['pid'], restored['birth']) != (observed_fault['target']['pid'], observed_fault['target']['birth'])
        assert fixture.process_parents()[restored['pid']] == keeper['pid']
        fixture.same(keeper)
        assert int((fixture.store / 'serve.pid').read_text()) == keeper['pid']
        def retry_committed():
            state = FAULT['read_selection'](state_path)
            return state if state['pending'] is None and state['rejected'] is None and state['ready']['images']['server'] is not None else None
        retry_selection = fixture.wait_for(retry_committed, 'real installer retry readiness committed', 85)
        assert retry_selection['ready']['installation'] != failed_selection['rejected']
        fixture.client = fixture.browser()
        for retained in [pair, previous_pair]:
            continuity(fixture, retained, producer)
            with fixture.client.attach(retained['terminal']) as view:
                fixture.echo(fixture.client, view, 'BothHostGenerationsAfterRealInstallationRetry')
        current_retry_answer = fixture.finish(fixture.client, fixture.chat(fixture.client, pair['dialog']), retry_ask)
        previous_retry_answer = fixture.finish(fixture.client, fixture.chat(fixture.client, previous_pair['dialog']), retry_old_ask)
        fresh = fixture.open_pair('fresh-current-after-real-failed-boot-retry')
        for key in ['terminalHost', 'dialogHost']:
            assert fresh[key][0]['sha256'] == cold.CONFIG['currentHostSHA256']
            assert Path(fresh[key][0]['image']).name.lower() == 'khor-session-host.exe'
        fresh_chat = fixture.chat(fixture.client, fresh['dialog'])
        fresh_answer = fixture.finish(fixture.client, fresh_chat, fixture.pending(fixture.client, fresh_chat, 'fresh-retry-current'))
        for retained in [pair, previous_pair, fresh]:
            continuity(fixture, retained, producer)
        with fixture.client.attach(pair['terminal']) as view:
            returned_tick = fixture.tick(fixture.client, view, fallback_tick)
        assert result['initialTestServeLaunchCount'] == 1
        result.update(exit=0, failedBootThirtySecondRollbackQualified=True,
            realNewInstallerGenerationRetryAfterFailedBootQualified=True,
            noSelectionOrRejectedStampOrReadinessReplyModified=True,
            sameOriginalKeeperAcrossFailedBootFallbackAndInstallerRetry=True,
            bothHostGenerationsChildrenProducerAndPtyGenerationPreserved=True,
            pausedCandidate=observed_fault['target'], nativeFault=observed_fault,
            failedSelection=failed_selection, exactPublicTimeoutReasonReceipts=timeout_reason,
            fallbackNode=fallback, fallbackTick=fallback_tick, twelveSecondRejectionSamples=stable,
            fallbackOnceOnlyAnswers=[original_fallback_answer, previous_fallback_answer],
            retryOnceOnlyAnswers=[current_retry_answer, previous_retry_answer],
            restoredNode=restored, retrySelection=retry_selection, returnedTick=returned_tick,
            freshRestoredPair=fresh, freshRestoredAnswer=fresh_answer,
            noTestServeStopOrKillDuringFailedStartupFallbackOrRetry=True)
    except BaseException as error:
        result.update(errorType=type(error).__name__, stack=traceback.format_tb(error.__traceback__))
    finally:
        errors = []
        if fault is not None:
            try:
                fault.close()
            except BaseException as error:
                errors.append(dict(phase='owned_unready_fault_close', errorType=type(error).__name__))
        if output_capture is not None:
            try:
                output_capture.close()
            except BaseException as error:
                errors.append(dict(phase='independent_output_capture_close', errorType=type(error).__name__))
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
        write(REPORT / 'failed-boot-result.json', result)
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
        timeoutSeconds=1800, sourceUnchanged=True, actualNineConsumedControlsUnchanged=True,
        defaultStacks=True, noProductBuild=True, failedBootRollbackStillRequiresActualRawAudit=True,
        legacyKeeperFirstUpgradeStillUnqualified=True, wholeGoalComplete=False))
    raise SystemExit(code)
