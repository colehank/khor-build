from pathlib import Path
import sys
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from khor_lab import mobile


class TerminalPasteProbeTests(unittest.TestCase):
    payload = '\x1b[200~khor 剪贴板测试\x1b[201~'

    def test_delayed_permission_snapshot_can_retry_without_another_paste_tap(self):
        clock = 0
        chunks = []
        commands = []

        def command(path, data):
            nonlocal clock
            commands.append((path, data))
            if len(commands) == 1:
                clock += 75
                raise ValueError('Timed out while fetching snapshot from testmanagerd')
            chunks.append(self.payload)

        with patch.object(mobile, 'time') as timer:
            timer.monotonic.side_effect = lambda: clock
            mobile.wait_for_terminal_paste(command, lambda: chunks, self.payload)
        accept = ('/execute/sync', {'script': 'mobile: alert',
                                    'args': [{'action': 'accept', 'buttonLabel': 'Allow Paste'}]})
        self.assertEqual(commands, [accept, accept])

    def test_previously_allowed_paste_needs_no_alert(self):
        command = Mock()
        mobile.wait_for_terminal_paste(command, lambda: [self.payload], self.payload)
        command.assert_not_called()

    def test_empty_or_duplicate_input_fails(self):
        for chunks in ([], [self.payload, self.payload]):
            with self.subTest(chunks=chunks), patch.object(mobile, 'time') as timer:
                timer.monotonic.side_effect = [0, 181]
                with self.assertRaises(ValueError):
                    mobile.wait_for_terminal_paste(Mock(), lambda: chunks, self.payload)
