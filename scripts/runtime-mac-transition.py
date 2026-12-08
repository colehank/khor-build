"""Build a real Mac CLI family and exercise a previous official release in a private fixture."""
from pathlib import Path
import gzip
import hashlib
import json
import mmap
import os
import platform
import shutil
import subprocess
import sys
import time
import traceback
import urllib.request

PACKAGE = Path(os.environ['SOURCE_PACKAGE']).resolve()
CONFIG = json.loads((PACKAGE / 'runtime-mac-transition.json').read_text())
SOURCE = Path(os.environ['TRANSITION_SOURCE']).resolve()
PRIVATE = Path(os.environ['TRANSITION_PRIVATE']).resolve()
REPORT = Path(os.environ['REPORT_DIR']).resolve()
TARGET = os.environ['CARGO_TARGET_DIR']

def sha(path):
    h = hashlib.sha256()
    with path.open('rb') as stream:
        for value in iter(lambda: stream.read(1024 ** 2), b''):
            h.update(value)
    return h.hexdigest()

def save(name, value):
    (REPORT / name).write_text(json.dumps(value, indent=2) + '\n')

def checked(name, command, env, timeout=10800, cleanup=False):
    if not cleanup:
        assert shutil.disk_usage(PRIVATE).free >= 10 * 2 ** 30, 'Native fixture disk safety stop'
    started = time.monotonic()
    out, err = PRIVATE / (name + '.stdout.log'), PRIVATE / (name + '.stderr.log')
    with out.open('wb') as stdout, err.open('wb') as stderr:
        result = subprocess.run(command, cwd=SOURCE, env=env, stdout=stdout, stderr=stderr, timeout=timeout)
    commands.append(dict(name=name, argv=[str(v) for v in command], exit=result.returncode,
                         elapsedSeconds=time.monotonic()-started, stdoutSHA256=sha(out), stderrSHA256=sha(err)))
    save('commands.json', commands)
    print(name + ': exit ' + str(result.returncode), flush=True)
    assert result.returncode == 0, name
    return out.read_text()

def native_info(path, operation, env):
    return json.loads(subprocess.check_output([str(path), operation], cwd=SOURCE, env=env, text=True, timeout=20))

def tracked():
    result = {}
    for row in subprocess.check_output(['git', 'ls-files', '--stage', '-z'], cwd=SOURCE).split(b'\0'):
        if not row:
            continue
        meta, raw = row.split(b'\t', 1)
        mode, blob, stage = meta.decode().split()
        assert stage == '0' and mode in ['100644', '100755']
        name = os.fsdecode(raw)
        path = SOURCE / name
        assert path.is_file() and not path.is_symlink()
        data = path.read_bytes()
        actual = hashlib.sha1(b'blob ' + str(len(data)).encode() + b'\0' + data).hexdigest()
        assert ('100755' if path.stat().st_mode & 0o111 else '100644') == mode
        result[name] = dict(mode=mode, expectedBlob=blob, actualBlob=actual, sha256=hashlib.sha256(data).hexdigest())
    return result

def restore_originals(before):
    after = tracked()
    changed = [name for name in before if before[name] != after[name]]
    unexpected = [name for name in changed if name != 'crates/update/updater.pub'
                  and not name.startswith('apps/gui/src/gen/')
                  and name != 'apps/gui/dev/lab/data/world.generated.json']
    save('source-changes-before-restore.json', dict(changed=changed, unexpected=unexpected,
        before=before, after=after, fixtureTrustChangeExplicit=True))
    for name in changed:
        data = subprocess.check_output(['git', 'cat-file', 'blob', before[name]['expectedBlob']], cwd=SOURCE)
        (SOURCE / name).write_bytes(data)
        (SOURCE / name).chmod(0o755 if before[name]['mode'] == '100755' else 0o644)
    assert tracked() == before
    save('source-after.json', dict(files=before, allOriginalTrackedBytesAndModesRestored=True))
    assert not unexpected, unexpected

def sign(signer, key, path, env):
    checked('sign-' + path.name, [str(signer), 'signer', 'sign', '--private-key-path', str(key),
        '--password', 'public-lab-fixture', str(path)], env, timeout=60)
    return Path(str(path) + '.sig').read_text().strip()

