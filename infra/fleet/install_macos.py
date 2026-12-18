#!/usr/bin/python3 -S
"""Administrator-only setup for the new M4; does not start a runner."""
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys

ROOT = Path('/Users/Shared/KhorBuild')
UID = 49920
ACCOUNT = 'khor-build'


def ds(*args, check=True):
    return subprocess.run(['/usr/bin/dscl', '.', *args], check=check, capture_output=True, text=True)


def main():
    if os.geteuid() != 0 or sys.platform != 'darwin':
        raise PermissionError('Run on the M4 with sudo')
    release = Path(__file__).resolve().parent
    policy = json.loads((release / 'policy.json').read_text())
    assert policy['machine'] == 'khor-build-mac' and policy['heavy_slots'] == 1
    import pwd
    try:
        user = pwd.getpwnam(ACCOUNT)
        assert user.pw_uid == UID
    except KeyError:
        try:
            pwd.getpwuid(UID)
        except KeyError:
            pass
        else:
            raise RuntimeError('Reserved build UID already belongs to another account')
        if ds('-read', '/Groups/' + ACCOUNT, check=False).returncode:
            ds('-create', '/Groups/' + ACCOUNT)
            ds('-create', '/Groups/' + ACCOUNT, 'PrimaryGroupID', str(UID))
        ds('-create', '/Users/' + ACCOUNT)
        for key, value in {'UniqueID': str(UID), 'PrimaryGroupID': str(UID),
                           'NFSHomeDirectory': str(ROOT / 'home'), 'UserShell': '/usr/bin/false',
                           'RealName': 'Khor isolated build worker', 'IsHidden': '1',
                           'Password': '*'}.items():
            ds('-create', '/Users/' + ACCOUNT, key, value)
        ds('-create', '/Users/' + ACCOUNT, 'AuthenticationAuthority', ';DisabledUser;')
    for name in ['work', 'cache', 'logs', 'artifacts', 'home', 'tmp']:
        path = ROOT / name
        path.mkdir(mode=0o700, parents=True, exist_ok=True)
        os.chown(path, UID, UID)
        path.chmod(0o700)
    for name, mode in [('control', 0o700), ('status', 0o755), ('tools', 0o755), ('config', 0o755)]:
        path = ROOT / name
        path.mkdir(mode=mode, exist_ok=True)
        os.chown(path, 0, 0)
        path.chmod(mode)
    cargo = ROOT / 'cache/cargo'
    cargo.mkdir(mode=0o700, exist_ok=True)
    os.chown(cargo, UID, UID)
    mirrors = cargo / 'config.toml'
    mirrors.write_text('[source.crates-io]\nreplace-with = "rsproxy-sparse"\n[source.rsproxy-sparse]\nregistry = "sparse+https://rsproxy.cn/index/"\n[net]\ngit-fetch-with-cli = true\n')
    os.chown(mirrors, UID, UID)
    mirrors.chmod(0o600)
    target = ROOT / 'config/policy.json'
    target.write_text(json.dumps(policy, indent=2) + '\n')
    target.chmod(0o644)
    bin_dir = ROOT / 'tools/bin'
    bin_dir.mkdir(mode=0o755, exist_ok=True)
    rustup = Path('/Users/z9/.cargo/bin/rustup')
    if rustup.is_file() and not (bin_dir / 'rustup').exists():
        shutil.copyfile(rustup, bin_dir / 'rustup')
        (bin_dir / 'rustup').chmod(0o755)
        for tool in ['cargo', 'rustc', 'rustfmt', 'cargo-fmt', 'cargo-clippy', 'clippy-driver', 'rustdoc']:
            (bin_dir / tool).symlink_to('rustup')
    active = Path('/opt/khor-build/current')
    temporary = active.with_name('current.new')
    if temporary.exists() or temporary.is_symlink():
        temporary.unlink()
    temporary.symlink_to(release)
    temporary.replace(active)
    service = {'Label': 'com.khor.build.runner', 'RunAtLoad': True, 'KeepAlive': True,
               'ThrottleInterval': 15, 'ProcessType': 'Background', 'Umask': 0o077,
               'ProgramArguments': ['/usr/bin/python3', '-S', '/opt/khor-build/current/supervise_macos.py'],
               'StandardOutPath': str(ROOT / 'control/supervisor.stdout.log'),
               'StandardErrorPath': str(ROOT / 'control/supervisor.stderr.log')}
    with Path('/Library/LaunchDaemons/com.khor.build.runner.plist').open('wb') as output:
        plistlib.dump(service, output)
    print(json.dumps({'installed': True, 'work': str(ROOT / 'work'), 'uid': UID,
                      'cpu_memory_enforcement': 'supervised soft limits', 'runner_started': False}))


if __name__ == '__main__':
    main()
