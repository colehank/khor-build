import importlib.util
import json
from pathlib import Path
import unittest
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location('ci_timing', Path(__file__).resolve().parents[1] / 'ci-timing.py')
timing = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(timing)


class TimingTests(unittest.TestCase):
    def test_skipped_and_invalid_timestamps_remain_unknown(self):
        self.assertIsNone(timing.seconds(None, '2026-12-12T00:00:00Z'))
        self.assertIsNone(timing.seconds('2026-12-12T00:01:00Z', '2026-12-12T00:00:00Z'))
        self.assertEqual(timing.seconds('2026-12-12T00:00:00Z', '2026-12-12T00:01:00Z'), 60)

    def test_paginated_latest_jobs_keep_the_first_failure_without_fetching_log_bodies(self):
        run = {'created_at': '2026-12-12T00:00:00Z', 'updated_at': '2026-12-12T00:02:00Z',
               'status': 'completed', 'conclusion': 'failure', 'html_url': 'https://example.test/run',
               'head_sha': 'a' * 40, 'run_attempt': 2}
        job = {'id': 1, 'name': 'native', 'conclusion': 'failure',
               'created_at': '2026-12-12T00:00:20Z',
               'started_at': '2026-12-12T00:00:30Z', 'completed_at': '2026-12-12T00:02:00Z',
               'steps': [{'number': 1, 'name': 'build', 'conclusion': 'failure',
                          'started_at': '2026-12-12T00:00:30Z', 'completed_at': '2026-12-12T00:01:30Z'},
                         {'number': 2, 'name': 'collect', 'conclusion': 'failure'}]}
        skipped = {'id': 2, 'name': 'publish', 'conclusion': 'skipped', 'started_at': None,
                   'completed_at': None}
        with patch.object(timing.subprocess, 'check_output', side_effect=[json.dumps(run),
                          json.dumps([{'jobs': [job]}, {'jobs': [skipped]}])]) as request:
            report = timing.collect('owner/repo', 42)
        self.assertEqual(report['wall_seconds'], 120)
        self.assertEqual(len(report['jobs']), 2)
        self.assertEqual(report['jobs'][0]['first_failed_step']['name'], 'build')
        self.assertEqual(report['jobs'][0]['seconds'], 90)
        self.assertEqual(report['jobs'][0]['start_offset_seconds'], 30)
        self.assertEqual(report['jobs'][0]['queue_seconds'], 10)
        self.assertEqual(report['jobs'][0]['retry']['command'], ['gh', 'run', 'rerun', '42', '--repo', 'owner/repo', '--job', '1'])
        self.assertIsNone(report['jobs'][1]['queue_seconds'])
        self.assertIsNone(report['jobs'][1]['retry'])
        self.assertIsNone(report['jobs'][1]['seconds'])
        self.assertEqual(request.call_count, 2)
        self.assertIn('--paginate', request.call_args.args[0])
        self.assertIn('--slurp', request.call_args.args[0])
        self.assertIn('filter=latest', request.call_args.args[0][-1])


if __name__ == '__main__':
    unittest.main()
