"""Native receipt regression using the frozen real package and unchanged fixture."""
from pathlib import Path
import ctypes
from ctypes import wintypes
import hashlib
import importlib.util
import json
import os
import re
import shutil
import subprocess
import sys
import time
import traceback
from windows_cleanup_diagnostics import cleanup_error

CONTROL = Path(__file__).resolve().parent
PREFIX = 'runtime-windows-duplicate-cleanup-diagnostics'
PRIVATE = Path(os.environ['RUNNER_TEMP']) / (PREFIX + '-private')
REPORT = Path(os.environ['RUNNER_TEMP']) / (PREFIX + '-evidence')
SOURCE = PRIVATE / 'source'
CONFIG = json.loads((CONTROL / 'runtime-windows-msi-live-upgrade.json').read_text())


def digest(path):
    h = hashlib.sha256()
    with Path(path).open('rb') as f:
        for block in iter(lambda: f.read(1024 * 1024), b''): h.update(block)
    return h.hexdigest()


def write(name, value):
    (REPORT / name).write_text(json.dumps(value, indent=2) + '\n', encoding='utf-8')


def birth(handle):
    kernel = ctypes.WinDLL('kernel32', use_last_error=True)
    kernel.GetProcessTimes.argtypes = [wintypes.HANDLE] + [ctypes.c_void_p] * 4
    kernel.GetProcessTimes.restype = wintypes.BOOL
    times = [ctypes.c_uint64() for _ in range(4)]
    assert kernel.GetProcessTimes(wintypes.HANDLE(int(handle)), *(ctypes.byref(v) for v in times))
    return times[0].value


def source_inventory():
    result = {}
    rows = subprocess.check_output(['git','-C',str(SOURCE),'ls-tree','-rz','HEAD'])
    for raw in rows.split(b'\0'):
        if not raw: continue
        head, name = raw.split(b'\t', 1); mode, kind, oid = head.decode().split()
        name = os.fsdecode(name); path = SOURCE / name
        assert kind == 'blob' and mode in ('100644', '100755') and not path.is_symlink()
        data = path.read_bytes()
        assert hashlib.sha1(b'blob '+str(len(data)).encode()+b'\0'+data).hexdigest() == oid
        result[name] = dict(mode=mode, blob=oid, bytes=len(data), sha256=hashlib.sha256(data).hexdigest())
    assert len(result) == 3576
    assert not subprocess.check_output(['git','-C',str(SOURCE),'status','--porcelain'])
    return result


