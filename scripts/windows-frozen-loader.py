"""Diagnose the archived EXE and original controls; no product rebuild or installation."""
from pathlib import Path
import ctypes
from ctypes import wintypes
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import time
import xml.etree.ElementTree as ET

from windows_pe import imports, section_digests


def sha(path):
    h = hashlib.sha256()
    with path.open('rb') as stream:
        for chunk in iter(lambda: stream.read(1024**2), b''):
            h.update(chunk)
    return h.hexdigest()


assert os.name == 'nt'
assert re.fullmatch(r'[0-9]+', os.environ['ORIGINAL_RUN'])
expected = os.environ['FROZEN_SHA']
assert re.fullmatch(r'[0-9a-f]{64}', expected)
root = Path(os.environ['RUNNER_TEMP'])
output = root / 'loader-evidence'
output.mkdir()
original = root / 'original-owner-receipts'
prepared = json.loads((root / 'source-package/source.json').read_text())
source = json.loads((original / 'source.json').read_text())
frozen = json.loads((original / 'native-owner/frozen.json').read_text())
assert prepared['base_commit'] == source['base_commit'] and prepared['tree'] == source['tree']
assert prepared['dirty'] is False and source['dirty'] is False
assert frozen['sha256'] == expected
assert frozen['artifact']['profile']['opt_level'] == '3'
assert frozen['artifact']['profile']['test'] and not frozen['artifact']['profile']['debug_assertions']
programs = list((root / 'original-owner-package').rglob('khor-window-transport-tests.exe'))
assert len(programs) == 1
program = programs[0]
assert sha(program) == expected and program.stat().st_size == frozen['bytes']
private = root / 'frozen-owner-private'
for name in ['home', 'runtime', 'tmp']:
    (private / name).mkdir(parents=True, exist_ok=False)
environment = os.environ.copy()
environment.update(HOME=str(private / 'home'), USERPROFILE=str(private / 'home'),
                   KHOR_HOME=str(private / 'home/store'), KHOR_RUNTIME_DIR=str(private / 'runtime'),
                   TMP=str(private / 'tmp'), TEMP=str(private / 'tmp'), TMPDIR=str(private / 'tmp'))
for name in ['RUST_MIN_STACK', 'TOKIO_WORKER_THREADS', 'KHOR_VENDOR_HOME', 'CODEX_HOME',
             'CLAUDE_CONFIG_DIR', 'SSH_AUTH_SOCK', 'GH_TOKEN', 'GITHUB_TOKEN',
             'OPENAI_API_KEY', 'ANTHROPIC_API_KEY']:
    environment.pop(name, None)
command = [str(program), 'window_transport::tests::', '--list']
start = time.monotonic()
result = subprocess.run(command, env=environment, cwd=private, capture_output=True, timeout=30)
(output / 'inventory.stdout.log').write_bytes(result.stdout)
(output / 'inventory.stderr.log').write_bytes(result.stderr)
launch = dict(command=command, exit=result.returncode, exitHex=hex(result.returncode & 0xffffffff),
              elapsedSeconds=time.monotonic() - start)
(output / 'launch.json').write_text(json.dumps(launch, indent=2) + '\n')
linked = imports(program)
(output / 'imports.json').write_text(json.dumps(linked, indent=2) + '\n')

# Inspect only addresses. DONT_RESOLVE_DLL_REFERENCES avoids calling DllMain
# or any imported function. This happens after the unmodified child launch.
kernel = ctypes.WinDLL('kernel32', use_last_error=True)
load = kernel.LoadLibraryExW
load.argtypes = [wintypes.LPCWSTR, wintypes.HANDLE, wintypes.DWORD]
load.restype = wintypes.HMODULE
address = kernel.GetProcAddress
address.argtypes = [wintypes.HMODULE, ctypes.c_void_p]
address.restype = ctypes.c_void_p
filename = kernel.GetModuleFileNameW
filename.argtypes = [wintypes.HMODULE, wintypes.LPWSTR, wintypes.DWORD]
filename.restype = wintypes.DWORD
free = kernel.FreeLibrary
free.argtypes = [wintypes.HMODULE]
free.restype = wintypes.BOOL
probes = []
for entry in linked:
    row = dict(dll=entry['dll'], delay=entry['delay'], symbols=len(entry['symbols']))
    ctypes.set_last_error(0)
    handle = load(entry['dll'], None, 1)
    if not handle:
        row['loadError'] = ctypes.get_last_error()
    else:
        try:
            text = ctypes.create_unicode_buffer(32768)
            assert filename(handle, text, len(text))
            path = Path(text.value)
            row.update(resolved=str(path), sha256=sha(path), missing=[])
            for symbol in entry['symbols']:
                keep = ctypes.create_string_buffer(symbol['name'].encode('ascii')) if 'name' in symbol else None
                pointer = ctypes.cast(keep, ctypes.c_void_p) if keep is not None else ctypes.c_void_p(symbol['ordinal'])
                if not address(handle, pointer):
                    row['missing'].append(symbol)
        finally:
            free(handle)
    probes.append(row)
