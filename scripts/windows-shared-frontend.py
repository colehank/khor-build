"""Freeze one real frontend/Agent build, then stage those exact bytes in both workers."""
from pathlib import Path
import os
import shutil
import sys
from windows_stage_common import LAB, files, identity, read, sha, source_phase, write

mode = sys.argv[1]
assert mode in ('freeze', 'stage')
temporary = Path(os.environ['RUNNER_TEMP'])
root = Path.cwd()
source = read(temporary / 'source-package/source.json')
context = identity(source)
shared = temporary / 'windows-shared-inputs'
evidence = temporary / 'installed-evidence'
if mode == 'freeze':
    assert not shared.exists()
    shared.mkdir()
    before = source_phase(evidence, 'materialized', 'windows-frontend', context)
    after = source_phase(evidence, 'after-frontend', 'windows-frontend', context)
    assert before['originalGitSHA256'] == after['originalGitSHA256']
    shutil.copytree(root / 'frontend', shared / 'frontend')
    shutil.copytree(root / 'apps/agent/dist', shared / 'agent-dist')
    assert (shared / 'agent-dist/khor-agent').is_file()
    assert sha(shared / 'frontend/lab-world.generated.json') == after['actualTrackedSHA256'][LAB]
    shutil.copy2(evidence / 'source.json', shared / 'source.json')
    for phase in ('materialized', 'after-frontend'):
        shutil.copy2(evidence / ('windows-source-' + phase + '.json'), shared)
    manifest = dict(identity=context, frontend=read(shared / 'frontend/receipt.json'),
                    byteManifest=files(shared), sourceAfterFrontend=after,
                    builtOnceAndSharedByBothWindowsWorkers=True)
    write(shared / 'shared-inputs.json', manifest)
else:
    manifest = read(shared / 'shared-inputs.json')
    assert manifest['identity'] == context and read(shared / 'source.json') == source
    actual = files(shared)
    actual.pop('shared-inputs.json')
    assert actual == manifest['byteManifest']
    assert manifest['builtOnceAndSharedByBothWindowsWorkers']
    original = source_phase(evidence, 'materialized', os.environ['GITHUB_JOB'], context)
    assert original['originalGitSHA256'] == manifest['sourceAfterFrontend']['originalGitSHA256']
    # All destinations are fresh CI checkouts. Their tracked bytes are checked
    # again against the common producer after staging and after actual tests.
    for origin, destination in [
        ('frontend', 'frontend'), ('frontend/dist', 'apps/gui/dist'),
        ('frontend/gen', 'apps/gui/src/gen'), ('agent-dist', 'apps/agent/dist')]:
        target = root / destination
        assert not target.is_symlink()
        if target.exists():
            shutil.rmtree(target)
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copytree(shared / origin, target)
    shutil.copy2(shared / 'frontend/lab-world.generated.json', root / LAB)
    shutil.copy2(shared / 'frontend/receipt.json', evidence / 'frontend.json')
    write(evidence / 'shared-inputs.json', manifest)
    assert files(root / 'frontend') == files(shared / 'frontend')
    assert files(root / 'apps/agent/dist') == files(shared / 'agent-dist')
print(mode, 'one verified frontend and Agent:', source['build_commit'])
