"""Snapshot replacement races must not bypass fail-closed admission."""
import json
import unittest
from unittest.mock import Mock, patch

import gate


class WindowsStateReadTests(unittest.TestCase):
    def test_transient_replace_race_recovers(self):
        path = Mock()
        path.read_text.side_effect = [PermissionError(), FileNotFoundError(), '{"time": 12}']
        with patch.object(gate.time, 'sleep') as sleep:
            self.assertEqual(gate.read_windows_state(path), {'time': 12})
        self.assertEqual(sleep.call_count, 2)

    def test_persistent_denial_still_rejects(self):
        path = Mock()
        path.read_text.side_effect = PermissionError('denied')
        with patch.object(gate.time, 'sleep'), self.assertRaises(PermissionError):
            gate.read_windows_state(path)
        self.assertEqual(path.read_text.call_count, 20)

    def test_invalid_snapshot_is_not_hidden(self):
        path = Mock()
        path.read_text.return_value = 'invalid'
        with patch.object(gate.time, 'sleep') as sleep, self.assertRaises(json.JSONDecodeError):
            gate.read_windows_state(path)
        sleep.assert_not_called()


if __name__ == '__main__':
    unittest.main()