commands = []
os.umask(0o077)
assert platform.system() == 'Darwin' and os.environ['CARGO_BUILD_JOBS'] == '1'
assert PRIVATE.parent == Path(os.environ['RUNNER_TEMP']).resolve() and not PRIVATE.exists()
PRIVATE.mkdir(mode=0o700)
assert shutil.disk_usage(PRIVATE).free >= 20 * 2 ** 30, 'Original native Lab needs 20 GiB before starting'
REPORT.mkdir(mode=0o700, parents=True, exist_ok=True)
source = json.loads((PACKAGE / 'source.json').read_text())
assert source['base_commit'] == CONFIG['source'] and source['tree'] == CONFIG['tree']
assert source['snapshot_commit'] == os.environ['EXPECTED_SNAPSHOT'] and not source['dirty']
assert subprocess.check_output(['git', 'rev-parse', 'HEAD^{tree}'], cwd=SOURCE, text=True).strip() == CONFIG['tree']
before = tracked()
assert len(before) == 3576 and all(v['expectedBlob'] == v['actualBlob'] for v in before.values())
save('source-before.json', dict(source=source, files=before))
env = {k:v for k,v in os.environ.items() if not k.startswith(('KHOR_', 'TAURI_SIGNING_', 'APPLE_', 'IOS_CERTIFICATE', 'MAC_CERTIFICATE'))
       and k not in ['GH_TOKEN','GITHUB_TOKEN','SSH_AUTH_SOCK','RUST_MIN_STACK','TOKIO_WORKER_THREADS','LD_PRELOAD','MALLOC_CONF','MALLOC_ARENA_MAX',
                     'RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS','RUSTDOCFLAGS','RUSTC_WRAPPER','RUSTC_WORKSPACE_WRAPPER']}
for name in ['home', 'runtime', 'tmp']:
    (PRIVATE / name).mkdir(mode=0o700)
for name in ['user.npmrc', 'global.npmrc']:
    (PRIVATE / name).touch(mode=0o600, exist_ok=False)
env.update(HOME=str(PRIVATE/'home'), KHOR_HOME=str(PRIVATE/'home/store'), KHOR_RUNTIME_DIR=str(PRIVATE/'runtime'),
           TMPDIR=str(PRIVATE/'tmp'), KHOR_BUILD_SOURCE=CONFIG['source'], CARGO_BUILD_JOBS='1', CARGO_INCREMENTAL='0',
           GIT_CONFIG_GLOBAL='/dev/null', npm_config_userconfig=str(PRIVATE/'user.npmrc'),
           npm_config_globalconfig=str(PRIVATE/'global.npmrc'))
asset_platform = 'khor-macos-' + {'x86_64':'x86_64','arm64':'arm64'}[platform.machine()]
target = {'x86_64':'x86_64-apple-darwin','arm64':'aarch64-apple-darwin'}[platform.machine()]
save('environment.json', dict(kernel=platform.platform(), machine=platform.machine(), target=target,
    cargoJobs=1, defaultThreadStacks=True, buildProfile='release', noProductionCredentials=True,
    hardware=subprocess.check_output(['sysctl','-n','hw.memsize'],text=True).strip()))
