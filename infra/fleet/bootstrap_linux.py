#!/usr/bin/python3 -S
"""One-time administrator bootstrap; no GitHub tokens and no runner started."""
import argparse
import grp
import json
import os
from pathlib import Path
import pwd
import shutil
import subprocess


def bootstrap(host, public_key, hostctl_source):
    if os.geteuid() != 0:
        raise PermissionError('This one-time setup requires sudo')
    if host not in {'turing', 'hinton', 'lecun'}:
        raise ValueError('Unknown build host')
    if not public_key.startswith('ssh-ed25519 '):
        raise ValueError('An owner Ed25519 deployment key is required')
    uid = 49920
    try:
        user = pwd.getpwnam('khor-build')
        if user.pw_uid != uid:
            raise ValueError('Existing khor-build account has an unexpected UID')
    except KeyError:
        try:
            pwd.getpwuid(uid)
        except KeyError:
            pass
        else:
            raise ValueError('Reserved build UID is already used')
        try:
            group = grp.getgrnam('khor-build')
            if group.gr_gid != uid:
                raise ValueError('Existing build group has an unexpected GID')
        except KeyError:
            subprocess.run(['/usr/sbin/groupadd', '--system', '--gid', str(uid), 'khor-build'], check=True)
        subprocess.run(['/usr/sbin/useradd', '--system', '--uid', str(uid), '--gid', str(uid),
                        '--home-dir', '/var/lib/khor-build/home', '--shell', '/usr/sbin/nologin',
                        'khor-build'], check=True)
    config = Path('/etc/khor-build')
    config.mkdir(mode=0o755, exist_ok=True)
    signers = config / 'allowed-signers'
    desired_signer = 'khor-deployer ' + public_key.strip() + '\n'
    if signers.exists() and signers.read_text() != desired_signer:
        raise PermissionError('Existing deployment key differs; preserve the current installation')
    signers.write_text(desired_signer)
    signers.chmod(0o644)
    (config / 'bootstrap.json').write_text(json.dumps({'host': host, 'runner_uid': uid,
                                                       'operator_uid': 1110}, indent=2))
    for name in ['/opt/khor-build', '/opt/khor-build/releases', '/var/lib/khor-build']:
        Path(name).mkdir(mode=0o755, parents=True, exist_ok=True)
    home = Path('/var/lib/khor-build/home')
    home.mkdir(mode=0o700, exist_ok=True)
    os.chown(home, uid, uid)
    Path('/var/lib/khor-build/control').mkdir(mode=0o700, exist_ok=True)
    control = Path('/usr/local/sbin/khor-buildctl')
    control.write_text(hostctl_source)
    control.chmod(0o755)
    os.chown(control, 0, 0)
    operator = pwd.getpwuid(1110).pw_name
    rule = Path('/etc/sudoers.d/khor-build-owner-deploy')
    rule.write_text('# Khor build: signed owner deployments only\n' + operator +
                    ' ALL=(root) NOPASSWD: /usr/local/sbin/khor-buildctl\n')
    rule.chmod(0o440)
    subprocess.run(['/usr/sbin/visudo', '-cf', str(rule)], check=True)
    print(json.dumps({'host': host, 'bootstrap_complete': True, 'runner_uid': uid,
                      'signed_deployment_entrypoint': str(control), 'runner_started': False}))


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--host', required=True)
    parser.add_argument('--public-key-file', type=Path, required=True)
    parser.add_argument('--hostctl-source', type=Path, required=True)
    args = parser.parse_args()
    bootstrap(args.host, args.public_key_file.read_text().strip(), args.hostctl_source.read_text())
