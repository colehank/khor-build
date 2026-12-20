"""Storage admission must reject stale, incomplete and over-budget meters."""
import json
import io
from contextlib import redirect_stdout
from pathlib import Path
import signal
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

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
        with patch.object(storage.subprocess, 'run', return_value=SimpleNamespace(
                 returncode=1, stdout='4 /nfs/t1/managed\n', stderr='du: Input/output error\n')):
            with self.assertRaisesRegex(RuntimeError, 'Incomplete storage traversal'):
                storage.scan_part(Path('/nfs/t1/managed/part'), Path('/nfs/t1/managed'), 1e20)

    def test_private_cache_counted_with_worker_identity(self):
        with patch.object(storage.os, 'getuid', return_value=0), \
             patch('pwd.getpwuid', return_value=SimpleNamespace(pw_name='operator')), \
             patch.object(storage.time, 'time', return_value=1000), \
             patch.object(storage.shutil, 'disk_usage', return_value=SimpleNamespace(free=100 * 1024**3)), \
             patch.object(storage, 'as_user', side_effect=[
                 json.dumps({'used_bytes': 4096, 'private': ['/nfs/t1/managed/private']}).encode(),
                 json.dumps({'used_bytes': 12288, 'private': []}).encode(), b'']) as run:
            storage.measure(self.policy)
            self.assertEqual(run.call_args_list[1].args[0], 'khor-build')
            published = run.call_args.args[2]
            self.assertEqual(published['used_bytes'], 16 * 1024)

    def test_worker_permission_error_prevents_publication(self):
        with patch.object(storage.os, 'getuid', return_value=0), \
             patch('pwd.getpwuid', return_value=SimpleNamespace(pw_name='operator')), \
             patch.object(storage, 'as_user', side_effect=[
                 json.dumps({'used_bytes': 4096, 'private': ['/nfs/t1/managed/private']}).encode(),
                 json.dumps({'used_bytes': 12288, 'private': ['/nfs/t1/managed/private/no-access']}).encode()]) as run:
            with self.assertRaises(PermissionError):
                storage.measure(self.policy)
            self.assertEqual(run.call_count, 2)


