"""Security behavior checks; no administrator actions or target hosts involved."""
import base64
import copy
import json
from pathlib import Path
import secrets
import subprocess
import tempfile
import unittest

import gate
import hostctl


class AdmissionTests(unittest.TestCase):
    def setUp(self):
        self.policy = {'repository': 'owner/build', 'owner_id': 101,
                       'workflow_path': '.github/workflows/fleet.yml', 'workflow_commit': 'a'*40}
        self.env = {'GITHUB_REPOSITORY': 'owner/build', 'GITHUB_EVENT_NAME': 'workflow_dispatch',
                    'GITHUB_REF': 'refs/heads/main', 'GITHUB_SHA': 'a'*40, 'GITHUB_RUN_ID': '123'}
        self.run = {'id': 123, 'event': 'workflow_dispatch', 'head_branch': 'main', 'head_sha': 'a'*40,
                    'actor': {'id': 101}, 'triggering_actor': {'id': 101},
                    'path': '.github/workflows/fleet.yml', 'status': 'in_progress'}

    def test_owner_dispatch_accepted(self):
        gate.authorize(self.policy, self.env, self.run)

    def test_fork_events_and_other_workflows_rejected(self):
        for key, value in [('GITHUB_REPOSITORY', 'attacker/fork'),
                           ('GITHUB_EVENT_NAME', 'pull_request'),
                           ('GITHUB_EVENT_NAME', 'pull_request_target'),
                           ('GITHUB_REF', 'refs/heads/other'), ('GITHUB_SHA', 'b'*40)]:
            env = dict(self.env, **{key: value})
            with self.subTest(key=key, value=value), self.assertRaises(PermissionError):
                gate.authorize(self.policy, env, self.run)
        for key, value in [('actor', {'id': 202}), ('triggering_actor', {'id': 202}),
                           ('path', '.github/workflows/other.yml'), ('head_sha', 'b'*40),
                           ('head_branch', 'other'), ('id', 124), ('status', 'completed'),
                           ('event', 'push')]:
            run = copy.deepcopy(self.run)
            run[key] = value
            with self.subTest(key=key), self.assertRaises(PermissionError):
                gate.authorize(self.policy, self.env, run)


class OwnerSignatureTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        self.original_config, self.original_state = hostctl.CONFIG, hostctl.STATE
        self.addCleanup(self.restore)
        hostctl.CONFIG, hostctl.STATE = self.root, self.root / 'nonces'
        self.key = self.root / 'owner'
        subprocess.run(['ssh-keygen', '-q', '-t', 'ed25519', '-N', '', '-f', str(self.key)], check=True)
        (self.root / 'allowed-signers').write_text('khor-deployer ' + self.key.with_suffix('.pub').read_text())
        self.request = {'host': 'turing', 'action': 'verify', 'issued_at': 1000,
                        'nonce': secrets.token_hex(16)}

    def restore(self):
        hostctl.CONFIG, hostctl.STATE = self.original_config, self.original_state

    def signed(self, namespace='khor-build-deploy'):
        body = json.dumps(self.request, sort_keys=True).encode()
        path = self.root / secrets.token_hex(8)
        path.write_bytes(body)
        subprocess.run(['ssh-keygen', '-Y', 'sign', '-q', '-f', str(self.key), '-n', namespace,
                        str(path)], check=True, capture_output=True)
        return {'payload': base64.b64encode(body).decode(),
                'signature': base64.b64encode(path.with_suffix('.sig').read_bytes()).decode()}

    def test_signed_request_accepted_once(self):
        envelope = self.signed()
        self.assertEqual(hostctl.verified_request(envelope, {'host': 'turing'}, now=1000), self.request)
        with self.assertRaises(FileExistsError):
            hostctl.verified_request(envelope, {'host': 'turing'}, now=1000)

    def test_tampered_request_rejected(self):
        envelope = self.signed()
        forged = dict(self.request, action='deploy')
        envelope['payload'] = base64.b64encode(json.dumps(forged).encode()).decode()
        with self.assertRaises(PermissionError):
            hostctl.verified_request(envelope, {'host': 'turing'}, now=1000)
        self.assertFalse(hostctl.STATE.exists())

    def test_expired_host_mismatch_and_wrong_namespace_rejected(self):
        for host, now in [('hinton', 1000), ('turing', 10000)]:
            with self.subTest(host=host, now=now), self.assertRaises(PermissionError):
                hostctl.verified_request(self.signed(), {'host': host}, now=now)
        with self.assertRaises(PermissionError):
            hostctl.verified_request(self.signed('other-purpose'), {'host': 'turing'}, now=1000)


if __name__ == '__main__':
    unittest.main()
