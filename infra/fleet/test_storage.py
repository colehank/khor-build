"""Storage admission must reject stale, incomplete and over-budget meters."""
import json
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import storage_linux as storage


class StorageAdmissionTests(unittest.TestCase):
    def setUp(self):
        self.policy = {'storage_root': '/nfs/t1/managed', 'shared_soft_budget_bytes': 1024**4}
        self.data = {'time': 1000, 'budget_bytes': 1024**4, 'used_bytes': 100,
                     'free_bytes': 100 * 1024**3}

    def snapshot(self, **updates):
        data = dict(self.data, **updates)
        with patch.object(storage.time, 'time', return_value=1010), \
             patch.object(storage.subprocess, 'run', return_value=SimpleNamespace(
                 returncode=0, stdout=json.dumps(data).encode(), stderr=b'')), \
             patch.object(storage.shutil, 'disk_usage', return_value=SimpleNamespace(free=10 * 1024**3)):
            return storage.snapshot(self.policy)

    def test_current_meter_admitted(self):
        self.assertEqual(self.snapshot(), self.data)

    def test_stale_future_and_overbudget_meters_rejected(self):
        for update in [{'time': 0}, {'time': 2000}, {'used_bytes': -1},
                       {'used_bytes': 1024**4 + 1}, {'budget_bytes': 2 * 1024**4},
                       {'free_bytes': 63 * 1024**3}]:
            with self.subTest(update=update), self.assertRaises(RuntimeError):
                self.snapshot(**update)

    def test_unreadable_meter_rejected(self):
        with patch.object(storage.subprocess, 'run', return_value=SimpleNamespace(
                returncode=1, stdout=b'', stderr=b'Permission denied')):
            with self.assertRaises(RuntimeError):
                storage.snapshot(self.policy)

    def test_unrecognized_du_error_never_ignored(self):
        with patch.object(storage.os, 'getuid', return_value=0), \
             patch('pwd.getpwuid', return_value=SimpleNamespace(pw_name='operator')), \
             patch.object(storage.subprocess, 'run', return_value=SimpleNamespace(
                 returncode=1, stdout='4 /nfs/t1/managed\n', stderr='du: Input/output error\n')):
            with self.assertRaisesRegex(RuntimeError, 'Incomplete storage traversal'):
                storage.measure(self.policy)

    def test_private_cache_counted_with_worker_identity(self):
        denied = "/usr/bin/du: cannot read directory '/nfs/t1/managed/private': Permission denied\n"
        with patch.object(storage.os, 'getuid', return_value=0), \
             patch('pwd.getpwuid', return_value=SimpleNamespace(pw_name='operator')), \
             patch.object(storage.time, 'time', return_value=1000), \
             patch.object(storage.shutil, 'disk_usage', return_value=SimpleNamespace(free=100 * 1024**3)), \
             patch.object(storage.subprocess, 'run', return_value=SimpleNamespace(
                 returncode=1, stdout='4 /nfs/t1/managed\n', stderr=denied)) as run, \
             patch.object(storage.subprocess, 'check_output', return_value='12 /nfs/t1/managed/private\n') as worker:
            storage.measure(self.policy)
            self.assertEqual(worker.call_args.args[0][2], 'khor-build')
            published = json.loads(run.call_args.kwargs['input'])
            self.assertEqual(published['used_bytes'], 16 * 1024)
