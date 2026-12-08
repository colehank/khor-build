"""Sample unique owned process identities using the verified native observer."""
import errno
import importlib.util
import json
from pathlib import Path
import shutil
import threading
import time

spec = importlib.util.spec_from_file_location('mac_resource_observer', Path(__file__).with_name('mac-resource-observer.py'))
native = importlib.util.module_from_spec(spec)
spec.loader.exec_module(native)


def key(row):
    return row['pid'], row['startAbstime']


def same(row):
    return native.same_identity(row)


class Sampler:
    def __init__(self, output, roots, gui_program, protocol):
        self.output, self.roots, self.protocol = Path(output), tuple(Path(p).resolve() for p in roots), protocol
        self.gui_program = str(Path(gui_program).resolve())
        self.fixed, self.coalitions, self.controls, self.seen = {}, set(), {}, {}
        self.samples, self.error = [], None
        self.error_traceback, self.last_catalogue_context = None, None
        self.phase, self.phase_start = 'startup', time.monotonic()
        self.lock, self.stop = threading.RLock(), threading.Event()
        self.observer = native.identity(__import__('os').getpid())
        self.stream = self.output.open('x')
        self.thread = threading.Thread(target=self.run, name='mac-matrix-sampler', daemon=True)

    def register(self, role, pid, required=True):
        row = native.identity(pid)
        with self.lock:
            if pid in self.fixed:
                saved = self.fixed[pid]
                assert key(saved['identity']) == key(row) and same(saved['identity'])
                saved['roles'].add(role)
                saved['required'] |= required
            else:
                self.fixed[pid] = dict(identity=row, roles={role}, required=required)
            if role == 'gui':
                assert row['resourceCoalition'] > 0 and row['resourceCoalition'] != self.observer['resourceCoalition']
                self.coalitions.add(row['resourceCoalition'])
        return row

    def allow_exit(self, *roles):
        with self.lock:
            for saved in self.fixed.values():
                if saved['roles'].intersection(roles):
                    saved['required'] = False

    def control(self, pid):
        try:
            before = native.usage(pid).started
            after = native.usage(pid).started
        except OSError as error:
            if error.errno == errno.ESRCH:
                return
            raise
        # Control-plane children need a kernel birth identity, not a memory
        # peak measurement while they are between fork, exec and exit.
        assert before == after > 0
        row = dict(pid=pid, startAbstime=int(after))
        with self.lock:
            self.controls[pid] = row
        return row

    def set_phase(self, phase, verify=True):
        if verify:
            self.check()
        with self.lock:
            self.phase, self.phase_start = phase, time.monotonic()

    def check(self):
        if self.error is not None:
            raise RuntimeError('Native resource sampling failed: ' + self.error)

    def role(self, row, roles):
        if {'node', 'gui'} <= roles:
            return 'desktop-with-node'
        for role in ('user-shell', 'node', 'keeper', 'session-host', 'gui'):
            if role in roles:
                return role
        if 'reference' in roles:
            return 'instrument-reference'
        name = Path(row['executable']).name
        if name == 'khor-server':
            return 'node'
        if name == 'khor-session-host':
            return 'session-host'
        if name == 'khor-keeper':
            return 'keeper'
        if name.startswith('com.apple.WebKit.') or name == 'MTLCompilerService':
            return 'renderer-or-platform-service'
        return 'other-khor-or-gui-service'

    def collect(self):
        with self.lock:
            fixed = {pid: dict(identity=d['identity'], roles=set(d['roles']), required=d['required'])
                     for pid, d in self.fixed.items()}
            coalitions, controls = set(self.coalitions), dict(self.controls)
            phase, phase_start = self.phase, self.phase_start
        rows, errors, disappeared, catalog, excluded_controls = [], [], [], [], []
        for pid in native.user_pids():
            try:
                path = native.executable(pid)
                ids = native.coalition_ids(pid)
            except OSError as error:
                if error.errno == errno.ESRCH:
                    disappeared.append(pid)
                else:
                    errors.append(dict(pid=pid, errno=error.errno, errorClass=type(error).__name__))
                continue
            catalog.append((pid, path, ids[0]))
            self.last_catalogue_context = dict(pid=pid, executable=path, resourceCoalition=ids[0],
                                              observerCoalition=self.observer['resourceCoalition'])
            if path == self.gui_program:
                assert ids[0] > 0 and ids[0] != self.observer['resourceCoalition']
                coalitions.add(ids[0])
        with self.lock:
            self.coalitions.update(coalitions)
        for pid, path, coalition in catalog:
            path = Path(path)
            if not (pid in fixed or coalition in coalitions or any(path == root or root in path.parents for root in self.roots)):
                continue
            if pid in controls:
                try:
                    birth = native.usage(pid).started
                except OSError as error:
                    if error.errno == errno.ESRCH:
                        disappeared.append(pid)
                    else:
                        errors.append(dict(pid=pid, errno=error.errno, errorClass=type(error).__name__))
                    continue
                if birth == controls[pid]['startAbstime']:
                    excluded_controls.append(dict(pid=pid, startAbstime=int(birth), executable=str(path)))
                    continue
            try:
                row = native.identity(pid)
            except OSError as error:
                if error.errno == errno.ESRCH:
                    disappeared.append(pid)
                else:
                    errors.append(dict(pid=pid, errno=error.errno, errorClass=type(error).__name__))
                continue
            path = Path(row['executable'])
            owned_path = any(path == root or root in path.parents for root in self.roots)
            owned_coalition = row['resourceCoalition'] in coalitions
            expected = fixed.get(pid)
            same_fixed = expected is not None and key(row) == key(expected['identity'])
            if not (owned_path or owned_coalition or same_fixed):
                continue
            if pid in controls and key(controls[pid]) == key(row):
                row.update(role='measurement-control', guiExclusive=False)
            else:
                roles = expected['roles'] if same_fixed else ({'gui'} if row['executable'] == self.gui_program else set())
                persistent = bool(roles.intersection({'node', 'keeper', 'session-host', 'user-shell'}))
                row.update(role=self.role(row, roles), guiExclusive=owned_coalition and not persistent)
            rows.append(row)
        indexed = {row['pid']: row for row in rows}
        for pid, expected in fixed.items():
            if not expected['required']:
                continue
            actual = indexed.get(pid)
            if actual is None or key(actual) != key(expected['identity']) or not same(expected['identity']):
                errors.append(dict(pid=pid, errorClass='RequiredOriginalProcessMissingOrChanged'))
        assert len({key(row) for row in rows}) == len(rows)
        product = [row for row in rows if row['role'] not in ('user-shell', 'measurement-control', 'instrument-reference')]
        roles = {}
        for row in rows:
            roles[row['role']] = roles.get(row['role'], 0) + row['physicalFootprintBytes']
            with self.lock:
                old = self.seen.get(key(row))
                self.seen[key(row)] = dict(row, lifetimePeakBytes=max(row['lifetimePeakBytes'], old['lifetimePeakBytes'] if old else 0))
        free = shutil.disk_usage(self.output.parent).free
        safety = []
        if free < self.protocol['minimumRunningDiskBytes']:
            safety.append('private-run-disk-floor')
        total = sum(row['physicalFootprintBytes'] for row in product)
        if total > self.protocol['processGroupSafetyBytes']:
            safety.append('native-group-safety-stop')
        observer = native.identity(__import__('os').getpid())
        return dict(monotonic=time.monotonic(), phase=phase, phaseElapsedSeconds=time.monotonic()-phase_start,
                    processes=rows, rolesPhysicalFootprintBytes=roles, sumKhorPhysicalFootprintBytes=total,
                    measurementObserver=observer,
                    excludedMeasurementControls=excluded_controls,
                    sumUserShellPhysicalFootprintBytes=roles.get('user-shell', 0),
                    readErrors=errors, disappearedDuringUidScan=disappeared, safetyStops=safety,
                    diskAvailableBytes=free, uniquePidBirthOnly=True,
                    metric='sum of unique process proc_pid_rusage v4 physical footprint')

    def run(self):
        deadline = time.monotonic()
        try:
            while not self.stop.is_set():
                with self.lock:
                    row = self.collect()
                    self.samples.append(row)
                    self.stream.write(json.dumps(row) + '\n')
                    self.stream.flush()
                if row['readErrors'] or row['safetyStops']:
                    raise RuntimeError(json.dumps(dict(readErrors=row['readErrors'], safetyStops=row['safetyStops'])))
                deadline += self.protocol['peakSampleSeconds']
                self.stop.wait(max(0, deadline-time.monotonic()))
        except BaseException as error:
            self.error = type(error).__name__ + ': ' + str(error)
            self.error_traceback = __import__('traceback').format_exc()

    def start(self):
        self.thread.start()

    def wait(self, seconds):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            self.check()
            self.stop.wait(min(.2, max(0, end-time.monotonic())))
        self.check()

    def finish(self):
        self.stop.set()
        self.thread.join(timeout=15)
        self.stream.close()
        assert not self.thread.is_alive()
        self.check()

    def gui_resources_retired(self):
        self.check()
        current = self.collect()
        assert not current['readErrors'] and not current['safetyStops']
        return not any(row['guiExclusive'] for row in current['processes'])

    def measure(self, label):
        self.set_phase(label + '-warmup')
        self.wait(self.protocol['warmupSeconds'])
        self.set_phase(label + '-steady')
        start = time.monotonic()
        self.wait(self.protocol['steadySeconds'] + self.protocol['peakSampleSeconds'])
        # Finish the raw window before any CLI echo or footprint categorizer.
        self.set_phase(label + '-verification')
        data = [row for row in self.samples if row['phase'] == label + '-steady']
        assert len(data) >= self.protocol['steadySeconds'] / self.protocol['peakSampleSeconds'] - 2
        assert data[-1]['monotonic']-data[0]['monotonic'] >= self.protocol['steadySeconds']-2
        gaps = [b['monotonic']-a['monotonic'] for a, b in zip(data, data[1:])]
        assert max(gaps) <= self.protocol['maximumSampleGapSeconds']
        selected, last = [], None
        for row in data:
            if last is None or row['monotonic']-last >= self.protocol['steadySampleSeconds']-.2:
                selected.append(row)
                last = row['monotonic']
        assert len(selected) >= 12 and selected[-1]['monotonic']-selected[0]['monotonic'] >= 54
        import statistics
        def median(role):
            return statistics.median(row['rolesPhysicalFootprintBytes'].get(role, 0) for row in selected)
        roles = sorted({row['role'] for point in data for row in point['processes']})
        cpu = {}
        for previous, current in zip(data, data[1:]):
            earlier = {key(row): row for row in previous['processes']}
            for row in current['processes']:
                before = earlier.get(key(row))
                now_cpu = row['userTimeNs'] + row['systemTimeNs']
                before_cpu = before['userTimeNs'] + before['systemTimeNs'] if before else 0
                assert now_cpu >= before_cpu
                cpu[row['role']] = cpu.get(row['role'], 0) + now_cpu-before_cpu
        span = data[-1]['monotonic']-data[0]['monotonic']
        return dict(label=label, measuredSeconds=time.monotonic()-start,
                    steadyPoints=len(selected), steadySpanSeconds=selected[-1]['monotonic']-selected[0]['monotonic'],
                    medianKhorPhysicalFootprintBytes=statistics.median(row['sumKhorPhysicalFootprintBytes'] for row in selected),
                    medianByRoleBytes={role: median(role) for role in roles},
                    sampledSteadyPeakBytes=max(row['sumKhorPhysicalFootprintBytes'] for row in data),
                    maximumSampleGapSeconds=max(gaps),
                    meanSingleCoreCpuPercentByRole={role: ns / (span * 1e9) * 100 for role, ns in cpu.items()},
                    newlyObservedProcessCpuChargedSinceItsBirth=True,
                    sampledPeakOnlyNoUnsampledWholePeakClaim=True,
                    perProcessLifetimePeaksIncludeEarlierPhasesAndMustNotBeSummedAsConcurrentPeak=True)