def prepare():
    assert os.name == 'nt' and os.environ.get('GITHUB_ACTIONS') == 'true'
    assert re.fullmatch('[0-9a-f]{32}', os.environ['DUPLICATE_REQUEST_ID'])
    PRIVATE.mkdir(mode=0o700); REPORT.mkdir(mode=0o700)
    assert shutil.disk_usage(PRIVATE).free >= CONFIG['minimumDiskBytes']
    class MemoryStatus(ctypes.Structure):
        _fields_ = [('length', ctypes.c_uint32), ('load', ctypes.c_uint32)] + [
            (n, ctypes.c_uint64) for n in ['totalPhysical','availablePhysical','totalPage','availablePage',
                                        'totalVirtual','availableVirtual','availableExtended']]
    memory = MemoryStatus(); memory.length = ctypes.sizeof(memory)
    assert ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(memory))
    assert memory.availablePhysical >= CONFIG['minimumMemoryBytes']
    assert not any(os.environ.get(n) for n in ['RUST_MIN_STACK','TOKIO_WORKER_THREADS','RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS'])
    for name, key in [('home','HOME'),('run','XDG_RUNTIME_DIR'),('tmp','TMPDIR')]:
        p = PRIVATE / name; p.mkdir(mode=0o700); os.environ[key] = str(p)
    os.environ.update(UPGRADE_PRIVATE=str(PRIVATE), REPORT_DIR=str(REPORT), SOURCE_PACKAGE=str(CONTROL))
    packet = Path(os.environ['RUNNER_TEMP']) / 'duplicate-serve-frozen-source'
    info = json.loads((packet / 'source.json').read_text())
    assert info['base_commit'] == CONFIG['source'] == 'dea044abf10d6ab4069d6030ca55c3f2d0ded750'
    assert info['tree'] == CONFIG['tree'] == 'd3058b08a3c1a6a87e3dff7ccc21e9f121c20e84'
    assert info['snapshot_commit'] == CONFIG['producerSnapshot'] and not info['dirty']
    assert info['build_commit'] == CONFIG['packageBuildSource'] == 'ebf4fdf940a98ecdb3d7880247e36fea2a7c90ad'
    bare = PRIVATE / 'source.git'
    clean = dict(os.environ, GIT_CONFIG_NOSYSTEM='1', GIT_CONFIG_GLOBAL=os.devnull)
    subprocess.run(['git','init','--bare','--template=',str(bare)],env=clean,check=True,capture_output=True)
    shutil.copytree(packet/'source.git/objects', bare/'objects', dirs_exist_ok=True)
    shallow = packet / 'source.git/shallow'
    if shallow.exists(): shutil.copyfile(shallow, bare/'shallow')
    git = lambda *args: subprocess.run(['git','-c','core.hooksPath='+os.devnull,'--git-dir='+str(bare),*args],
        env=clean,check=True,capture_output=True)
    git('update-ref','refs/heads/source',info['build_commit']); git('symbolic-ref','HEAD','refs/heads/source')
    git('fsck','--strict')
    subprocess.run(['git','-c','core.hooksPath='+os.devnull,'clone','--no-hardlinks','--config','core.autocrlf=false',
        '--config','core.longpaths=true',str(bare),str(SOURCE)],env=clean,check=True,capture_output=True)
    subprocess.run(['git','-C',str(SOURCE),'remote','remove','origin'],env=clean,check=True)
    assert subprocess.check_output(['git','-C',str(SOURCE),'rev-parse','HEAD^{tree}'],text=True).strip() == CONFIG['tree']
    before = source_inventory(); write('source-before.json', before); write('source.json', info)
    package = Path(os.environ['RUNNER_TEMP']) / 'duplicate-serve-frozen-package'
    for member in CONFIG['members']:
        p = package / member['name']
        assert not p.is_symlink() and p.stat().st_size == member['bytes'] and digest(p) == member['sha256']
    msi = package / CONFIG['members'][0]['name']
    seven = Path(os.environ['ProgramFiles']) / '7-Zip/7z.exe'; assert seven.is_file()
    extracted = PRIVATE / 'payload'; extracted.mkdir(mode=0o700)
    names = ['Bin_khor.exe','Bin_khor_server.exe','Bin_khor_session_host.exe']
    value = subprocess.run([str(seven),'x','-y','-o'+str(extracted),str(msi),*names],stdin=subprocess.DEVNULL,
        capture_output=True,text=True,timeout=180)
    assert value.returncode == 0 and {p.name for p in extracted.iterdir()} == set(names)
    selected = PRIVATE / 'selected'; selected.mkdir(mode=0o700)
    physical = {}
    for member, name, key in zip(names, ['khor.exe','khor-server.exe','khor-session-host.exe'],
            ['currentCliSHA256','currentServerSHA256','currentHostSHA256']):
        p = selected / name; shutil.copyfile(extracted/member, p)
        assert digest(p) == CONFIG[key]; physical[name] = dict(bytes=p.stat().st_size,sha256=digest(p))
    write('physical-inputs.json',dict(configSHA256=digest(CONTROL/'runtime-windows-msi-live-upgrade.json'),
        programFiles=physical,msiSHA256=digest(msi),originalMembers=CONFIG['members'],source=CONFIG['source'],
        tree=CONFIG['tree'],sourceBuild=info['build_commit'],producerRun=48228778433,
        noMsiTransactionAndNoProductBuild=True,request=os.environ['DUPLICATE_REQUEST_ID'],
        sourcePacketMetadataSHA256=digest(packet/'source.json')))
    return before


