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
    if subprocess.run(['/bin/launchctl', 'print', 'system/com.khor.build.runner'],
                      capture_output=True).returncode == 0:
        raise RuntimeError('Boot out the idle runner daemon before provisioning')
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
        if path.is_symlink():
            raise PermissionError('Managed directory must not be a symlink: ' + name)
        path.mkdir(mode=0o700, parents=True, exist_ok=True)
        os.chown(path, UID, UID)
        path.chmod(0o700)
    for name, mode in [('control', 0o700), ('status', 0o755), ('tools', 0o755), ('config', 0o755)]:
        path = ROOT / name
        path.mkdir(mode=mode, exist_ok=True)
        os.chown(path, 0, 0)
        path.chmod(mode)
    cargo = ROOT / 'cache/cargo'
    if cargo.is_symlink():
        raise PermissionError('Cargo home must not be a symlink')
    cargo.mkdir(mode=0o700, exist_ok=True)
    os.chown(cargo, UID, UID)
    mirrors = cargo / 'config.toml'
    staged = ROOT / 'control/cargo-config.new'
    staged.write_text('[source.crates-io]\nreplace-with = "rsproxy-sparse"\n[source.rsproxy-sparse]\nregistry = "sparse+https://rsproxy.cn/index/"\n[net]\ngit-fetch-with-cli = true\n')
    staged.replace(mirrors)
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
    # Hosted Mac checks also invoke python3 without setup-python. Keep their
    # Python 3.13 baseline instead of falling back to Xcode's Python 3.9.
    python = ROOT / 'cache/toolcache/Python/3.13.17/arm64/bin/python3'
    if python.is_file():
        for name in ['python', 'python3']:
            alias = bin_dir / name
            if alias.is_symlink():
                if alias.resolve() != python.resolve():
                    raise RuntimeError('Unexpected managed Python alias: ' + name)
            elif alias.exists():
                raise RuntimeError('Existing managed Python command must be inspected: ' + name)
            else:
                alias.symlink_to(python)
    # Pinned setup-python forcibly selects this path on every Darwin runner.
    compatibility = Path('/Users/runner/hostedtoolcache')
    compatibility.parent.mkdir(mode=0o755, exist_ok=True)
    if compatibility.exists() and not (compatibility.is_symlink() and compatibility.resolve() == ROOT / 'cache/toolcache'):
        raise RuntimeError('Existing hostedtoolcache must be inspected before adding the alias')
    if not compatibility.is_symlink():
        compatibility.symlink_to(ROOT / 'cache/toolcache')
    git_config = ROOT / 'home/.gitconfig'
    staged = ROOT / 'control/git-config.new'
    staged.write_text('[http]\nversion = HTTP/1.1\nlowSpeedLimit = 1000\nlowSpeedTime = 60\n[remote "origin"]\npromisor = true\npartialclonefilter = blob:none\n[url "ssh://git@ssh.github.com:443/colehank/khor"]\ninsteadOf = https://github.com/colehank/khor\n')
    staged.replace(git_config)
    os.chown(git_config, UID, UID)
    git_config.chmod(0o600)
    keepalive = Path('/etc/ssh/sshd_config.d/90-khor-build-keepalive.conf')
    keepalive.write_text('Match User z9\n    ClientAliveInterval 15\n    ClientAliveCountMax 3\nMatch all\n')
    keepalive.chmod(0o644)
    subprocess.run(['/usr/sbin/sshd', '-t'], check=True)
    active = Path('/opt/khor-build/current')
    temporary = active.with_name('current.new')
    if temporary.exists() or temporary.is_symlink():
        temporary.unlink()
    temporary.symlink_to(release)
    temporary.replace(active)
    service = {'Label': 'com.khor.build.runner', 'RunAtLoad': True, 'KeepAlive': True,
               'ThrottleInterval': 15, 'ProcessType': 'Interactive', 'Umask': 0o077,
               'ProgramArguments': ['/usr/bin/python3', '-S', '/opt/khor-build/current/supervise_macos.py'],
               'StandardOutPath': str(ROOT / 'control/supervisor.stdout.log'),
               'StandardErrorPath': str(ROOT / 'control/supervisor.stderr.log')}
    with Path('/Library/LaunchDaemons/com.khor.build.runner.plist').open('wb') as output:
        plistlib.dump(service, output)
    print(json.dumps({'installed': True, 'work': str(ROOT / 'work'), 'uid': UID,
                      'cpu_memory_enforcement': 'supervised soft limits', 'runner_started': False}))


if __name__ == '__main__':
    main()
