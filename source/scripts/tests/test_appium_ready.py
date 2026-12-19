"""Appium readiness is required before creating a session; no native SDK needed."""
from pathlib import Path
import sys
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from khor_lab.mobile import wait_for_appium


class AppiumReadyTest(unittest.TestCase):
    def setUp(self):
        self.now = 0
        self.server = Mock()
        self.server.poll.return_value = None
        self.clock = patch('khor_lab.mobile.time.monotonic', side_effect=lambda: self.now)
        self.pause = patch('khor_lab.mobile.time.sleep', side_effect=self.advance)
        self.clock.start()
        self.pause.start()
        self.addCleanup(self.clock.stop)
        self.addCleanup(self.pause.stop)

    def advance(self, delay):
        self.assertGreater(delay, 0)
        self.now += delay

    def test_driver_loading_responses_are_paced_until_ready(self):
        observations = []
        def request(method, path, *, timeout):
            self.assertEqual((method, path), ('GET', '/status'))
            ready = self.now >= 3
            observations.append((self.now, ready))
            return {'ready': ready}
        wait_for_appium(self.server, request)
        self.assertTrue(observations[-1][1], 'cannot continue from a not-ready response')
        self.assertLess(len(observations), 30, 'startup must not busy-spin')

    def test_cold_listener_is_required_before_session_creation(self):
        ready = []
        def request(*args, **kwargs):
            if self.now < 21:
                raise ConnectionRefusedError('listener is still starting')
            ready.append(True)
            return {'ready': True}
        wait_for_appium(self.server, request)
        self.assertEqual(ready, [True], 'a cold start cannot silently fall through to POST /session')

    def test_unready_server_fails_at_the_deadline(self):
        with self.assertRaisesRegex(ValueError, 'ready'):
            wait_for_appium(self.server, lambda *args, **kwargs: {'ready': False}, timeout=.6)
        self.assertLessEqual(self.now, .61)

    def test_process_exit_stops_startup_immediately(self):
        self.server.poll.return_value = 1
        request = Mock()
        with self.assertRaisesRegex(ValueError, 'stopped'):
            wait_for_appium(self.server, request)
        request.assert_not_called()
        self.assertEqual(self.now, 0)


if __name__ == '__main__':
    unittest.main()
