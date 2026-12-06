"""Record all tracked bytes before and after the original controlled Lab fixture."""
from pathlib import Path
import os
import subprocess
import sys
from windows_stage_common import LAB, git_map, identity, read, sha, write

phase = sys.argv[1]
assert phase in ('materialized', 'after-frontend', 'after-verification')
root = Path.cwd()
output = Path(os.environ['RUNNER_TEMP']) / 'installed-evidence'
source = read(Path(os.environ['RUNNER_TEMP']) / 'source-package/source.json')
commit = subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip()
tree = subprocess.check_output(['git', 'rev-parse', 'HEAD^{tree}'], text=True).strip()
assert commit == source['build_commit'] and tree == source['tree'] and source['dirty'] is False
original = git_map(root, commit)
actual = {name: sha(root / name) for name in original}
differences = sorted(name for name in original if original[name] != actual[name])
assert set(differences) <= {LAB}, differences
if phase == 'materialized':
    assert not differences
else:
    first = read(output / 'windows-source-materialized.json')
    assert first['originalGitSHA256'] == original and first['actualTrackedSHA256'] == original
    if phase == 'after-verification':
        assert actual == read(output / 'windows-source-after-frontend.json')['actualTrackedSHA256']
write(output / ('windows-source-' + phase + '.json'), dict(
    identity=identity(source), job=os.environ['GITHUB_JOB'], phase=phase,
    sourceBuildCommit=commit, sourceGitTree=tree, originalGitSHA256=original,
    actualTrackedSHA256=actual, trackedDifferences=differences,
    declaredSyntheticFixture=LAB, allProductionAndOtherTrackedInputsUnchanged=True,
    fixtureGeneratorSHA256=original['scripts/khor_lab/fixture_data.py']))
print(phase, 'tracked files:', len(actual), 'controlled fixture differences:', differences)
