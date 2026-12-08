"""Supply the real Tauri iOS dependency on an isolated official Mac worker."""
import datetime
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import signal
import subprocess
import sys
import tarfile
import time

assert platform.system() == 'Darwin'
assert os.environ.get('RUNNER_ENVIRONMENT') == 'github-hosted'
assert os.environ.get('RUNNER_OS') == 'macOS'
assert os.environ.get('CARGO_BUILD_JOBS') == '1'
root, receipt_path = map(Path, sys.argv[1:])
root.mkdir(parents=True, exist_ok=True)
receipt_path.parent.mkdir(parents=True, exist_ok=True)
environment = dict(os.environ, HOMEBREW_MAKE_JOBS='1', MAKEFLAGS='-j1',
                   HOMEBREW_NO_AUTO_UPDATE='1', HOMEBREW_NO_INSTALL_CLEANUP='1')
started = time.monotonic()
deadline = started + 860  # Leave bounded process cleanup inside the caller's 900 seconds.
receipt = dict(runId=os.environ['GITHUB_RUN_ID'], attempt=os.environ['GITHUB_RUN_ATTEMPT'],
               platform=platform.system(), machine=platform.machine(),
               tool='idevicesyslog', formula='homebrew/core/libimobiledevice',
               cargoJobs=1, makeJobs=1, toolOnlyNotProductQualification=True,
               originalProbeOrProductNotChanged=True, wholeGoalComplete=False,
               commands=[], preexistingCandidates=[])