def native_case():
    spec = importlib.util.spec_from_file_location('original_windows_live_fixture', CONTROL/'runtime-windows-live-fixture.py')
    module = importlib.util.module_from_spec(spec); spec.loader.exec_module(module)
    fixture = None
    result = dict(exit=1,receiptRegressionOnly=True,wholeGoalComplete=False,noMsiTransactionOrProductBuild=True)
    try:
        fixture = module.Fixture(SOURCE/'scripts/check-desktop-installer.py')
        fixture.program = PRIVATE/'selected/khor.exe'
        fixture.env['KHOR_RUNTIME_INSTALL_SOURCE'] = str(fixture.program)
        package = Path(os.environ['RUNNER_TEMP'])/'duplicate-serve-frozen-package'
        os.environ['MSI_LIVE_STUB'] = str(package/CONFIG['members'][2]['name'])
        fixture.store.mkdir(mode=0o700,exist_ok=True)
        (fixture.store/'relays.json').write_text('{"relays":[],"only_mine":true}\n',encoding='utf-8')
        keeper = fixture.launch('duplicate-baseline')
        node = fixture.resident(CONFIG['currentServerSHA256'],dedicated=True)
        fixture.client = fixture.browser(); pair = fixture.open_pair('before-duplicate-serve')
        chat = fixture.chat(fixture.client,pair['dialog']); ask = fixture.pending(fixture.client,chat,'before-duplicate-serve')
        keeper_identity = fixture.same(fixture.keepers[0][1],physical=False)
        receipt = fixture.store/'serve.pid'; before = receipt.read_text()
        assert int(before.strip()) == keeper.pid
        fixture.record('original_work_and_registration_ready',keeper=keeper_identity,resident=node,pair=pair,pendingAsk=ask,
            originalServePid=before)
        outpath = fixture.root/'duplicate.stdout.private'; errpath = fixture.root/'duplicate.stderr.private'
        with outpath.open('xb') as out, errpath.open('xb') as err:
            startup = subprocess.STARTUPINFO(); startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW; startup.wShowWindow = subprocess.SW_HIDE
            duplicate = subprocess.Popen([str(fixture.program),'serve'],cwd=fixture.home,env=fixture.env,
                stdin=subprocess.DEVNULL,stdout=out,stderr=err,creationflags=subprocess.CREATE_NEW_CONSOLE,startupinfo=startup)
            duplicate_birth = birth(duplicate._handle)
            observed = fixture.identity(duplicate.pid,physical=False)
            if observed is not None: fixture.adopt(observed)
            try: duplicate.wait(timeout=30)
            except subprocess.TimeoutExpired:
                actual = fixture.identity(duplicate.pid,physical=False)
                if actual is not None:
                    assert actual['birth'] == duplicate_birth; fixture.stop(actual)
                duplicate.wait(timeout=15)
                raise
        after = receipt.read_text()
        fixture.same(keeper_identity,physical=False)
        fixture.same(node)
        assert fixture.host_info(pair['terminal']) == pair['terminalHost']
        assert fixture.host_info(pair['dialog']) == pair['dialogHost']
        assert fixture.generation(pair['terminal']) == pair['generation']
        with fixture.client.attach(pair['terminal']) as view: fixture.echo(fixture.client,view,'AfterDuplicateServe')
        approval = fixture.finish(fixture.client,chat,ask)
        result.update(originalKeeper=keeper_identity,originalNode=node,originalPair=pair,
            originalServePid=before,afterDuplicateServePid=after,receiptPreserved=before==after,
            duplicate=dict(pid=duplicate.pid,birth=duplicate_birth,exit=duplicate.returncode,
                stdoutSHA256=digest(outpath),stderrSHA256=digest(errpath)),
            sameKeeperNodeHostsChildrenAndPtyGenerationAfterDuplicate=True,afterDuplicatePtyEchoPassed=True,
            pendingApprovalProcessedOnce=approval)
        fixture.record('duplicate_attempt_and_original_work_observed',**result)
        assert before == after, 'Duplicate serve overwrote the original keeper registration'
        result['exit'] = 0
    except BaseException as error:
        result.update(errorType=type(error).__name__,stack=traceback.format_tb(error.__traceback__))
    finally:
        errors = []
        if fixture is not None:
            for _, row in fixture.keepers:
                try: fixture.stop(row)
                except BaseException as error: errors.append(cleanup_error('stop_keeper', error, fixture))
            fixture.program = None
            try: fixture.close()
            except BaseException as error: errors.append(cleanup_error('owned_close', error, fixture))
        result['ownedCleanupPassed'] = fixture is not None and not errors
        if errors: result.update(exit=1,cleanupErrors=errors)
        write('duplicate-result.json',result)
    return result['exit']


