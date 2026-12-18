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
    parser.add_argument('host', choices=['turing', 'hinton', 'lecun', 'khor-build-win'])
    parser.add_argument('action', choices=['deploy', 'probe', 'verify', 'register', 'start', 'stop'])
    parser.add_argument('--token-stdin', action='store_true')
    parser.add_argument('--source-key', type=Path)
    parser.add_argument('--reconfigure', action='store_true')
    parser.add_argument('--check-proxy', action='store_true')
    parser.add_argument('--policy', type=Path)
    parser.add_argument('--key', type=Path, default=Path.home() / '.ssh/id_ed25519_khor_runner_deploy')
    parser.add_argument('--output', type=Path)
    args = parser.parse_args()
    request = {'host': args.host, 'action': args.action, 'issued_at': time.time(), 'nonce': secrets.token_hex(16)}
    if args.reconfigure:
        if args.host != 'khor-build-win' or args.action != 'register':
            parser.error('--reconfigure is limited to isolated Windows runner registration')
        request['reconfigure'] = True
    if args.check_proxy:
        request['check_proxy'] = True
    if args.source_key:
        request['source_key'] = args.source_key.read_text()
    if args.action == 'register':
        if not args.token_stdin:
            parser.error('Registration token must arrive on stdin')
        import sys
        request['token'] = sys.stdin.read().strip()
    if args.action == 'deploy':
        if not args.policy:
            parser.error('--policy is required for a deployment')
        source = Path(__file__).resolve().parent
        names = (['install-windows.ps1', 'host-windows.ps1', 'start-windows.ps1', 'worker-setup-windows.ps1', 'WindowsSupervisor.cs', 'job-started.cmd', 'job-completed.cmd', 'gate.py', 'admission.py', 'dispatcher-public-key.pem', 'github-known-hosts']
                 if args.host == 'khor-build-win' else ['install.py', 'host.py', 'network.py', 'clock_linux.py', 'egress_dns.py', 'tooling_linux.py', 'storage_linux.py', 'github-known-hosts', 'probe_linux.py', 'gate.py', 'admission.py', 'dispatcher-public-key.pem', 'job-started.sh', 'job-completed.sh'])
        request['files'] = {name: base64.b64encode((source / name).read_bytes()).decode() for name in names}
        request['files']['policy.json'] = base64.b64encode(args.policy.read_bytes()).decode()
    envelope = sign(request, args.key)
    if args.host == 'khor-build-win':
        # The controller sees only an atomically published signed envelope.
        # Tokens and source keys never appear in command-line arguments.
        import base64 as b64
        with tempfile.TemporaryDirectory(prefix='khor-win-deploy-') as directory:
            path = Path(directory) / 'request'
            path.write_bytes(envelope)
            path.chmod(0o600)
            remote = 'C:/ProgramData/KhorBuild/requests/' + request['nonce']
            ssh = ['ssh', '-T', '-o', 'BatchMode=yes']
            socket = Path.home() / '.ssh/khor-build/win-fleet-control'
            scp = ['scp']
            if socket.exists():
                ssh += ['-S', str(socket)]
                scp += ['-oControlPath=' + str(socket)]
            subprocess.run(scp + [str(path), args.host + ':' + remote + '.upload'], check=True, capture_output=True, timeout=60)
            script = "[IO.File]::Move('" + remote + ".upload','" + remote + ".json')"
            encoded = b64.b64encode(script.encode('utf-16le')).decode()
            subprocess.run(ssh + [args.host, 'powershell.exe -NoProfile -NonInteractive -EncodedCommand ' + encoded], check=True, capture_output=True, timeout=30)
            deadline = time.monotonic() + (1200 if args.action == 'register' else 300)
            while time.monotonic() < deadline:
                reply_path = 'C:/ProgramData/KhorBuild/responses/' + request['nonce'] + '.json'
                script = "if(Test-Path '" + reply_path + "'){[Convert]::ToBase64String([IO.File]::ReadAllBytes('" + reply_path + "'))}"
                encoded = b64.b64encode(script.encode('utf-16le')).decode()
                result = subprocess.run(ssh + [args.host, 'powershell.exe -NoProfile -NonInteractive -EncodedCommand ' + encoded], capture_output=True, timeout=30)
                if result.returncode:
                    raise RuntimeError('Windows signed controller response unavailable')
                if result.stdout.strip():
                    reply = json.loads(b64.b64decode(result.stdout.strip()).decode('utf-8-sig'))
                    output = json.dumps(reply, indent=2).encode()
                    if args.output:
                        args.output.write_bytes(output)
                    else:
                        print(output.decode())
                    raise SystemExit(0 if reply['success'] else 1)
                time.sleep(5)
            raise TimeoutError('Windows signed controller did not complete in time')
    result = subprocess.run(['ssh', '-T', '-o', 'BatchMode=yes', '-o', 'ConnectTimeout=10',
                             '-o', 'ForwardX11=no', args.host, 'sudo -n /usr/local/sbin/khor-buildctl'],
                            input=envelope, capture_output=True, timeout=900 if args.action == 'register' else 180)
    if args.output:
        args.output.write_bytes(result.stdout + result.stderr)
    else:
        print(result.stdout.decode(), end='')
        print(result.stderr.decode(), end='')
    raise SystemExit(result.returncode)


if __name__ == '__main__':
    main()