def call(argv, timeout=30, check=True, cwd=None):
    print('iOS dependency:', json.dumps(argv), flush=True)
    remaining = deadline - time.monotonic()
    assert remaining > 0, 'Combined iOS dependency deadline reached'
    child = subprocess.Popen(argv, env=environment, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                             text=True, start_new_session=True, cwd=cwd)
    try:
        stdout, stderr = child.communicate(timeout=min(timeout, remaining))
    except subprocess.TimeoutExpired:
        if child.poll() is None:
            assert os.getpgid(child.pid) == child.pid
        try:
            os.killpg(child.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        try:
            stdout, stderr = child.communicate(timeout=10)
        except subprocess.TimeoutExpired:
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            stdout, stderr = child.communicate(timeout=10)
        receipt['commands'].append(dict(command=argv, exit=child.returncode,
            timedOut=True, ownedChildReaped=True, stdout=stdout, stderr=stderr,
            cwd=str(cwd) if cwd is not None else None))
        raise
    value = subprocess.CompletedProcess(argv, child.returncode, stdout, stderr)
    receipt['commands'].append(dict(command=argv, exit=value.returncode,
                                    stdout=value.stdout, stderr=value.stderr,
                                    cwd=str(cwd) if cwd is not None else None))
    if check and value.returncode:
        raise subprocess.CalledProcessError(value.returncode, argv, value.stdout, value.stderr)
    return value


def candidates():
    paths = []
    found = shutil.which('idevicesyslog', path=environment['PATH'])
    if found:
        paths.append(Path(found))
    prefix = call(['brew', '--prefix', 'libimobiledevice'], check=False)
    if prefix.returncode == 0 and prefix.stdout.strip():
        paths.append(Path(prefix.stdout.strip()) / 'bin/idevicesyslog')
    return list(dict.fromkeys(paths))


def usable(paths):
    for path in paths:
        if not path.is_file():
            continue
        value = call([str(path), '--version'], timeout=15, check=False)
        receipt['preexistingCandidates'].append(dict(path=str(path), exit=value.returncode,
                                                   version=value.stdout.strip()))
        if value.returncode == 0 and 'idevicesyslog' in value.stdout:
            return path
    return None


exit_code = 1
try:
    executable = usable(candidates())
    if executable is None:
        before_version = call(['brew', '--version']).stdout.strip()
        call(['brew', 'update'], timeout=180)
        after_version = call(['brew', '--version']).stdout.strip()
        repository = Path(call(['brew', '--repository']).stdout.strip()).resolve(strict=True)
        specification = (repository / 'Library/Homebrew/bottle_specification.rb').read_bytes()
        compatible = bool(re.search(rb'^\s*def manifest_sha256\b', specification, re.M))
        receipt['homebrewCompatibility'] = dict(beforeVersion=before_version, afterVersion=after_version,
            repositoryRevision=call(['git', '-C', str(repository), 'rev-parse', 'HEAD']).stdout.strip(),
            bottleSpecificationSHA256=hashlib.sha256(specification).hexdigest(),
            declaresManifestSHA256Method=compatible)
        assert compatible, 'Updated Homebrew still lacks the formula API manifest_sha256 method'
        # The release supports OpenSSL 3, already supplied by the Intel image.
        # Build the same verified release and Homebrew backport against that
        # actual ABI instead of rebuilding OpenSSL 4 inside this tool budget.
        ssl_prefix = Path(call(['brew', '--prefix', 'openssl@3']).stdout.strip())
        ssl_version = call([str(ssl_prefix / 'bin/openssl'), 'version', '-a']).stdout
        assert ssl_version.startswith('OpenSSL 3.'), ssl_version
        ssl_images = {n: (ssl_prefix / 'lib' / n).resolve(strict=True)
                      for n in ('libssl.3.dylib', 'libcrypto.3.dylib')}
        ssl_before = {n: dict(path=str(p), sha256=hashlib.sha256(p.read_bytes()).hexdigest(),
                             architecture=call(['file', str(p)]).stdout.strip())
                      for n, p in ssl_images.items()}
        assert all('Mach-O' in v['architecture'] and platform.machine() in v['architecture']
                   for v in ssl_before.values())
        # --build-from-source applies to explicitly named formulae, including
        # missing build dependencies. Resolve the complete graph first;
        # --missing would override --include-build in `brew deps`.
        def core_name(value):
            value = value.removeprefix('homebrew/core/')
            assert re.fullmatch(r'[a-z0-9][a-z0-9+_.@-]*', value), value
            return value

        graph = call(['brew', 'deps', '--include-build', '--topological', '--full-name',
                      'homebrew/core/libimobiledevice']).stdout.splitlines()
        ordered = list(dict.fromkeys([core_name(n) for n in graph] + ['libimobiledevice']))
        installed_names = set(call(['brew', 'list', '--formula', '--full-name']).stdout.splitlines())
        installed_names = {n.removeprefix('homebrew/core/') for n in installed_names}
        outdated = call(['brew', 'outdated', '--formula', '--quiet',
                         *['homebrew/core/' + n for n in ordered]], check=False)
        assert outdated.returncode in (0, 1)
        outdated_names = {core_name(n) for n in outdated.stdout.splitlines()}
        assert outdated_names <= set(ordered)
        selected = [n for n in ordered if n not in installed_names or n in outdated_names]
        selected = list(dict.fromkeys(selected + ['libimobiledevice']))
        assert 'openssl@4' in ordered and 'openssl@3' in installed_names
        homebrew_selected = [n for n in selected if n not in ('openssl@4', 'libimobiledevice')]
        receipt['dependencyResolution'] = dict(includeBuild=True, topological=True,
            allCoreFormulae=ordered, missing=[n for n in ordered if n not in installed_names],
            outdated=sorted(outdated_names), explicitlySourceBuilt=homebrew_selected + ['libimobiledevice'],
            homebrewExplicitlySourceBuilt=homebrew_selected,
            opensslProviderSubstitution=dict(originalFormula='openssl@4', actualProvider='openssl@3',
                actualVersion=ssl_version, originalUpstreamRequirement='openssl >= 0.9.8',
                existingPhysicalLibraries=ssl_before, productOrProbeNotChanged=True))
        if homebrew_selected:
            call(['brew', 'install', '--build-from-source',
                  *['homebrew/core/' + n for n in homebrew_selected]], timeout=840)
        source_url = 'https://github.com/libimobiledevice/libimobiledevice/releases/download/1.4.0/libimobiledevice-1.4.0.tar.bz2'
        source_sha = '23cc0077e221c7d991bd0eb02150a0d49199bcca1ddf059edccee9ffd914939d'
        patch_url = 'https://github.com/libimobiledevice/libimobiledevice/commit/5ca453f9e3950b1f24b51e4cdf255236e34254c4.patch?full_index=1'
        patch_sha = 'f77230cd1be4b483e0e0bc1273c25a273fb3845d7e65831f0b62d1a5f0f01a83'
        source_archive, source_patch = root / 'libimobiledevice-1.4.0.tar.bz2', root / 'upstream-backport.patch'
        for url, path, expected in [(source_url, source_archive, source_sha), (patch_url, source_patch, patch_sha)]:
            call(['curl', '--fail', '--location', '--retry', '2', '--max-time', '45', '--output', str(path), url], timeout=60)
            assert hashlib.sha256(path.read_bytes()).hexdigest() == expected, str(path)
        with tarfile.open(source_archive) as archive:
            assert all(not Path(m.name).is_absolute() and '..' not in Path(m.name).parts
                       and Path(m.name).parts[0] == 'libimobiledevice-1.4.0' for m in archive.getmembers())
            archive.extractall(root, filter='data')
        source_dir, install_prefix = root / 'libimobiledevice-1.4.0', root / 'installed'
        call(['patch', '--batch', '--forward', '-p1', '-i', str(source_patch)], cwd=source_dir)
        brew_prefix = call(['brew', '--prefix']).stdout.strip()
        environment['PKG_CONFIG_PATH'] = os.pathsep.join([str(ssl_prefix / 'lib/pkgconfig'),
            str(Path(brew_prefix) / 'lib/pkgconfig'), environment.get('PKG_CONFIG_PATH', '')])
        pkg_version = call(['pkg-config', '--modversion', 'openssl']).stdout.strip()
        assert re.fullmatch(r'3\.[0-9]+\.[0-9]+[a-z]?', pkg_version), pkg_version
        configure = ['./configure', '--prefix=' + str(install_prefix), '--disable-silent-rules',
                     '--without-cython', '--enable-debug']
        call(configure, timeout=840, cwd=source_dir)
        call(['make', '-j1'], timeout=840, cwd=source_dir)
        call(['make', '-j1', 'install'], timeout=840, cwd=source_dir)
        executable = usable([install_prefix / 'bin/idevicesyslog'])
        libraries = sorted({p.resolve(strict=True) for p in (install_prefix / 'lib').glob('libimobiledevice-1.0.*.dylib')})
        assert len(libraries) == 1
        linked_library = call(['otool', '-L', str(libraries[0])]).stdout
        assert 'openssl@3/' in linked_library and 'libssl.3.dylib' in linked_library and 'openssl@4' not in linked_library
        assert all(hashlib.sha256(p.read_bytes()).hexdigest() == ssl_before[n]['sha256'] for n, p in ssl_images.items())
        receipt['verifiedReleaseBuild'] = dict(sourceURL=source_url, sourceSHA256=source_sha,
            patchURL=patch_url, patchSHA256=patch_sha, patchApplied=True, configure=configure,
            sourceDir=str(source_dir), installPrefix=str(install_prefix), pkgConfigOpenSSLVersion=pkg_version,
            configureLogSHA256=hashlib.sha256((source_dir / 'config.log').read_bytes()).hexdigest(),
            actualLibrary=str(libraries[0]), librarySHA256=hashlib.sha256(libraries[0].read_bytes()).hexdigest(),
            linkedLibraries=linked_library, originalOpenSSL3PhysicalLibrariesUnchanged=True,
            formulaInfoRole='upstream-source-and-backport-definition-not-a-homebrew-installed-keg')
    assert executable is not None, 'No working real idevicesyslog after dependency installation'
    physical = executable.resolve(strict=True)
    assert physical.is_file() and physical.stat().st_size > 0
    architecture = call(['file', str(physical)]).stdout.strip()
    assert 'Mach-O' in architecture and platform.machine() in architecture
    version = call([str(executable), '--version'], timeout=15).stdout.strip()
    linked = call(['otool', '-L', str(physical)]).stdout
    formula = call(['brew', 'info', '--json=v2', 'libimobiledevice']).stdout
    parsed = json.loads(formula)
    assert len(parsed['formulae']) == 1 and parsed['formulae'][0]['name'] == 'libimobiledevice'
    receipt.update(exit=0, executable=str(executable), physicalExecutable=str(physical),
                   binDir=str(executable.parent), version=version, architecture=architecture,
                   executableBytes=physical.stat().st_size,
                   executableSHA256=hashlib.sha256(physical.read_bytes()).hexdigest(),
                   linkedLibraries=linked, formulaInfo=parsed,
                   formulaInfoSHA256=hashlib.sha256(formula.encode()).hexdigest())
    exit_code = 0
except Exception as error:
    receipt.update(exit=1, error=type(error).__name__, details=str(error))
    print(str(error), file=sys.stderr, flush=True)
finally:
    receipt.update(elapsedSeconds=time.monotonic() - started,
                   utc=datetime.datetime.now(datetime.timezone.utc).isoformat())
    receipt_path.write_text(json.dumps(receipt, indent=2) + '\n')
print(json.dumps({k: receipt.get(k) for k in ('exit', 'version', 'executableSHA256', 'elapsedSeconds')}), flush=True)
sys.exit(exit_code)