ready = False
error = None
built_stub = False
try:
    baseline = PRIVATE / 'baseline'
    baseline.mkdir()
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    for pin in CONFIG['baselineAssets']:
        if pin['name'] not in [asset_platform+'.gz', 'khor-release.json', 'khor-release.json.sig']:
            continue
        destination = baseline / pin['name']
        with opener.open(pin['url'], timeout=180) as response, destination.open('xb') as out:
            shutil.copyfileobj(response, out)
        assert destination.stat().st_size == pin['size'] and 'sha256:'+sha(destination) == pin['digest']
    old_manifest = json.loads((baseline/'khor-release.json').read_text())
    assert old_manifest['identity']['tag'] == CONFIG['baselineTag'] and old_manifest['identity']['source'] == CONFIG['baselineSource']
    save('official-baseline.json', dict(tag=CONFIG['baselineTag'], identity=old_manifest['identity'],
        files={p.name:dict(bytes=p.stat().st_size,sha256=sha(p)) for p in baseline.iterdir()}))
    checked('agent-dependencies', ['npm','ci','--prefix','apps/agent'], env)
    bundle = PRIVATE / 'khor-agent'
    checked('actual-current-agent', ['node','apps/agent/build.mjs',target,str(bundle)], env)
    env['KHOR_AGENT_BUNDLE'] = str(bundle)
    checked('gui-dependencies', ['npm','ci','--prefix','apps/gui'], env)
    checked('actual-current-frontend', ['npm','run','build','--prefix','apps/gui'], env)
    checked('retire-frontend-compiler-cache', ['cargo','clean','--profile','dev','--target-dir',TARGET], env, cleanup=True)
    signer = SOURCE / 'apps/gui/node_modules/.bin/tauri'
    key = PRIVATE / 'fixture.key'
    checked('ephemeral-fixture-trust', [str(signer),'signer','generate','--ci','--password',
        'public-lab-fixture','--write-keys',str(key)], env, timeout=60)
    original_pub = (SOURCE/'crates/update/updater.pub').read_bytes()
    (PRIVATE/'original-updater.pub').write_bytes(original_pub)
    (SOURCE/'crates/update/updater.pub').write_bytes(key.with_suffix('.key.pub').read_bytes())
    save('fixture-trust.json', dict(originalPublicKeySHA256=hashlib.sha256(original_pub).hexdigest(),
        fixturePublicKeySHA256=sha(key.with_suffix('.key.pub')), productionPrivateKeysNeverRead=True,
        formalSignedCandidateQualified=False))
    env.update(KHOR_RELEASE_TAG=CONFIG['candidateTag'], KHOR_RELEASE_BUILD=CONFIG['candidateBuild'])
    candidate = PRIVATE / 'candidate'
    candidate.mkdir()
    profiles = {}
    for name, package in [('khor-session-host','khor-node'), ('khor-server','khor-cli'), ('khor','khor-cli')]:
        selected = dict(env)
        if name == 'khor':
            selected.update(KHOR_SESSION_HOST_BINARY=str(candidate/'khor-session-host'), KHOR_NODE_SERVER_BINARY=str(candidate/'khor-server'))
        output = checked('build-'+name, ['cargo','build','--locked','-j1','--release','-p',package,'--bin',name,'--message-format=json'], selected)
        rows = [json.loads(line) for line in output.splitlines() if line.strip()]
        assert rows[-1] == {'reason':'build-finished','success':True}
        artifacts = [r for r in rows if r.get('reason') == 'compiler-artifact' and r.get('executable') and r['target']['name'] == name]
        assert len(artifacts) == 1
        profile = artifacts[0]['profile']
        assert profile['opt_level'] == '3' and not profile['debug_assertions'] and not profile['test']
        image = Path(artifacts[0]['executable'])
        shutil.copyfile(image, candidate/name)
        (candidate/name).chmod(0o500)
        assert sha(image) == sha(candidate/name)
        profiles[name] = dict(compilerArtifact=artifacts[0], sha256=sha(candidate/name),
            runtime=native_info(candidate/name,'_runtime_info',selected))
    embedded = {}
    with (candidate/'khor').open('rb') as f, mmap.mmap(f.fileno(),0,access=mmap.ACCESS_READ) as data:
        for name in ['khor-server','khor-session-host']:
            position = data.find((candidate/name).read_bytes())
            assert position >= 0
            embedded[name] = dict(offset=position, bytes=(candidate/name).stat().st_size, sha256=sha(candidate/name))
    contracts = [v['runtime']['release']['contract'] for v in profiles.values()]
    assert all(v == contracts[0] for v in contracts)
    assert [profiles[n]['runtime']['release']['role'] for n in ['khor','khor-server','khor-session-host']] == ['cli','node-server','session-host']
    info = native_info(candidate/'khor','_release_info',env)
    assert info['build']['source'] == CONFIG['source'] and info['build']['release']['tag'] == CONFIG['candidateTag']
    save('candidate-family.json', dict(images=profiles, cli=info, embeddedHelpersExactBytes=True,
        embedded=embedded, cliSHA256=sha(candidate/'khor'), actualAgentSHA256=sha(bundle)))
    archive = candidate / (asset_platform+'.gz')
    with (candidate/'khor').open('rb') as f, gzip.GzipFile(filename=str(archive),mode='wb',compresslevel=1,mtime=0) as out:
        shutil.copyfileobj(f,out)
    asset = dict(component='cli',platform=info['platform'],file=archive.name,
        url='https://github.com/colehank/khor/releases/download/'+CONFIG['candidateTag']+'/'+archive.name,
        bytes=archive.stat().st_size,unpacked_bytes=(candidate/'khor').stat().st_size,sha256=sha(archive),
        signature=sign(signer,key,archive,env),contract=info['contract'])
    manifest = candidate/'khor-release.json'
    manifest.write_text(json.dumps(dict(schema=1,identity=info['build']['release'],built_from=CONFIG['candidateTag'],
        notes='Private cross-version runtime fixture; never publish',artifacts=[asset])))
    sign(signer,key,manifest,env)
    checked('acp-stub', ['cargo','build','--locked','-j1','--release','-p','khor-acp','--bin','acp-stub'], env)
    built_stub = True
    stub = Path(TARGET)/'release/acp-stub'
    runtime_env = dict(env,KHOR_TRANSITION_SOURCE=str(SOURCE),KHOR_LAB_FAILED_BOOT='1')
    checked('actual-cross-version-transition', [sys.executable,'-B','-S',str(PACKAGE/'runtime-mac-live-transition.py'),
        str(baseline),str(candidate),str(stub),str(PRIVATE/'transition')], runtime_env, timeout=13*60)
    result = json.loads((PRIVATE/'transition/result.json').read_text())
    assert result['automatic_rollback'] and result['freshCandidateHostSurvivesOldCollectorAndRollback']
    assert result['recovered_approvals'] == 3 and result['rollbackVersionCreatesNewPtyAndAcp']
    cleanup = json.loads((PRIVATE/'transition/owned-cleanup.json').read_text())
    assert not cleanup['remaining'] and cleanup['onlyPidBirthChecked']
    save('owned-cleanup.json', cleanup)
    save('transition.json', result)
    ready = True
