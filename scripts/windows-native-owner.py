"""Freeze and exercise the actual Windows Tauri transport test artifact."""
from pathlib import Path
import hashlib
import json
import os
import re
import shutil
import subprocess
from windows_pe import prepare_common_controls


def sha(path):
    h = hashlib.sha256()
    with path.open('rb') as stream:
        for chunk in iter(lambda: stream.read(1024**2), b''):
            h.update(chunk)
    return h.hexdigest()


def sources():
    names = subprocess.check_output(['git', 'ls-files', '-z']).decode().split('\0')
    return {name: sha(root / name) for name in names if name and (root / name).is_file()}


root = Path.cwd()
output = Path(os.environ['RUNNER_TEMP']) / 'installed-evidence'
work = output / 'native-owner'
work.mkdir()
target = os.environ['TARGET']
assert target == 'x86_64-pc-windows-msvc'
assert os.environ['CARGO_BUILD_JOBS'] == '1'
source_before = sources()
dirty_before = subprocess.check_output(['git', 'status', '--porcelain'], text=True)
build = ['cargo', 'test', '--locked', '--release', '--target', target, '-j1',
         '-p', 'khor-gui', '--lib', 'window_transport::tests::', '--no-run',
         '--message-format=json']
with (work / 'build.jsonl').open('wb') as stdout, (work / 'build.log').open('wb') as stderr:
    subprocess.run(build, stdout=stdout, stderr=stderr, check=True, timeout=10800)
rows = [json.loads(line) for line in (work / 'build.jsonl').read_text().splitlines()]
assert rows[-1] == {'reason': 'build-finished', 'success': True}
artifacts = [r for r in rows if r.get('reason') == 'compiler-artifact' and
             r.get('target', {}).get('name') == 'khor_gui' and r.get('executable')
             and r.get('profile', {}).get('test')]
assert len(artifacts) == 1
artifact = artifacts[0]
assert Path(artifact['manifest_path']) == root / 'apps/gui/src-tauri/Cargo.toml'
assert artifact['profile']['opt_level'] == '3' and not artifact['profile']['debug_assertions']
original = Path(artifact['executable'])
compiled = work / 'compiled-window-transport-tests.exe'
shutil.copy2(original, compiled)
compiled.chmod(0o500)
compiled_digest = sha(compiled)
assert sha(original) == compiled_digest
program = work / 'khor-window-transport-tests.exe'
shutil.copy2(original, program)
activation = prepare_common_controls(program, work)
program.chmod(0o500)
digest = sha(program)
assert sha(original) == sha(compiled) == compiled_digest
(work / 'frozen.json').write_text(json.dumps(dict(artifact=artifact, sha256=digest,
                                                bytes=program.stat().st_size,
                                                compiledSHA256=compiled_digest,
                                                activation=activation), indent=2) + '\n')
environment = os.environ.copy()
private = Path(os.environ['RUNNER_TEMP']) / 'native-owner-private'
for name in ['home', 'runtime', 'tmp']:
    (private / name).mkdir(parents=True, exist_ok=False)
environment.update(HOME=str(private / 'home'), USERPROFILE=str(private / 'home'),
                   KHOR_HOME=str(private / 'home' / 'store'),
                   KHOR_RUNTIME_DIR=str(private / 'runtime'), TMP=str(private / 'tmp'),
                   TEMP=str(private / 'tmp'), TMPDIR=str(private / 'tmp'))
for name in ['RUST_MIN_STACK', 'TOKIO_WORKER_THREADS', 'KHOR_VENDOR_HOME',
             'CODEX_HOME', 'CLAUDE_CONFIG_DIR', 'SSH_AUTH_SOCK', 'GH_TOKEN',
             'GITHUB_TOKEN', 'OPENAI_API_KEY', 'ANTHROPIC_API_KEY']:
    environment.pop(name, None)
prefix = 'window_transport::tests::'
expected = sorted(prefix + name for name in [
    'window_transport_admits_only_the_window_and_its_credential',
    'window_transport_answers_preflight_without_running_a_command',
    'shared_window_commands_use_managed_starting_and_stopped_state',
    'shared_window_external_search_uses_fixed_root_and_original_reply',
    'shared_window_owned_commands_use_actual_node_and_refuse_retired_owner',
])
inventory = subprocess.check_output([str(program), prefix, '--list'], env=environment,
                                    cwd=private, text=True, encoding='utf-8', timeout=30)
(work / 'inventory.log').write_text(inventory, encoding='utf-8')
listed = re.findall(r'^([^ ]+): test$', inventory, re.M)
assert sorted(listed) == expected
command = [str(program), prefix, '--include-ignored', '--show-output', '--test-threads=1']
with (work / 'tests.log').open('wb') as stream:
    result = subprocess.run(command, env=environment, cwd=private, stdout=stream,
                            stderr=subprocess.STDOUT, timeout=300)
assert sha(program) == digest
assert sha(compiled) == compiled_digest
log = (work / 'tests.log').read_text(encoding='utf-8')
counts = re.findall(r'test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;', log)
executed = re.findall(r'^test (\S+) \.\.\. (ok|FAILED)$', log, re.M)
observed = [json.loads(line.split('WINDOW_SHARED_OWNER ', 1)[1]) for line in log.splitlines()
            if 'WINDOW_SHARED_OWNER ' in line]
receipt = dict(build=build, command=command, sourceReceipt=json.loads((output / 'source.json').read_text()),
               exit=result.returncode, inventory=listed, executed=executed, counts=counts,
               observations=observed, frozenSHA256=digest, defaultThreadStacks=True,
               sourceFilesSHA256=source_before, sourceWorktreeDiffBefore=dirty_before,
               sourceGitTree=subprocess.check_output(['git','rev-parse','HEAD^{tree}'],text=True).strip(),
               testScope='Real Tauri dispatcher with mock window; actual owned Node and wire-only published fixture are distinct; not installed UI Busy acceptance')
(output / 'native-owner.json').write_text(json.dumps(receipt, indent=2) + '\n')
assert sources() == source_before
assert result.returncode == 0 and counts == [('5', '0', '0')]
assert sorted(executed) == sorted((name, 'ok') for name in expected)
assert len(observed) == 3
assert any(v.get('startingAndStopped') and v.get('noIdentityOrWrite') for v in observed)
assert any(v.get('wireOnlyExternal') and v.get('originalFieldsAndOrder') and
           v.get('fixedRoot') and v.get('noIdentity') for v in observed)
assert any(v.get('actualServeReady') and v.get('nonhosting') and v.get('constructorFenceProved')
           and v.get('endpointWithdrawn') and v.get('actualWrite') and v.get('retiredRefused')
           and v.get('noReplacementContact') for v in observed)