assert sha(program) == expected
receipt = dict(originalRun=os.environ['ORIGINAL_RUN'], originalSource=source, preparedSource=prepared,
               originalFrozen=frozen, program=str(program), frozenSHA256=expected, launch=launch,
               imports=probes, probeResolutionScope='Python diagnostic process, not a capture of child DLL loads',
               os=platform.platform(), windowsVersion=list(platform.win32_ver()),
               path=environment.get('PATH', ''), defaultThreadStacks=True,
               testsExecuted=False, productRebuilt=False, installedAcceptance=False,
               scope='Unchanged EXE launch and address diagnostics only; any later resource experiment and five-control result have separate receipts')
(output / 'loader-probe.json').write_text(json.dumps(receipt, indent=2) + '\n')
print(json.dumps({'launch': launch, 'missing': [p for p in probes if p.get('loadError') or p.get('missing')]}))
assert result.returncode & 0xffffffff in (0, 0xc0000139), 'Unexpected launch failure; retain diagnostics'
test_program = program
test_digest = expected
inventory = result.stdout
sidecar_result = None
if result.returncode:
    sidecar = program.with_name(program.name + '.manifest')
    sidecar.write_text('''<?xml version="1.0" encoding="utf-8"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
</assembly>
''', encoding='utf-8')
    sidecar_result = subprocess.run(command, env=environment, cwd=private, capture_output=True, timeout=30)
    (output / 'sidecar-inventory.stdout.log').write_bytes(sidecar_result.stdout)
    (output / 'sidecar-inventory.stderr.log').write_bytes(sidecar_result.stderr)
    sidecar_receipt = dict(exit=sidecar_result.returncode, originalSHA256Still=sha(program),
                           sidecarSHA256=sha(sidecar), sidecar=sidecar.read_text(), originalExeModified=False)
    (output / 'sidecar-experiment.json').write_text(json.dumps(sidecar_receipt, indent=2) + '\n')
    assert sha(program) == expected
    if sidecar_result.returncode == 0:
        inventory = sidecar_result.stdout
