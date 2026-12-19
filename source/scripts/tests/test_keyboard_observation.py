"""Missing or malformed UIKit evidence must not become keyboard absence/presence."""
import json
from pathlib import Path
import tempfile
import unittest
from khor_lab.mobile import native_keyboard_observation

class KeyboardObservationTest(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory()
        self.addCleanup(self.scratch.cleanup)
        self.path = Path(self.scratch.name) / 'keyboard-native.json'
        self.base = dict(schema=1, launch='private-launch', pid=12, sequence=1,
                         event='shown', visible=True, frame=[0, 498, 402, 376])

    def read(self, **changes):
        self.path.write_text(json.dumps({**self.base, **changes}))
        return native_keyboard_observation(self.path)

    def test_missing_is_unknown_not_hidden(self):
        self.assertIsNone(native_keyboard_observation(self.path))

    def test_completed_native_frame_is_preserved(self):
        self.assertEqual(self.read(), self.base)
        self.assertFalse(self.read(sequence=2, event='hidden', visible=False)['visible'])

    def test_initial_state_cannot_prove_shown_keyboard(self):
        with self.assertRaises(ValueError):
            self.read(sequence=0, event='initial')

    def test_hidden_event_cannot_prove_shown_keyboard(self):
        with self.assertRaises(ValueError):
            self.read(event='hidden')

    def test_empty_or_nonfinite_frame_cannot_prove_presence(self):
        for frame in ([0, 0, 402, 0], [0, 0, float('nan'), 300], [0, 0, 1]):
            with self.subTest(frame=frame), self.assertRaises(ValueError):
                self.read(frame=frame)

    def test_receipt_requires_native_identity_and_boolean(self):
        for changes in (dict(pid=0), dict(launch=''), dict(visible='true'), dict(sequence=-1)):
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                self.read(**changes)

if __name__ == '__main__':
    unittest.main()
