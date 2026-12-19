#!/usr/bin/env python3
"""Real Tauri/Wry update admission probe. Run only on an authorized macOS GUI builder."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tomllib

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[3]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def toml_value(value):
    if isinstance(value, str):
        return json.dumps(value)
    if isinstance(value, bool):
        return str(value).lower()
    if isinstance(value, (int, float)):
        return repr(value)
    if isinstance(value, list):
        return '[' + ','.join(toml_value(item) for item in value) + ']'
    if isinstance(value, dict):
        return '{' + ','.join(json.dumps(key) + '=' + toml_value(item) for key, item in value.items()) + '}'
    raise ValueError(f'Unsupported manifest value: {value!r}')


def inherited_patches(repo):
    patches = tomllib.loads((repo / 'Cargo.toml').read_text()).get('patch', {})
    normalized = {}
    for registry, dependencies in patches.items():
        normalized[registry] = {}
        for name, specification in dependencies.items():
            specification = dict(specification) if isinstance(specification, dict) else specification
            if isinstance(specification, dict) and 'path' in specification:
                specification['path'] = str((repo / specification['path']).resolve())
            normalized[registry][name] = specification
    return normalized


def patch_manifest(repo):
    return ''.join('\n[patch.' + json.dumps(registry) + ']\n' +
                   ''.join(json.dumps(name) + '=' + toml_value(specification) + '\n'
                           for name, specification in dependencies.items())
                   for registry, dependencies in inherited_patches(repo).items())


def verify_lock(candidate, resolved):
    identity = lambda package: (package['name'], package['version'], package.get('source'))
    expected = {identity(package) for package in tomllib.loads(candidate.read_text())['package']}
    extra = [identity(package) for package in tomllib.loads(resolved.read_text())['package']
             if package['name'] != 'khor-native-update-admission-probe' and identity(package) not in expected]
    if extra:
        raise RuntimeError('Probe resolved dependencies outside candidate lock: ' + repr(extra))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--build-only', action='store_true')
    legacy = parser.add_mutually_exclusive_group()
    legacy.add_argument('--legacy-window-enumeration', action='store_true')
    legacy.add_argument('--legacy-settings-lookup', action='store_true')
    args = parser.parse_args()
    if sys.platform != 'darwin':
        raise RuntimeError('This probe requires real macOS WKWebView and a logged-in GUI session')
    out = args.out.expanduser().resolve()
    if out == REPO or REPO in out.parents:
        raise RuntimeError('Probe output must be outside the source checkout')
    out.mkdir(parents=True, exist_ok=True)
    marker = out / '.khor-update-admission-probe'
    if any(out.iterdir()) and not marker.exists():
        raise RuntimeError('Refusing an unowned nonempty output directory')
    marker.write_text('Disposable Khor update admission native probe\n')
    sources = {
        'admission': REPO / 'apps/gui/src-tauri/src/update_admission.rs',
        'main_window': REPO / 'apps/gui/src-tauri/src/main_window.rs',
    }
    fingerprints = {name: digest(path) for name, path in sources.items()}
    manifest = tomllib.loads((REPO / 'Cargo.toml').read_text())
    packages = tomllib.loads((REPO / 'Cargo.lock').read_text())['package']
    version = lambda name: next(p['version'] for p in packages if p['name'] == name)
    rust = out / 'rust'
    (rust / 'src').mkdir(parents=True, exist_ok=True)
    # Compile verbatim production modules. Negative controls change only owned
    # copies in the evidence directory, never the checkout or installed App.
    for name, source in sources.items():
        text = source.read_text()
        if name == 'admission' and args.legacy_window_enumeration:
            assert 'app.windows()' in text
            text = text.replace('app.windows()', 'app.webview_windows()')
        if name == 'main_window' and args.legacy_settings_lookup:
            assert '.get_window("main")' in text
            text = text.replace('.get_window("main")', '.get_webview_window("main")')
        (rust / 'src' / (name + '.rs')).write_text(text)
    probe = (HERE / 'Probe.rs').read_text()
    for name, filename in [('ADMISSION', 'admission.rs'), ('MAIN_WINDOW', 'main_window.rs')]:
        probe = probe.replace('@' + name + '@', str(rust / 'src' / filename))
    (rust / 'src/main.rs').write_text(probe)
    (rust / 'Cargo.toml').write_text(f'''[package]
name="khor-native-update-admission-probe"
version="0.0.0"
edition="2024"
[workspace]
resolver={json.dumps(manifest['workspace']['resolver'])}
[dependencies]
tauri={{version="={version('tauri')}",features=["test","unstable","macos-private-api"]}}
tokio={{version="={version('tokio')}",features=["rt-multi-thread","time","sync"]}}
serde_json="={version('serde_json')}"
khor-gui-core={{path={json.dumps(str(REPO / 'apps/gui/core'))}}}
khor-catalog={{path={json.dumps(str(REPO / 'crates/catalog'))}}}
''' + patch_manifest(REPO))
    # Re-seed on every run, including reused evidence dirs from failed builds.
    # Only the probe package may be added; validate the resolved graph below.
    shutil.copyfile(REPO / 'Cargo.lock', rust / 'Cargo.lock')
    mode = 'legacy-windows' if args.legacy_window_enumeration else 'legacy-settings' if args.legacy_settings_lookup else 'production'
    env = {**os.environ, 'CARGO_TARGET_DIR': str(out / 'target')}
    with (out / (mode + '-build.log')).open('wb') as log:
        built = subprocess.run(['cargo', 'build', '--manifest-path', str(rust / 'Cargo.toml')], cwd=REPO, env=env, stdout=log, stderr=subprocess.STDOUT)
    receipt = {'candidate': subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=REPO, text=True).strip(),
               'probe_source': digest(rust / 'src/main.rs'), 'candidate_manifest': digest(REPO / 'Cargo.toml'),
               'patches': inherited_patches(REPO), 'resolver': manifest['workspace']['resolver'], 'mode': mode, 'production_sources': fingerprints, 'candidate_lock': digest(REPO / 'Cargo.lock'),
               'tauri': version('tauri'), 'build_exit_code': built.returncode, 'built_only': args.build_only}
    lock_matches = False
    if built.returncode == 0:
        receipt['probe_lock'] = digest(rust / 'Cargo.lock')
        try:
            verify_lock(REPO / 'Cargo.lock', rust / 'Cargo.lock')
            lock_matches = True
        except RuntimeError as error:
            receipt['dependency_error'] = str(error)
    if built.returncode == 0 and lock_matches and not args.build_only:
        home = out / ('home-' + mode)
        home.mkdir(exist_ok=True)
        runtime = {**os.environ, 'HOME': str(home), 'USERPROFILE': str(home),
                   'XDG_CONFIG_HOME': str(home / 'config'), 'XDG_DATA_HOME': str(home / 'data'),
                   'XDG_CACHE_HOME': str(home / 'cache')}
        report = out / (mode + '-native.json')
        report.unlink(missing_ok=True)
        try:
            run = subprocess.run([str(out / 'target/debug/khor-native-update-admission-probe'), str(report)], cwd=home, env=runtime, capture_output=True, text=True, timeout=90)
            (out / (mode + '-native.log')).write_text(run.stdout + run.stderr)
            receipt['native_exit_code'] = run.returncode
            receipt['native'] = json.loads(report.read_text()) if report.exists() else {'passed': False, 'error': 'native report missing'}
        except subprocess.TimeoutExpired as error:
            decode = lambda text: text.decode(errors='replace') if isinstance(text, bytes) else text or ''
            (out / (mode + '-native.log')).write_text(decode(error.stdout) + decode(error.stderr))
            receipt['native_exit_code'] = None
            receipt['native'] = {'passed': False, 'error': 'native harness timed out after 90 seconds'}
    if fingerprints != {name: digest(path) for name, path in sources.items()}:
        raise RuntimeError('Production source changed during native probe')
    (out / (mode + '-receipt.json')).write_text(json.dumps(receipt, indent=2) + '\n')
    print(json.dumps(receipt, indent=2))
    if built.returncode or not lock_matches or (not args.build_only and (receipt.get('native_exit_code') != 0 or not receipt.get('native', {}).get('passed'))):
        raise RuntimeError('Native admission probe failed; inspect retained build/native logs')


if __name__ == '__main__':
    main()