if result.returncode and sidecar_result.returncode:
    # A controlled resource-only experiment, after preserving the original
    # failure. The archived original is never modified, rebuilt or repacked.
    assert any(e['dll'].lower() == 'comctl32.dll' and
               {'name': 'TaskDialogIndirect'} in e['symbols'] for e in linked)
    tools = list((Path(os.environ['ProgramFiles(x86)']) / 'Windows Kits/10/bin').glob('*/x64/mt.exe'))
    assert tools, 'Windows SDK manifest tool unavailable; original diagnostics retained'
    mt = sorted(tools, key=lambda p: p.parent.parent.name)[-1]
    extracted = output / 'original.manifest'
    extraction = subprocess.run([str(mt), f'-inputresource:{program};#1', '-out:' + str(extracted)],
                                capture_output=True, timeout=30)
    (output / 'manifest-extract.log').write_bytes(extraction.stdout + extraction.stderr)
    namespace = 'urn:schemas-microsoft-com:asm.v1'
    ET.register_namespace('', namespace)
    if extraction.returncode == 0:
        assembly = ET.fromstring(extracted.read_bytes())
    else:
        assembly = ET.Element('{' + namespace + '}assembly', manifestVersion='1.0')
    assert not any(e.attrib.get('name') == 'Microsoft.Windows.Common-Controls'
                   for e in assembly.iter()), 'Original has Common Controls activation; investigate another cause'
    dependency = ET.SubElement(assembly, '{' + namespace + '}dependency')
    dependent = ET.SubElement(dependency, '{' + namespace + '}dependentAssembly')
    ET.SubElement(dependent, '{' + namespace + '}assemblyIdentity', {
        'type': 'win32', 'name': 'Microsoft.Windows.Common-Controls', 'version': '6.0.0.0',
        'processorArchitecture': '*', 'publicKeyToken': '6595b64144ccf1df', 'language': '*',
    })
    merged = output / 'common-controls.manifest'
    ET.ElementTree(assembly).write(merged, encoding='utf-8', xml_declaration=True)
    test_program = output / 'manifest-only-control.exe'
    shutil.copy2(program, test_program)
    sections_before = section_digests(program)
    changed = subprocess.run([str(mt), '-manifest', str(merged), f'-outputresource:{test_program};#1'],
                             capture_output=True, timeout=30)
    (output / 'manifest-apply.log').write_bytes(changed.stdout + changed.stderr)
    assert changed.returncode == 0
    sections_after = section_digests(test_program)
    assert {k: v for k, v in sections_before.items() if k != '.rsrc'} == {
        k: v for k, v in sections_after.items() if k != '.rsrc'
    }, 'A resource experiment must not change any code or other original section'
    test_digest = sha(test_program)
    command = [str(test_program), 'window_transport::tests::', '--list']
    after = subprocess.run(command, env=environment, cwd=private, capture_output=True, timeout=30)
    (output / 'manifest-inventory.stdout.log').write_bytes(after.stdout)
    (output / 'manifest-inventory.stderr.log').write_bytes(after.stderr)
    experiment = dict(originalExit=launch['exit'], exit=after.returncode, copySHA256=test_digest,
                      originalSHA256Still=sha(program), originalSections=sections_before,
                      manifestOnlySections=sections_after, command=command, productCodeChanged=False)
    (output / 'manifest-experiment.json').write_text(json.dumps(experiment, indent=2) + '\n')
    assert after.returncode == 0, 'Common Controls experiment did not repair launch'
    inventory = after.stdout
prefix = 'window_transport::tests::'
expected_names = sorted(prefix + name for name in [
    'window_transport_admits_only_the_window_and_its_credential',
    'window_transport_answers_preflight_without_running_a_command',
    'shared_window_commands_use_managed_starting_and_stopped_state',
    'shared_window_external_search_uses_fixed_root_and_original_reply',
    'shared_window_owned_commands_use_actual_node_and_refuse_retired_owner',
])
inventory_text = inventory.decode('utf-8').replace('\r\n', '\n')
assert sorted(re.findall(r'^([^ \r\n]+): test$', inventory_text, re.M)) == expected_names
command = [str(test_program), prefix, '--include-ignored', '--show-output', '--test-threads=1']
with (output / 'original-five-tests.log').open('wb') as stream:
    tests = subprocess.run(command, env=environment, cwd=private, stdout=stream,
                           stderr=subprocess.STDOUT, timeout=300)
log = (output / 'original-five-tests.log').read_text(encoding='utf-8')
counts = re.findall(r'test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;', log)
executed = re.findall(r'^test (\S+) \.\.\. (ok|FAILED)$', log, re.M)
observed = [json.loads(line.split('WINDOW_SHARED_OWNER ', 1)[1]) for line in log.splitlines()
            if 'WINDOW_SHARED_OWNER ' in line]
test_receipt = dict(exit=tests.returncode, counts=counts, executed=executed, observations=observed,
                    command=command, originalSource=source, frozenSHA256=expected,
                    testProgramSHA256=test_digest, resourceExperiment=test_program != program,
                    externalManifest=sidecar_result is not None and sidecar_result.returncode == 0,
                    defaultThreadStacks=True, productRebuilt=False, installedAcceptance=False)
(output / 'original-five-result.json').write_text(json.dumps(test_receipt, indent=2) + '\n')
assert sha(program) == expected and sha(test_program) == test_digest
assert tests.returncode == 0 and counts == [('5', '0', '0')]
assert sorted(executed) == sorted((name, 'ok') for name in expected_names)
assert len(observed) == 3
assert any(v.get('startingAndStopped') and v.get('noIdentityOrWrite') for v in observed)
assert any(v.get('wireOnlyExternal') and v.get('originalFieldsAndOrder') and
           v.get('fixedRoot') and v.get('noIdentity') for v in observed)
assert any(v.get('actualServeReady') and v.get('nonhosting') and v.get('constructorFenceProved')
           and v.get('endpointWithdrawn') and v.get('actualWrite') and v.get('retiredRefused')
           and v.get('noReplacementContact') for v in observed)
