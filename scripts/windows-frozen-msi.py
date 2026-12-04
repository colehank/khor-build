"""Run the original installed gate on one sealed MSI, without rebuilding the App."""
from pathlib import Path
import argparse
import datetime
import hashlib
import json
import os
import shutil
import subprocess
import traceback

ORIGINAL_RUN = '47286340592'
BASE = 'd04b3501fa7c1e7d6381df6ffb970daed271c059'
TREE = '310a7feef7961c68a42628db905cf9003650797a'
SNAPSHOT = '1cf43e7d9500753d7dee20ce37bf8bec522a3fdb'
BUILD = '71551e10de9d497f40a97f139b2c5b3c0f7a557c'
MSI_SHA = 'a53cd3a3441d4c668c326cb9df2bc30f6290b2b316efcd0c8be81661c1d32d44'
MSI_BYTES = 352501760
TARGET = 'x86_64-pc-windows-msvc'


def digest(path):
    h = hashlib.sha256()
    with path.open('rb') as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b''):
            h.update(chunk)
    return h.hexdigest()


def git(directory, *args):
    return subprocess.check_output(['git', '-C', str(directory), *args], text=True).strip()


def save(name, value):
    (output / name).write_text(json.dumps(value, indent=2) + '\n', encoding='utf-8')


def tracked():
    names = subprocess.check_output(['git', '-C', str(product), 'ls-files', '-z']).split(b'\0')
    return {os.fsdecode(name): digest(product / os.fsdecode(name)) for name in names if name}


def environment():
    value = os.environ.copy()
    profile = Path(value['USERPROFILE'])
    value.setdefault('RUSTUP_HOME', str(profile / '.rustup'))
    value.setdefault('CARGO_HOME', str(profile / '.cargo'))
    private = root / 'frozen-msi-private'
    for name in ['home', 'runtime', 'tmp', 'appdata', 'localappdata']:
        (private / name).mkdir(parents=True, exist_ok=True)
    value.update(HOME=str(private / 'home'), USERPROFILE=str(private / 'home'),
                 KHOR_HOME=str(private / 'home/store'), KHOR_RUNTIME_DIR=str(private / 'runtime'),
                 TMP=str(private / 'tmp'), TEMP=str(private / 'tmp'), TMPDIR=str(private / 'tmp'),
                 APPDATA=str(private / 'appdata'), LOCALAPPDATA=str(private / 'localappdata'),
                 CARGO_TARGET_DIR=str(root / 'frozen-msi-target'), CARGO_BUILD_JOBS='1',
                 CARGO_INCREMENTAL='0', CARGO_PROFILE_DEV_DEBUG='0', CARGO_PROFILE_TEST_DEBUG='0')
    for name in ['RUST_MIN_STACK', 'TOKIO_WORKER_THREADS', 'KHOR_VENDOR_HOME', 'CODEX_HOME',
                 'CLAUDE_CONFIG_DIR', 'SSH_AUTH_SOCK', 'GH_TOKEN', 'GITHUB_TOKEN',
                 'OPENAI_API_KEY', 'ANTHROPIC_API_KEY', 'KHOR_AGENT_BUNDLE']:
        value.pop(name, None)
    return value


def run(name, command, seconds):
    print(name, flush=True)
    start = datetime.datetime.now(datetime.timezone.utc).isoformat()
    with (output / (name + '.log')).open('wb') as stream:
        result = subprocess.run(command, cwd=product, env=environment(), stdout=stream,
                                stderr=subprocess.STDOUT, timeout=seconds)
    save(name + '.json', dict(command=command, startedUtc=start,
                             completedUtc=datetime.datetime.now(datetime.timezone.utc).isoformat(),
                             exit=result.returncode, source=BUILD, defaultThreadStacks=True))
    assert result.returncode == 0, f'{name} failed; preserve its original log'


def verify_source():
    assert git(product, 'rev-parse', 'HEAD') == BUILD
    assert git(product, 'rev-parse', 'HEAD^{tree}') == TREE
    assert not git(product, 'diff', '--name-only')
    assert tracked() == json.loads((output / 'tracked-source-before.json').read_text())


def verify_package():
    assert digest(msi) == MSI_SHA and msi.stat().st_size == MSI_BYTES
    assert json.loads((package / 'receipt.json').read_text()) == json.loads(
        (root / 'original-msi-receipts/package.json').read_text())


