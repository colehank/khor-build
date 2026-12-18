#!/usr/bin/python3 -S
"""Small root-owned entrypoint. Mutations require an SSH-signed owner request."""
import base64
import hashlib
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile
import time

ROOT = Path('/opt/khor-build')
CONFIG = Path('/etc/khor-build')
STATE = Path('/var/lib/khor-build/control')
NAMESPACE = 'khor-build-deploy'


def checked_path(name):
    p = Path(name)
    if p.is_absolute() or '..' in p.parts or not p.parts or p.parts[0].startswith('.'):
        raise ValueError('Invalid deployment path')
    return p


def verified_request(envelope, bootstrap, now=None):
    body = base64.b64decode(envelope['payload'], validate=True)
    signature = base64.b64decode(envelope['signature'], validate=True)
    with tempfile.TemporaryDirectory(prefix='khor-owner-signature-') as directory:
        sig = Path(directory) / 'request.sig'
        sig.write_bytes(signature)
        result = subprocess.run(
            ['/usr/bin/ssh-keygen', '-Y', 'verify', '-f', str(CONFIG / 'allowed-signers'),
             '-I', 'khor-deployer', '-n', NAMESPACE, '-s', str(sig)],
            input=body, capture_output=True, timeout=15)
        if result.returncode:
            raise PermissionError('Owner deployment signature rejected')
    request = json.loads(body)
    now = time.time() if now is None else now
    if request['host'] != bootstrap['host'] or abs(now - request['issued_at']) > 7200:
        raise PermissionError('Wrong host or expired deployment request')
    nonce = request['nonce']
    if len(nonce) != 32 or any(c not in '0123456789abcdef' for c in nonce):
        raise ValueError('Invalid request nonce')
    STATE.mkdir(mode=0o700, parents=True, exist_ok=True)
    with (STATE / nonce).open('x') as output:
        output.write(hashlib.sha256(body).hexdigest())
    return request


def main():
    if os.geteuid() != 0:
        raise PermissionError('Use the installed, restricted sudo entrypoint')
    bootstrap = json.loads((CONFIG / 'bootstrap.json').read_text())
    if sys.argv[1:] == ['status']:
        subprocess.run(['/bin/systemctl', 'show', 'khor-build-runner.service',
                        '--property=ActiveState,SubState,ControlGroup,CPUQuotaPerSecUSec,MemoryLimit'], check=True)
        return
    raw = sys.stdin.buffer.read(16 * 1024 * 1024 + 1)
    if len(raw) > 16 * 1024 * 1024:
        raise ValueError('Deployment request too large')
    request = verified_request(json.loads(raw), bootstrap)
    if request['action'] == 'deploy':
        files = request['files']
        identity = hashlib.sha256(json.dumps(files, sort_keys=True).encode()).hexdigest()
        release = ROOT / 'releases' / identity
        release.mkdir(mode=0o755, parents=True, exist_ok=True)
        for name, encoded in files.items():
            target = release / checked_path(name)
            target.parent.mkdir(mode=0o755, parents=True, exist_ok=True)
            data = base64.b64decode(encoded, validate=True)
            if target.is_symlink() or (target.exists() and target.read_bytes() != data):
                raise ValueError('Existing release differs from signed content')
            target.write_bytes(data)
            target.chmod(0o755 if target.suffix in {'.py', '.sh'} else 0o644)
        if not (release / 'install.py').is_file():
            raise ValueError('Deployment lacks installer')
        subprocess.run(['/usr/bin/python3', '-S', str(release / 'install.py'),
                        '--host', bootstrap['host'], '--release', str(release)], check=True)
    elif request['action'] in {'probe', 'register', 'start', 'stop', 'verify'}:
        driver = ROOT / 'current' / 'host.py'
        subprocess.run(['/usr/bin/python3', '-S', str(driver), request['action']],
                       input=json.dumps(request).encode(), check=True)
    else:
        raise ValueError('Unsupported host command')


if __name__ == '__main__':
    try:
        main()
    except Exception as error:
        print(type(error).__name__ + ': ' + str(error), file=sys.stderr)
        raise SystemExit(1)
