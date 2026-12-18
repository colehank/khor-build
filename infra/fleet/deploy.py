#!/usr/bin/env python3
"""Local SSHSIG client. Only signed requests cross the administrator boundary."""
import argparse
import base64
import json
from pathlib import Path
import secrets
import subprocess
import tempfile
import time


def sign(request, key):
    body = json.dumps(request, sort_keys=True, separators=(',', ':')).encode()
    with tempfile.TemporaryDirectory(prefix='khor-sign-') as directory:
        path = Path(directory) / 'request'
        path.write_bytes(body)
        subprocess.run(['ssh-keygen', '-Y', 'sign', '-f', str(key), '-n', 'khor-build-deploy',
                        str(path)], check=True, capture_output=True)
        return json.dumps({'payload': base64.b64encode(body).decode(),
                           'signature': base64.b64encode(path.with_suffix('.sig').read_bytes()).decode()}).encode()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('host', choices=['turing', 'hinton', 'lecun'])
    parser.add_argument('action', choices=['deploy', 'probe', 'verify'])
    parser.add_argument('--policy', type=Path)
    parser.add_argument('--key', type=Path, default=Path.home() / '.ssh/id_ed25519_khor_runner_deploy')
    parser.add_argument('--output', type=Path)
    args = parser.parse_args()
    request = {'host': args.host, 'action': args.action, 'issued_at': time.time(), 'nonce': secrets.token_hex(16)}
    if args.action == 'deploy':
        if not args.policy:
            parser.error('--policy is required for a deployment')
        source = Path(__file__).resolve().parent
        names = ['install.py', 'host.py', 'network.py', 'probe_linux.py', 'gate.py', 'admission.py', 'dispatcher-public-key.pem', 'job-started.sh', 'job-completed.sh']
        request['files'] = {name: base64.b64encode((source / name).read_bytes()).decode() for name in names}
        request['files']['policy.json'] = base64.b64encode(args.policy.read_bytes()).decode()
    envelope = sign(request, args.key)
    result = subprocess.run(['ssh', '-T', '-o', 'BatchMode=yes', '-o', 'ConnectTimeout=10',
                             '-o', 'ForwardX11=no', args.host, 'sudo -n /usr/local/sbin/khor-buildctl'],
                            input=envelope, capture_output=True, timeout=120)
    if args.output:
        args.output.write_bytes(result.stdout + result.stderr)
    else:
        print(result.stdout.decode(), end='')
        print(result.stderr.decode(), end='')
    raise SystemExit(result.returncode)


if __name__ == '__main__':
    main()
