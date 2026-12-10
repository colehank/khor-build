"""Record actual tracked Mac compiler inputs around the original installed protocol."""
from pathlib import Path
import datetime, hashlib, json, os, subprocess, sys

phase = sys.argv[1]
assert phase in ['materialized', 'after-frontend', 'after-verification']
output = Path(os.environ['RUNNER_TEMP']) / 'mac-install-evidence'
packet = Path(os.environ['RUNNER_TEMP']) / 'source-package'
source = json.loads((packet / 'source.json').read_text())
assert source['base_commit'] == 'de4e546ad8f0d5f5b7f5813549a8c0bebdaac448'
assert source['tree'] == '82735874cd2ebea8e20cbb6431bc02d8129b4f2c' and not source['dirty']
root = Path.cwd()
git = lambda *args: subprocess.check_output(['git', *args], cwd=root)
assert git('rev-parse', 'HEAD').decode().strip() == source['build_commit']
assert git('rev-parse', 'HEAD^{tree}').decode().strip() == source['tree']
before_path = output / 'mac-source-materialized.json'
if phase == 'after-verification' and not before_path.exists():
    print('No materialized source checkpoint: preceding setup failed; no source qualification')
    sys.exit(0)
entries = {}
for row in git('ls-tree', '-rz', 'HEAD').split(b'\0'):
    if row:
        meta, name = row.split(b'\t', 1)
        mode, kind, oid = meta.decode().split()
        name = os.fsdecode(name)
        assert kind == 'blob' and mode in ['100644', '100755']
        assert not Path(name).is_absolute() and '..' not in Path(name).parts
        entries[name] = (mode, oid)
assert len(entries) == 3585
reader = subprocess.Popen(['git', 'cat-file', '--batch'], cwd=root, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
original, actual = {}, {}
for name, (mode, oid) in entries.items():
    reader.stdin.write((oid + '\n').encode())
    reader.stdin.flush()
    header = reader.stdout.readline().decode().split()
    assert header[:2] == [oid, 'blob']
    remaining, expected = int(header[2]), hashlib.sha256()
    while remaining:
        data = reader.stdout.read(min(1024**2, remaining))
        assert data
        expected.update(data)
        remaining -= len(data)
    assert reader.stdout.read(1) == b'\n'
    path = root / name
    assert path.is_file() and not path.is_symlink()
    physical = hashlib.sha256()
    with path.open('rb') as stream:
        for block in iter(lambda: stream.read(1024**2), b''):
            physical.update(block)
    original[name], actual[name] = expected.hexdigest(), physical.hexdigest()
reader.stdin.close()
assert reader.wait(timeout=30) == 0
lab = 'apps/gui/dev/lab/data/world.generated.json'
differences = sorted(name for name in entries if original[name] != actual[name])
assert set(differences) <= {lab}, differences
if phase == 'materialized':
    assert not differences and not git('status', '--porcelain')
else:
    first = json.loads(before_path.read_text())
    assert first['originalGitSHA256'] == first['actualTrackedSHA256'] == original
    if phase == 'after-verification':
        frontend = json.loads((output / 'mac-source-after-frontend.json').read_text())
        assert actual == frontend['actualTrackedSHA256']
record = dict(source=source, phase=phase, runId=os.environ['GITHUB_RUN_ID'], job=os.environ['GITHUB_JOB'],
              originalGitSHA256=original, actualTrackedSHA256=actual,
              gitModes={name: mode for name, (mode, _) in entries.items()},
              trackedDifferences=differences, declaredSyntheticFixture=lab,
              fixtureGeneratorSHA256=original['scripts/khor_lab/fixture_data.py'],
              allOtherProductionAndTrackedInputsUnchanged=True, wholeGoalComplete=False,
              hostUtc=datetime.datetime.now(datetime.timezone.utc).isoformat())
with (output / ('mac-source-' + phase + '.json')).open('x') as f:
    json.dump(record, f, indent=2)
print(phase, 'actual tracked Mac inputs:', len(entries), 'controlled differences:', differences)