def cold_cases():
    spec = importlib.util.spec_from_file_location('original_cold_fixture', CONTROL/'runtime-windows-live-fixture.py')
    module = importlib.util.module_from_spec(spec); spec.loader.exec_module(module)
    rows = []
    for index in range(6):
        fixture = None; row = dict(index=index,exit=1)
        parent = PRIVATE/('cold-'+str(index)); parent.mkdir(mode=0o700)
        report = REPORT/('cold-'+str(index)); report.mkdir(mode=0o700)
        os.environ.update(UPGRADE_PRIVATE=str(parent),REPORT_DIR=str(report))
        try:
            fixture = module.Fixture(SOURCE/'scripts/check-desktop-installer.py')
            fixture.program = PRIVATE/'selected/khor.exe'
            fixture.env['KHOR_RUNTIME_INSTALL_SOURCE'] = str(fixture.program)
            package = Path(os.environ['RUNNER_TEMP'])/'duplicate-serve-frozen-package'
            os.environ['MSI_LIVE_STUB'] = str(package/CONFIG['members'][2]['name'])
            fixture.store.mkdir(mode=0o700,exist_ok=True)
            (fixture.store/'relays.json').write_text('{"relays":[],"only_mine":true}\n',encoding='utf-8')
            # Two actual cold CLI entries, without serializing on readiness.
            children = []
            for attempt in range(2):
                log = (fixture.root/('live-cold-'+str(attempt)+'-resident.private.log')).open('wb')
                fixture.logs.append(log)
                startup = subprocess.STARTUPINFO(); startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW; startup.wShowWindow = subprocess.SW_HIDE
                child = subprocess.Popen([str(fixture.program),'serve'],cwd=fixture.home,env=fixture.env,
                    stdin=subprocess.DEVNULL,stdout=log,stderr=log,creationflags=subprocess.CREATE_NEW_CONSOLE,startupinfo=startup)
                born = birth(child._handle)
                identity = fixture.identity(child.pid,physical=False)
                if identity is not None: fixture.adopt(identity)
                else: identity = dict(pid=child.pid,birth=born,image=str(fixture.program))
                fixture.keepers.append((child,identity)); children.append((child,identity))
            node = fixture.resident(CONFIG['currentServerSHA256'],dedicated=True)
            time.sleep(1)
            live = [fixture.identity(p.pid,physical=False) for p,_ in children]
            active = [value for value in live if value is not None]
            registered = (fixture.store/'serve.pid').read_text()
            parents = fixture.process_parents()
            nodes = []
            for pid, owner in parents.items():
                if owner not in {p.pid for p,_ in children}: continue
                value = fixture.identity(pid,physical=False)
                if value is None or Path(value['image']).name.lower() != 'khor-server.exe': continue
                assert fixture.root.resolve() in Path(value['image']).resolve().parents
                value = fixture.identity(pid); assert value['sha256'] == CONFIG['currentServerSHA256']
                fixture.adopt(value); nodes.append(value)
            row.update(launched=[dict(pid=p.pid,birth=v['birth'],exit=p.poll())for p,v in children],
                activeKeepers=active,recordedKeeper=registered,resident=node,liveOwnedNodes=nodes,
                residentParent=parents.get(node['pid']))
            fixture.client = fixture.browser(); pair = fixture.open_pair('cold-'+str(index))
            chat = fixture.chat(fixture.client,pair['dialog']); ask = fixture.pending(fixture.client,chat,'cold-'+str(index))
            with fixture.client.attach(pair['terminal']) as view: fixture.echo(fixture.client,view,'ColdOwnership'+str(index))
            approval = fixture.finish(fixture.client,chat,ask)
            row.update(pair=pair,onceOnlyApproval=approval,realPtyAndAcpPassed=True,
                receiptMatchesSoleLiveKeeper=len(active)==1 and int(registered.strip())==active[0]['pid'])
            fixture.record('concurrent_cold_registration_observed',**row)
            assert len(active) == len(nodes) == 1 and nodes[0] == node
            assert parents[node['pid']] == active[0]['pid']
            assert row['receiptMatchesSoleLiveKeeper'], 'Concurrent cold serve published the losing keeper PID'
            row['exit'] = 0
        except BaseException as error:
            row.update(errorType=type(error).__name__,stack=traceback.format_tb(error.__traceback__))
        finally:
            errors = []
            if fixture is not None:
                for _, identity in fixture.keepers:
                    try: fixture.stop(identity)
                    except BaseException as error: errors.append(cleanup_error('stop_keeper', error, fixture))
                fixture.program = None
                try: fixture.close()
                except BaseException as error: errors.append(cleanup_error('owned_close', error, fixture))
            row['ownedCleanupPassed'] = fixture is not None and not errors
            if errors: row.update(exit=1,cleanupErrors=errors)
            rows.append(row)
    os.environ.update(UPGRADE_PRIVATE=str(PRIVATE),REPORT_DIR=str(REPORT))
    write('cold-results.json',dict(rows=rows,exit=0 if all(r['exit']==0 for r in rows)else 1,
        allThreeOriginalColdStartsRequired=True,additionalIndependentColdTrialCount=3,noMsiOrCompilerExecuted=True,wholeGoalComplete=False))
    return 0 if all(r['exit']==0 for r in rows)else 1


