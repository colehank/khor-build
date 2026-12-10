"""Exercise the native MSI transform database API without installing any MSI."""
from pathlib import Path
import ctypes
from ctypes import wintypes
import datetime
import importlib.util
import json
import os
import shutil
import traceback

CONTROL = Path(__file__).resolve().parent
ROOT = Path(os.environ['RUNNER_TEMP']) / 'msi-move-native-private'
REPORT = Path(os.environ['RUNNER_TEMP']) / 'msi-move-native-evidence'
helper_spec = importlib.util.spec_from_file_location('owned_sequence_transform',
    CONTROL / 'windows-msi-move-first-transform.py')
helper = importlib.util.module_from_spec(helper_spec)
helper_spec.loader.exec_module(helper)


def main(result):
    assert os.name == 'nt' and os.environ.get('GITHUB_ACTIONS') == 'true'
    ROOT.mkdir(mode=0o700)
    class Memory(ctypes.Structure):
        _fields_ = [('length', wintypes.DWORD), ('load', wintypes.DWORD)] + [
            (name, ctypes.c_uint64) for name in ['totalPhysical', 'availablePhysical',
                'totalPage', 'availablePage', 'totalVirtual', 'availableVirtual', 'extended']]
    memory = Memory()
    memory.length = ctypes.sizeof(memory)
    assert ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(memory))
    disk = shutil.disk_usage(ROOT).free
    assert disk >= 15 * 2**30 and memory.availablePhysical >= 2 * 2**30
    result['resourcesBefore'] = dict(diskAvailable=disk, memoryAvailable=memory.availablePhysical)
    for name in ['home', 'run', 'tmp']:
        (ROOT / name).mkdir(mode=0o700)
    for key in list(os.environ):
        if key.endswith('_TOKEN') or key.endswith('_API_KEY') or key.startswith('KHOR_'):
            os.environ.pop(key, None)
    os.environ.update(HOME=str(ROOT / 'home'), USERPROFILE=str(ROOT / 'home'),
        XDG_RUNTIME_DIR=str(ROOT / 'run'), TMP=str(ROOT / 'tmp'), TEMP=str(ROOT / 'tmp'),
        TMPDIR=str(ROOT / 'tmp'))
    assert not any(name in os.environ for name in ['RUST_MIN_STACK', 'TOKIO_WORKER_THREADS'])
    inputs = [Path(__file__), CONTROL / 'windows-msi-move-first-transform.py',
              CONTROL / 'windows-msi-upgrade-sequence-transform.py',
              CONTROL / 'runtime-windows-msi-live-upgrade.json']
    result['controlsBefore'] = {p.name: dict(bytes=p.stat().st_size, sha256=helper.digest(p)) for p in inputs}
    config = json.loads(inputs[-1].read_text())
    assert config['source'] == '549a13b6b8452d6b359384b0d7c8f1933efc3150'
    assert config['producerRun'] == 48367067951
    pin = config['members'][0]
    packet = Path(os.environ['RUNNER_TEMP']) / 'msi-move-native-package'
    original = (packet / pin['name']).resolve(strict=True)
    assert original.is_relative_to(packet.resolve(strict=True)) and not original.is_symlink()
    assert original.stat().st_size == pin['bytes'] and helper.digest(original) == pin['sha256']
    package = ROOT / 'original.msi'
    shutil.copyfile(original, package)
    assert helper.digest(package) == pin['sha256']
    result['actualOriginalPackage'] = dict(bytes=pin['bytes'], sha256=pin['sha256'])
    helper.prepare_transform(package, pin['sha256'], ROOT / 'transform', REPORT)
    assert helper.digest(package) == helper.digest(original) == pin['sha256']
    result['controlsAfter'] = {p.name: dict(bytes=p.stat().st_size, sha256=helper.digest(p)) for p in inputs}
    assert result['controlsBefore'] == result['controlsAfter']
    result.update(exit=0, nativeMoveFirstTransformPreparedAndIndependentlyApplied=True,
                  originalPackageUnchanged=True)


if __name__ == '__main__':
    REPORT.mkdir(mode=0o700)
    result = dict(exit=1, nativeDatabaseMechanismOnly=True, noKhorOrMsiInstallationOrProductBuild=True,
        firstLegacyUpgradeStillUnqualified=True, wholeGoalComplete=False,
        localUtc=datetime.datetime.now(datetime.timezone.utc).isoformat())
    try:
        main(result)
    except BaseException as error:
        result.update(error=repr(error), errorType=type(error).__name__, traceback=traceback.format_exc())
    with (REPORT / 'native-sequence-result.json').open('x', encoding='utf-8') as f:
        json.dump(result, f, indent=2)
    print(json.dumps(dict(exit=result['exit'], nativeDatabaseMechanismOnly=True)), flush=True)
    raise SystemExit(result['exit'])
