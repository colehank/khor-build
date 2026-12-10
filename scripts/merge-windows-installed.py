"""Join actual same-source native and MSI results; never turn a missing stage green."""
from pathlib import Path
import os
import re
import shutil
from windows_stage_common import LAB, files, git_map, identity, read, sha, source_phase, write

ROOT = Path(os.environ['RUNNER_TEMP'])
OUT = ROOT / 'windows-joined'
RECEIPTS = OUT / 'receipts'
PACKAGE = OUT / 'test-package'
RECEIPTS.mkdir(parents=True)
PACKAGE.mkdir()


def unique(root, name):
    paths = list(root.rglob(name))
    assert len(paths) == 1 and paths[0].is_file() and not paths[0].is_symlink(), (name, paths)
    return paths[0]


def copy_receipts(origin, source_prefix):
    for path in origin.rglob('*'):
        assert not path.is_symlink()
        if not path.is_file():
            continue
        relative = path.relative_to(origin)
        if path.name.startswith('windows-source-') or path.name in ('shared-inputs.json', 'frontend.json'):
            relative = Path(source_prefix) / relative
        destination = RECEIPTS / relative
        if destination.exists():
            assert sha(destination) == sha(path), relative
        else:
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(path, destination)


def verify():
    kit = ROOT / 'source-package'
    stages = ROOT / 'windows-stages'
    native = stages / 'windows-native-owner-receipts'
    installed = stages / 'windows-package-installed-receipts'
    native_images = stages / 'windows-native-owner-test-images'
    package_images = stages / 'windows-package-installed-test-package'
    shared = ROOT / 'windows-shared-inputs'
    source = read(kit / 'source.json')
    context = identity(source)
    assert source['dirty'] is False
    import json
    needs = json.loads(os.environ['WINDOWS_STAGE_NEEDS'])
    expected_jobs = ['prepare', 'windows-frontend', 'windows-native-owner', 'windows-package-installed']
    assert set(needs) == set(expected_jobs) and all(needs[j]['result'] == 'success' for j in expected_jobs)
    assert read(native / 'source.json') == read(installed / 'source.json') == read(shared / 'source.json') == source
    original = git_map(kit / 'source.git', source['build_commit'])
    common = read(shared / 'shared-inputs.json')
    assert common['identity'] == context and common['builtOnceAndSharedByBothWindowsWorkers']
    byte_manifest = files(shared)
    byte_manifest.pop('shared-inputs.json')
    assert byte_manifest == common['byteManifest']
    producer = source_phase(shared, 'after-frontend', 'windows-frontend', context)
    assert producer == common['sourceAfterFrontend']
    assert source_phase(shared, 'materialized', 'windows-frontend', context)['actualTrackedSHA256'] == original
    assert producer['originalGitSHA256'] == original
    assert sha(shared / 'frontend/lab-world.generated.json') == producer['actualTrackedSHA256'][LAB]
    for folder, job in [(native, 'windows-native-owner'), (installed, 'windows-package-installed')]:
        before = source_phase(folder, 'materialized', job, context)
        frontend = source_phase(folder, 'after-frontend', job, context)
        after = source_phase(folder, 'after-verification', job, context)
        assert before['originalGitSHA256'] == frontend['originalGitSHA256'] == after['originalGitSHA256'] == original
        assert before['actualTrackedSHA256'] == original
        assert frontend['actualTrackedSHA256'] == after['actualTrackedSHA256'] == producer['actualTrackedSHA256']
        assert read(folder / 'shared-inputs.json') == common
        assert read(folder / 'frontend.json') == common['frontend']
    frontend = common['frontend']
    assert frontend['source_sha'] == source['build_commit']
    assert frontend['run_id'] == context['runId'] and frontend['attempt'] == context['attempt']
    frontend_bytes = files(shared / 'frontend')
    frontend_bytes.pop('receipt.json')
    assert frontend_bytes == frontend['files']

    owner = read(native / 'native-owner.json')
    frozen = read(native / 'native-owner/frozen.json')
    assert owner['sourceReceipt'] == source and owner['sourceGitTree'] == source['tree']
    assert owner['sourceFilesSHA256'] == producer['actualTrackedSHA256']
    assert owner['exit'] == 0 and owner['defaultThreadStacks'] and owner['counts'] == [['5', '0', '0']]
    expected = sorted('window_transport::tests::' + name for name in [
        'window_transport_admits_only_the_window_and_its_credential',
        'window_transport_answers_preflight_without_running_a_command',
        'shared_window_commands_use_managed_starting_and_stopped_state',
        'shared_window_external_search_uses_fixed_root_and_original_reply',
        'shared_window_owned_commands_use_actual_node_and_refuse_retired_owner'])
    assert sorted(owner['inventory']) == expected
    parsed = re.findall(r'^test (window_transport::tests::\S+) \.\.\. (ok|FAILED)$',
                        (native / 'native-owner/tests.log').read_text(encoding='utf-8'), re.M)
    assert sorted(parsed) == sorted((name, 'ok') for name in expected)
    assert owner['executed'] == [list(row) for row in parsed]
    assert owner['command'][1:] == ['window_transport::tests::', '--include-ignored', '--show-output', '--test-threads=1']
    assert owner['build'] == ['cargo', 'test', '--locked', '--release', '--target', 'x86_64-pc-windows-msvc', '-j1', '-p', 'khor-gui', '--lib', 'window_transport::tests::', '--no-run', '--message-format=json']
    assert owner['frozenSHA256'] == frozen['sha256']
    observed = owner['observations']
    assert len(observed) == 3
    assert any(v.get('startingAndStopped') and v.get('noIdentityOrWrite') for v in observed)
    assert any(v.get('wireOnlyExternal') and v.get('originalFieldsAndOrder') and
               v.get('fixedRoot') and v.get('noIdentity') for v in observed)
    assert any(v.get('actualServeReady') and v.get('nonhosting') and v.get('constructorFenceProved')
               and v.get('endpointWithdrawn') and v.get('actualWrite') and v.get('retiredRefused')
               and v.get('noReplacementContact') for v in observed)
    profile = frozen['artifact']['profile']
    assert profile['opt_level'] == '3' and profile['test'] and not profile['debug_assertions']
    activation = frozen['activation']
    assert activation['originalCodeAndDataUnchanged']
    assert set(activation['preparedSections']) == set(activation['compiledSections']) | {'.rsrc'}
    assert all(activation['preparedSections'][n] == value for n, value in activation['compiledSections'].items())
    for filename, expected_sha in [('khor-window-transport-tests.exe', frozen['sha256']),
                                   ('compiled-window-transport-tests.exe', frozen['compiledSHA256'])]:
        image = unique(native_images, filename)
        assert sha(image) == expected_sha
        destination = PACKAGE / 'native-owner' / filename
        destination.parent.mkdir(exist_ok=True)
        shutil.copy2(image, destination)

    installation = read(installed / 'installation.json')
    package = read(installed / 'package.json')
    build = source['build_commit']
    assert package['source_sha'] == build and package['ui_revision'] == frontend['ui_revision']
    assert package['run_id'] == context['runId'] and package['attempt'] == context['attempt']
    assert package['agent_sha256'] == sha(shared / 'agent-dist/khor-agent')
    assert installation['cli']['build']['source'] == installation['app']['build']['source'] == build
    assert installation['cli']['contract'] == installation['app']['contract'] == package['program']['contract']
    validation = installation['validation']
    assert validation['test_source'] == validation['package_source'] == build
    assert validation['resident_start_stop'] and validation['app_launch']
    for key in [
        'installed_system_text_and_remote_file_handoff', 'installed_acp_conversation',
        'installed_powershell_commands', 'installed_powershell_interaction', 'installed_terminal_roundtrip',
        'installed_paired_node_terminal', 'installed_terminal_attachment_paths', 'installed_paired_node_attachment',
        'installed_native_file_drag', 'installed_native_caption', 'installed_workspace_preview',
        'installed_browser_lifecycle', 'installed_browser_borrowed_loopback']:
        assert installation[key] is True, key
    assert installation['installed_windows_shell_selection']
    msi = unique(package_images, 'khor-windows-x86_64.msi')
    wix = unique(package_images, 'msi-tables.json').parent
    expected_wix = {'main.wxs', 'LICENSE-MIT', 'provenance.json', 'msi-tables.json'}
    assert {p.name for p in wix.iterdir()} == expected_wix and wix.name == 'windows-wix'
    expected_package_files = {msi.name: dict(sha256=sha(msi), bytes=msi.stat().st_size)}
    for name in sorted(expected_wix):
        item = wix / name
        assert item.is_file() and not item.is_symlink()
        expected_package_files['windows-wix/' + name] = dict(sha256=sha(item), bytes=item.stat().st_size)
    assert package['files'] == expected_package_files
    provenance = read(wix / 'provenance.json')
    tables = read(wix / 'msi-tables.json')
    assert provenance['upstreamGitBlob'] == 'dec39dadb4bc9160d108d19094987ada2a6eb996'
    assert provenance['tauriCliVersion'] == '2.12.1'
    assert provenance['sourceSHA256'] == original['apps/gui/packaging/windows-runtime.wxs']
    assert provenance['templateSHA256'] == sha(wix / 'main.wxs')
    assert provenance['authoredBeforeBundlingAndSigning'] and provenance['noPostSigningMsiEditOrExternalTransform']
    assert tables['msiSHA256'] == sha(msi) and tables['readOnlyInspection'] and tables['noPostSigningMsiMutation']
    assert tables['productCode'].strip('{}').upper() == provenance['productCode']
    assert tables['sequence'] == dict(MoveFiles='3800', InstallExecute='3850', RemoveExistingProducts='3851',
                                     InstallFiles='4000', InstallFinalize='6600')
    assert read(unique(package_images, 'receipt.json')) == package
    for name in ['khor-windows-x86_64.msi', 'receipt.json', 'acp-stub.exe']:
        shutil.copy2(unique(package_images, name), PACKAGE / name)
    shutil.copytree(wix, PACKAGE / 'windows-wix')
    copy_receipts(native, 'native-source')
    copy_receipts(installed, 'package-source')
    write(RECEIPTS / 'windows-stage-join.json', dict(identity=context, stageResults=needs,
          actualNativeFivePassed=True, actualInstalledMsiScenariosPassed=True,
          onePhysicalFrontendAndAgentShared=True, originalGitSHA256=original,
          actualTrackedBuildInputSHA256=producer['actualTrackedSHA256'],
          declaredSyntheticLabFixtureDifferences=producer['trackedDifferences'],
          allOtherTrackedInputsUnchanged=True, nativePhysicalImagesAndMsiDigestVerified=True,
          testPackageFiles=files(PACKAGE), wholeGoalComplete=False,
          signedUpgradeRollbackQualified=False, actualInstalledFileOpenBusyQualified=False))


try:
    # Keep partial stage receipts on failed joins as well. Binary packages remain
    # separate, so the ordinary receipt collector never downloads large EXEs.
    stages = ROOT / 'windows-stages'
    for name in ['windows-frontend-receipts', 'windows-native-owner-receipts',
                 'windows-package-installed-receipts']:
        folder = stages / name
        if folder.is_dir():
            assert all(not p.is_symlink() for p in folder.rglob('*'))
            shutil.copytree(folder, RECEIPTS / 'raw-stages' / name)
    verify()
except Exception as error:
    write(RECEIPTS / 'windows-stage-join-failure.json', dict(
        errorType=type(error).__name__, error=str(error), qualified=False, wholeGoalComplete=False))
    raise
print('Joined actual same-source native and installed Windows receipts; global gates remain open.')