if __name__ == '__main__':
    if sys.argv[1:] == ['--native-case']:
        hot = native_case()
        cold = cold_cases()
        raise SystemExit(0 if hot == cold == 0 else 1)
    before = prepare()
    startup = subprocess.STARTUPINFO(); startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW; startup.wShowWindow = subprocess.SW_HIDE
    with (PRIVATE/'controller.stdout.private').open('xb') as out, (PRIVATE/'controller.stderr.private').open('xb') as err:
        child = subprocess.Popen([sys.executable,'-B','-S',str(Path(__file__).resolve()),'--native-case'],
            stdin=subprocess.DEVNULL,stdout=out,stderr=err,creationflags=subprocess.CREATE_NEW_CONSOLE,startupinfo=startup)
        child_birth = birth(child._handle)
        try: code = child.wait(timeout=420)
        except subprocess.TimeoutExpired:
            assert birth(child._handle) == child_birth
            child.kill(); child.wait(timeout=15); code = 124
    after = source_inventory(); write('source-after.json',after)
    write('controller-result.json',dict(exit=code,pid=child.pid,birth=child_birth,timeoutSeconds=420,
        sourceUnchanged=before==after,defaultStacks=True,noCompilerOrMsiExecuted=True,
        scriptSHA256=digest(__file__),fixtureSHA256=digest(CONTROL/'runtime-windows-live-fixture.py'),cleanupDiagnosticHelperSHA256=digest(CONTROL/'windows_cleanup_diagnostics.py'),
        wholeGoalComplete=False))
    assert before == after
    raise SystemExit(code)
