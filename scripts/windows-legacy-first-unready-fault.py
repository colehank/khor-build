"""Observe the first genuine legacy bootstrap before using the qualified Node pause."""
from pathlib import Path
import hashlib
import json
import runpy
import threading
import time
import traceback

original = runpy.run_path(str(Path(__file__).with_name('windows-unready-node-fault.py')))


class FirstLegacyFault:
    def __init__(self, fixture, legacy_owner, installed_server, durable, report):
        self.fixture, self.legacy_owner = fixture, legacy_owner
        self.installed_server = Path(installed_server)
        self.durable, self.report = durable, Path(report)
        runtime = (fixture.root / 'runtime').resolve(strict=True)
        assert not list(runtime.rglob('resident-selection.json')), 'A fresh legacy-only start must not be preseeded'
        self.aborted, self.finished = threading.Event(), threading.Event()
        self.inner, self.old_ready, self.keeper = None, None, None
        self.result = dict(exit=1, initialSelectionFiles=0, noTestSeededSelection=True,
            bootstrapObservationSeconds=85, originalCandidateStartupSeconds=30,
            validInjectionConfirmed=False, wholeGoalComplete=False)
        self.thread = threading.Thread(target=self._observe, name='first-legacy-unready-bootstrap')

    def _checkpoint(self):
        temp = self.report / 'first-legacy-unready-current.next'
        temp.write_text(json.dumps(self.result, indent=2) + '\n', encoding='utf-8')
        temp.replace(self.report / 'first-legacy-unready-current.json')

    def arm(self):
        assert not self.thread.is_alive()
        self.thread.start()
        return self

    def _observe(self):
        try:
            fixture = self.fixture
            runtime = (fixture.root / 'runtime').resolve(strict=True)
            until = time.monotonic() + 85
            while time.monotonic() < until and not self.aborted.is_set():
                try:
                    pid = int((fixture.store / 'serve.pid').read_text())
                    if pid == self.legacy_owner['pid']:
                        time.sleep(.005)
                        continue
                    owner = fixture.identity(pid, physical=False)
                    if owner is None:
                        time.sleep(.005)
                        continue
                    path = Path(owner['image']).resolve()
                    assert path.is_relative_to(runtime) and path.name.lower() == 'khor.exe'
                    assert owner['birth'] > self.legacy_owner['birth']
                    paths = list(runtime.rglob('resident-selection.json'))
                    assert len(paths) <= 1
                    if not paths:
                        time.sleep(.005)
                        continue
                    state = original['read_selection'](paths[0])
                    if state['ready'] is None or state['pending'] is not None:
                        time.sleep(.005)
                        continue
                    assert state['ready']['images']['server'] is None, 'The new candidate was already confirmed'
                    endpoint = json.loads((fixture.store / 'endpoint.json').read_text())
                    if endpoint.get('ipc_cookie'):
                        fixture.secrets.add(endpoint['ipc_cookie'])
                    boot = fixture.identity(endpoint['pid'], physical=False)
                    if boot is None or fixture.process_parents().get(boot['pid']) != pid:
                        time.sleep(.005)
                        continue
                    boot_path = Path(boot['image']).resolve()
                    assert boot_path.is_relative_to(runtime) and boot_path.name.lower() == 'khor.exe'
                    assert boot['birth'] >= owner['birth']
                    # The original fault constructor independently hashes this
                    # immutable private keeper before it permits any pause.
                    keeper = dict(owner, bytes=path.stat().st_size,
                        sha256=fixture.config['currentCliSHA256'])
                    expected = dict(bytes=self.installed_server.stat().st_size,
                        sha256=fixture.config['currentServerSHA256'])
                    fixture.adopt(boot)
                    self.inner = original['UnreadyFault'](fixture, keeper, expected, self.durable, self.report)
                    fixture.adopt(keeper)
                    self.old_ready, self.keeper = self.inner.old_ready, keeper
                    assert self.old_ready == state['ready']
                    self.result.update(bootstrapKeeper=keeper, bootstrapNode=boot,
                        bootstrapSelection=state, bootstrapObservedMonotonic=time.monotonic(),
                        authenticatedPreviousImageConfirmedByProductionSelection=True,
                        originalUnreadyFaultConstructorAndPhysicalKeeperCheckUsed=True)
                    self._checkpoint()
                    self.inner.arm()
                    fault = self.inner.wait()
                    # The product retains the previous image lease across the
                    # candidate attempt. Verify those exact old bytes afterwards.
                    assert boot_path.is_file() and not boot_path.is_symlink()
                    digest = hashlib.sha256()
                    with boot_path.open('rb') as stream:
                        for block in iter(lambda: stream.read(1024 * 1024), b''):
                            digest.update(block)
                    assert digest.hexdigest() == fixture.config['oldCliSHA256']
                    self.result.update(exit=0, validInjectionConfirmed=True, originalFault=fault,
                        bootstrapNodePhysicalSHA256=digest.hexdigest(),
                        firstUpgradeBootstrappedAndConfirmedRealOldImageBeforeNewCandidate=True)
                    break
                except (FileNotFoundError, json.JSONDecodeError):
                    if self.inner is not None:
                        raise
                    time.sleep(.005)
            else:
                raise TimeoutError('The same first legacy transition did not expose a genuine confirmed previous image')
        except BaseException:
            self.result.update(exit=1, traceback=traceback.format_exc(),
                invalidInjectionMustNotBeReportedAsProductFailure=True)
        finally:
            try:
                if self.inner is not None:
                    self.inner.close()
                self._checkpoint()
            finally:
                self.finished.set()

    def wait(self):
        assert self.finished.wait(timeout=255), 'Observe the same first transition; never start a replacement'
        self.thread.join(timeout=5)
        assert not self.thread.is_alive() and self.result['exit'] == 0
        assert self.result['validInjectionConfirmed']
        return self.result

    def close(self):
        self.aborted.set()
        if self.inner is not None:
            self.inner.close()
        if self.thread.is_alive():
            self.thread.join(timeout=15)
        assert not self.thread.is_alive(), 'First legacy transition outcome unknown; retain the same handle'


def public_timeout_reason(fixture):
    path = fixture.store / 'serve.log'
    assert path.is_file() and not path.is_symlink() and path.resolve().is_relative_to(fixture.root.resolve())
    size = path.stat().st_size
    assert 0 < size <= 4 * 1024**2
    data = path.read_bytes()
    reason = b'resident did not become ready within 30 seconds; restoring previous runtime'
    matches = [line for line in data.splitlines() if line == reason]
    assert len(matches) == 1
    return dict(path=str(path), bytes=len(data), sha256=hashlib.sha256(data).hexdigest(),
        exactTimeoutReasonOccurrences=1, matchedPublicReason=reason.decode(),
        privateOtherOutputNotPublished=True, readOnlyProductLog=True)