except BaseException as problem:
    error = dict(type=type(problem).__name__, traceback=traceback.format_exc())
finally:
    physical = PRIVATE/'physical'
    physical.mkdir(exist_ok=True)
    selected = []
    for category in ['baseline','candidate']:
        for filename in [asset_platform+'.gz',asset_platform+'.gz.sig','khor-release.json','khor-release.json.sig']:
            selected.append((PRIVATE/category/filename, physical/category/filename))
    selected += [(PRIVATE/'original-updater.pub',physical/'trust/original.pub'),
                 (PRIVATE/'fixture.key.pub',physical/'trust/fixture.pub')]
    if built_stub:
        selected.append((Path(TARGET)/'release/acp-stub',physical/'acp-stub'))
    for original, destination in selected:
        if original.is_file():
            destination.parent.mkdir(parents=True,exist_ok=True)
            shutil.copyfile(original,destination)
    save('physical-inputs.json', dict(files={str(p.relative_to(physical)):dict(bytes=p.stat().st_size,sha256=sha(p))
        for p in physical.rglob('*') if p.is_file()}, candidateFixtureTrustOnlyNotRelease=True))
    try:
        restore_originals(before)
    except BaseException as problem:
        ready = False
        error = dict(type=type(problem).__name__, traceback=traceback.format_exc())
    secrets_file = PRIVATE/'transition/private-redactions.json'
    secrets = json.loads(secrets_file.read_text()) if secrets_file.exists() else []
    # Raw logs and fixture private keys stay outside the artifact directory.
    public_logs = REPORT/'logs'
    public_logs.mkdir(exist_ok=True)
    for path in list(PRIVATE.glob('*.log')) + list((PRIVATE/'transition').glob('*.log')):
        if path.name.startswith(('ephemeral-fixture-trust.', 'sign-')):
            continue
        text = path.read_text(errors='replace')
        for value in secrets:
            text = text.replace(value,'[isolated authentication value redacted]')
        (public_logs/(path.parent.name+'-'+path.name)).write_text(text)
    if error:
        for value in secrets:
            error['traceback'] = error['traceback'].replace(value,'[isolated authentication value redacted]')
    save('result.json', dict(ready=ready, source=CONFIG['source'], tree=CONFIG['tree'], error=error,
        officialPreviousRelease=CONFIG['baselineTag'], candidateFixtureSignedOnly=True,
        formalSignedCandidateQualified=False, noGuiOrBusyOrResourceOrMobileQualification=True,
        wholeGoalComplete=False))
sys.exit(0 if ready else 1)