def prepare():
    assert os.environ['ORIGINAL_RUN'] == ORIGINAL_RUN
    assert os.environ['ORIGINAL_SNAPSHOT'] == SNAPSHOT
    assert os.environ['EXPECTED_MSI_SHA'] == MSI_SHA
    original = json.loads((root / 'original-msi-receipts/source.json').read_text())
    source = json.loads((root / 'original-msi-source/source.json').read_text())
    assert source == original and source['dirty'] is False
    assert source['base_commit'] == BASE and source['tree'] == TREE
    assert source['build_commit'] == BUILD and source['snapshot_commit'] == SNAPSHOT
    assert not product.exists() and not package.exists()
    subprocess.run(['git', '-c', 'core.longpaths=true', 'clone', '--config', 'core.autocrlf=false',
                    '--config', 'core.longpaths=true', '--no-hardlinks',
                    str(root / 'original-msi-source/source.git'), str(product)], check=True)
    assert git(product, 'rev-parse', 'HEAD') == BUILD
    assert git(product, 'rev-parse', 'HEAD^{tree}') == TREE
    assert not git(product, 'status', '--porcelain')
    candidates = list((root / 'original-msi-package').rglob('khor-windows-x86_64.msi'))
    assert len(candidates) == 1
    receipts = list((root / 'original-msi-package').rglob('receipt.json'))
    receipts = [p for p in receipts if json.loads(p.read_text()).get('kind') == 'khor-windows-x86_64-app']
    assert len(receipts) == 1
    receipt = json.loads(receipts[0].read_text())
    assert receipt['source_sha'] == BUILD and receipt['run_id'] == ORIGINAL_RUN
    assert receipt['files'] == {'khor-windows-x86_64.msi': {'sha256': MSI_SHA, 'bytes': MSI_BYTES}}
    assert receipt['program']['build']['source'] == BUILD
    assert digest(candidates[0]) == MSI_SHA and candidates[0].stat().st_size == MSI_BYTES
    package.mkdir()
    shutil.copy2(candidates[0], msi)
    shutil.copy2(receipts[0], package / 'receipt.json')
    save('source.json', source)
    save('tracked-source-before.json', tracked())
    save('archive-provenance.json', dict(originalRun=ORIGINAL_RUN, originalSource=source,
         originalPackage=receipt, actualMSISHA256=digest(msi), actualMSIBytes=msi.stat().st_size,
         originalMSIUnmodified=True, appRebuilt=False, installedAcceptanceExecuted=False,
         currentMigrationSourceQualified=False, wholeGoalComplete=False))
    verify_package()
    run('verify-original-package', ['python', 'scripts/release_manifest.py', 'verify', '--root', str(package)], 60)
    verify_source()


def build_fixture():
    verify_source()
    verify_package()
    run('original-gui-test-dependencies', ['npm.cmd', 'ci', '--prefix', 'apps/gui'], 1200)
    # Same original package/bin/target/profile. Only the scripted agent is built.
    run('original-acp-fixture', ['cargo', 'build', '--locked', '--release', '--target', TARGET,
                               '-p', 'khor-acp', '--bin', 'acp-stub'], 5400)
    stub = root / 'frozen-msi-target' / TARGET / 'release/acp-stub.exe'
    assert stub.is_file()
    save('acp-fixture.json', dict(source=BUILD, tree=TREE, path=str(stub), sha256=digest(stub),
         bytes=stub.stat().st_size, productAppRebuilt=False, originalCommandAndSource=True))
    verify_source()
    verify_package()


def installed():
    verify_source()
    verify_package()
    fixture = json.loads((output / 'acp-fixture.json').read_text())
    stub = Path(fixture['path'])
    assert fixture['source'] == BUILD and digest(stub) == fixture['sha256']
    command = ['python', 'scripts/check-desktop-installer.py', '--package', str(msi),
               '--expected-source', BUILD, '--acp-fixture', str(stub), '--native-drag',
               '--desktop-parity', '--output', str(output / 'installation.json')]
    run('original-installed-gate', command, 5400)
    result = json.loads((output / 'installation.json').read_text())
    assert result['validation']['test_source'] == BUILD
    assert result['validation']['package_source'] == BUILD
    assert result['validation']['resident_start_stop'] and result['validation']['app_launch']
    for key in ['installed_acp_conversation', 'installed_native_file_drag',
                'installed_system_text_and_remote_file_handoff', 'installed_paired_node_attachment']:
        assert result[key] is True
    verify_source()
    verify_package()
    save('completion.json', dict(originalRun=ORIGINAL_RUN, source=BUILD, tree=TREE,
         frozenMSISHA256=digest(msi), originalInstallUninstallGatePassed=True,
         appRebuilt=False, originalSourceAndAssertionsUnmodified=True,
         currentMigrationSourceQualified=False, wholeGoalComplete=False))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('phase', choices=['prepare', 'fixture', 'installed'])
    args = parser.parse_args()
    assert os.name == 'nt' and os.environ.get('GITHUB_ACTIONS') == 'true'
    root = Path(os.environ['RUNNER_TEMP'])
    product = root / 'frozen-msi-source'
    package = root / 'frozen-msi-product'
    msi = package / 'khor-windows-x86_64.msi'
    output = root / 'frozen-msi-evidence'
    output.mkdir(exist_ok=True)
    try:
        {'prepare': prepare, 'fixture': build_fixture, 'installed': installed}[args.phase]()
    except BaseException:
        (output / (args.phase + '-failure.log')).write_text(traceback.format_exc(), encoding='utf-8')
        raise
