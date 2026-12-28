"""Cryptographic admission checks with an ephemeral test key only."""
import json
from pathlib import Path
import subprocess
import tempfile
import unittest

from admission import OWNER, b64, verify_ticket


class SignedRequestTestCase(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.directory = tempfile.TemporaryDirectory()
        cls.root = Path(cls.directory.name)
        cls.key = cls.root / 'test.pem'
        cls.public = cls.root / 'test.pub'
        subprocess.run(['openssl', 'genpkey', '-algorithm', 'RSA', '-pkeyopt', 'rsa_keygen_bits:2048', '-out', str(cls.key)], check=True, capture_output=True)
        subprocess.run(['openssl', 'pkey', '-in', str(cls.key), '-pubout', '-out', str(cls.public)], check=True, capture_output=True)

    @classmethod
    def tearDownClass(cls):
        cls.directory.cleanup()

    def setUp(self):
        self.data = {'schema': 1, 'issued_at': 1000, 'source_repository': 'colehank/khor',
                     'actor_id': OWNER, 'triggering_actor': 'colehank', 'source_sha': 'a'*40,
                     'executor_sha': 'b'*40, 'request_id': '123-1', 'kind': 'quality'}

    def sign(self, data):
        raw = json.dumps(data, sort_keys=True).encode()
        sig = subprocess.check_output(['openssl', 'dgst', '-sha256', '-sign', str(self.key)], input=raw)
        return b64(raw) + '.' + b64(sig)


class TicketTests(SignedRequestTestCase):
    def ticket(self):
        return self.sign(self.data)

    def test_owner_ticket_binds_product_and_executor(self):
        self.assertEqual(verify_ticket(self.ticket(), self.public, 'b'*40, now=1000), self.data)
        with self.assertRaises(PermissionError):
            verify_ticket(self.ticket(), self.public, 'c'*40, now=1000)

    def test_tampered_product_commit_rejected(self):
        ticket = self.ticket()
        self.data['source_sha'] = 'c'*40
        forged = b64(json.dumps(self.data, sort_keys=True).encode()) + '.' + ticket.split('.')[1]
        with self.assertRaises(PermissionError):
            verify_ticket(forged, self.public, 'b'*40, now=1000)

    def test_expired_and_external_origin_rejected_even_with_valid_signature(self):
        with self.assertRaises(PermissionError):
            verify_ticket(self.ticket(), self.public, 'b'*40, now=1000+25*3600)
        for field, value in [('actor_id', 1), ('pr_author_id', 1), ('pr_repository', 'other/fork'), ('source_repository', 'other/khor')]:
            original = dict(self.data)
            self.data[field] = value
            with self.subTest(field=field), self.assertRaises(PermissionError):
                verify_ticket(self.ticket(), self.public, 'b'*40, now=1000)
            self.data = original


if __name__ == '__main__':
    unittest.main()