class ParallelScanTests(unittest.TestCase):
    def test_plan_counts_every_entry_without_following_links(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / 'root'; root.mkdir()
            folder = root
            for name in ('a', 'b', 'c', 'd'):
                folder = folder / name; folder.mkdir()
            (root / 'file').write_bytes(b'x' * 8192)
            outside = Path(tmp) / 'outside'; outside.mkdir()
            (outside / 'excluded').write_bytes(b'x' * 8192)
            (root / 'link').symlink_to(outside)
            frontier, counted = storage.scan_plan([root])
            self.assertEqual(frontier, [root / 'a/b/c'])
            expected = sum(path.lstat().st_blocks * 512 for path in
                           (root, root / 'a', root / 'a/b', root / 'file', root / 'link'))
            self.assertEqual(counted, expected)

    def test_large_part_is_subdivided_and_incomplete_total_discarded(self):
        root = Path('/nfs/t1/managed'); large = root / 'large'; small = root / 'small'
        leaves = [large / 'a', large / 'b']
        def scan(path, *_):
            if path == large:
                raise subprocess.TimeoutExpired(['du'], 20, output=b'999999 partial')
            return {small: 1024, leaves[0]: 2048, leaves[1]: 4096}[path], []
        output = io.StringIO()
        with patch.object(storage.os, 'getuid', return_value=1110), \
             patch.object(storage.sys, 'stdin', io.StringIO(json.dumps({'roots': [str(root)], 'timeout': 30}))), \
             patch.object(storage, 'scan_plan', side_effect=[([large, small], 8192), (leaves, 16384)]), \
             patch.object(storage, 'scan_part', side_effect=scan), redirect_stdout(output):
            storage.scan({'storage_root': str(root)})
        self.assertEqual(json.loads(output.getvalue()), {'used_bytes': 31744, 'private': []})

    def test_unrecognized_failure_never_publishes_partial_parallel_total(self):
        root = Path('/nfs/t1/managed'); output = io.StringIO()
        with patch.object(storage.os, 'getuid', return_value=1110), \
             patch.object(storage.sys, 'stdin', io.StringIO(json.dumps({'roots': [str(root)], 'timeout': 30}))), \
             patch.object(storage, 'scan_plan', return_value=([root / 'a'], 4096)), \
             patch.object(storage, 'scan_part', side_effect=RuntimeError('Input/output error')), \
             redirect_stdout(output), self.assertRaisesRegex(RuntimeError, 'Input/output error'):
            storage.scan({'storage_root': str(root)})
        self.assertEqual(output.getvalue(), '')

    def test_timeout_kills_entire_scanner_process_group(self):
        process = Mock(pid=1234)
        process.communicate.side_effect = [subprocess.TimeoutExpired(['scan'], 1), (b'', b'')]
        with patch.object(storage.subprocess, 'Popen', return_value=process), \
             patch.object(storage.os, 'killpg') as kill:
            with self.assertRaisesRegex(TimeoutError, 'total deadline'):
                storage.as_user('worker', 'scan', {}, 1e20)
        kill.assert_called_once_with(1234, signal.SIGKILL)

    def test_du_missing_descendant_is_tolerated_but_invalid_total_is_rejected(self):
        root = Path('/nfs/t1/managed'); part = root / 'part'
        missing = "/usr/bin/du: cannot access '/nfs/t1/managed/part/temp': No such file or directory\n"
        with patch.object(storage.subprocess, 'run', return_value=SimpleNamespace(
                returncode=1, stdout=str(12) + '\t' + str(part) + '\n', stderr=missing)):
            self.assertEqual(storage.scan_part(part, root, 1e20), (12288, []))
        with patch.object(storage.subprocess, 'run', return_value=SimpleNamespace(
                returncode=0, stdout='not a total', stderr='')):
            with self.assertRaisesRegex(RuntimeError, 'allocation total'):
                storage.scan_part(part, root, 1e20)


class StorageRecoveryTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.control = Path(self.tmp.name) / 'control'
        self.patch = patch.object(storage, 'CONTROL', self.control)
        self.patch.start(); self.addCleanup(self.patch.stop)

    def test_only_a_guard_paused_runner_recovers(self):
        with patch.object(storage.subprocess, 'check_output', return_value='active\n'), \
             patch.object(storage.subprocess, 'run', return_value=SimpleNamespace(returncode=0)) as run:
            storage.pause_runner()
            self.assertTrue((self.control / 'storage-paused').exists())
            storage.resume_runner()
        self.assertIn(['/bin/systemctl', 'start', storage.SERVICE], [call.args[0] for call in run.call_args_list])
        self.assertFalse((self.control / 'storage-paused').exists())

    def test_already_stopped_runner_does_not_gain_auto_start_intent(self):
        with patch.object(storage.subprocess, 'check_output', return_value='inactive\n'), \
             patch.object(storage.subprocess, 'run') as run:
            storage.pause_runner(); storage.resume_runner()
        run.assert_not_called()

    def test_explicit_stop_cancels_pending_recovery(self):
        self.control.mkdir(); (self.control / 'storage-paused').write_text('{}')
        with patch.object(storage.subprocess, 'run') as run:
            storage.stop_runner(); storage.resume_runner()
        self.assertEqual([call.args[0] for call in run.call_args_list], [['/bin/systemctl', 'stop', storage.SERVICE]])

    def test_ready_report_is_published_before_recovery(self):
        status = Path(self.tmp.name) / 'status'; policy = Path(self.tmp.name) / 'policy'
        policy.write_text('{}')
        def recover():
            report = json.loads((status / 'storage.json').read_text())
            self.assertTrue(report['ready'])
        with patch.object(storage.os, 'geteuid', return_value=0), \
             patch.object(storage, 'STATUS', status), patch.object(storage, 'POLICY', policy), \
             patch.object(storage, 'snapshot', return_value={}), \
             patch.object(storage, 'resume_runner', side_effect=recover) as resume, \
             patch.object(storage.time, 'sleep', side_effect=StopIteration), self.assertRaises(StopIteration):
            storage.watch({})
        resume.assert_called_once_with()
