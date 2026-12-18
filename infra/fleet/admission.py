"""Verify an owner-origin build ticket with a pinned public key, offline."""
import base64
import json
from pathlib import Path
import re
import subprocess
import tempfile
import time
import sys

OWNER = 72941250
BOT = 370603957


def b64(data):
    return base64.urlsafe_b64encode(data).rstrip(b'=').decode()


def unb64(value):
    return base64.urlsafe_b64decode(value + '=' * (-len(value) % 4))


def verify_ticket(ticket, public_key, executor_sha, now=None):
    if not isinstance(ticket, str) or len(ticket) > 8192:
        raise PermissionError('Invalid admission ticket size')
    encoded, signature = ticket.split('.')
    body = unb64(encoded)
    with tempfile.TemporaryDirectory(prefix='khor-ticket-') as directory:
        sig = Path(directory) / 'signature'
        sig.write_bytes(unb64(signature))
        openssl = r'C:\Program Files\Git\usr\bin\openssl.exe' if sys.platform == 'win32' else '/usr/bin/openssl'
        result = subprocess.run([openssl, 'dgst', '-sha256', '-verify', str(public_key),
                                 '-signature', str(sig)], input=body, capture_output=True, timeout=10)
        if result.returncode:
            raise PermissionError('Build admission signature rejected')
    data = json.loads(body)
    now = time.time() if now is None else now
    if data.get('schema') != 1 or not -60 <= now - data['issued_at'] <= 24 * 3600:
        raise PermissionError('Expired or unsupported build admission ticket')
    if data.get('source_repository') != 'colehank/khor' or data.get('actor_id') != OWNER or data.get('triggering_actor') != 'colehank':
        raise PermissionError('Only owner-origin Khor builds are admitted')
    if data.get('pr_author_id', OWNER) != OWNER or data.get('pr_repository', 'colehank/khor') != 'colehank/khor':
        raise PermissionError('External PRs must use hosted runners')
    if not re.fullmatch('[0-9a-f]{40}', data.get('source_sha', '')):
        raise PermissionError('Source must be an immutable full commit')
    if data.get('executor_sha') != executor_sha:
        raise PermissionError('Executor revision changed after request signing')
    if not re.fullmatch('[0-9]+-[0-9]+', data.get('request_id', '')):
        raise PermissionError('Missing origin run identity')
    if data.get('kind') not in {'quality', 'release', 'probe'}:
        raise PermissionError('Unknown build pipeline')
    return data
