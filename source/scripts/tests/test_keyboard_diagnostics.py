"""A failed diagnostic must retain its class without leaking page/input text."""
import json
import ast
import inspect
import unittest
from khor_lab import mobile


class KeyboardDiagnosticsTest(unittest.TestCase):
    def test_success_is_preserved(self):
        samples = {}
        mobile.capture_keyboard_diagnostic(samples, 'after_error', lambda: {'mode': 'none'})
        self.assertEqual(samples, {'after_error': {'mode': 'none'}})

    def test_timeout_js_and_host_failures_stay_distinct(self):
        for error, expected in [(mobile.WebViewObservationTimeout('private text'), 1),
                                (ValueError('private text'), 2), (OSError('private text'), 3),
                                (RuntimeError('private text'), 4)]:
            with self.subTest(expected=expected):
                def observe():
                    raise error
                samples = {}
                mobile.capture_keyboard_diagnostic(samples, 'touch_events', observe)
                self.assertEqual(samples, {'observation_failures': [{'stage': 2, 'kind': expected}]})
                self.assertNotIn('private text', json.dumps(samples))
                self.assertNotIn('touch_events', samples)

    def test_primary_error_remains_an_error(self):
        samples = {}
        with self.assertRaisesRegex(ValueError, 'Wrong UIKit keyboard state'):
            try:
                raise ValueError('Wrong UIKit keyboard state: True')
            finally:
                mobile.capture_keyboard_diagnostic(samples, 'after_error',
                    lambda: (_ for _ in ()).throw(mobile.WebViewObservationTimeout('private text')))
        self.assertEqual(samples['observation_failures'], [{'stage': 1, 'kind': 1}])

    def test_unknown_diagnostic_names_are_rejected(self):
        with self.assertRaises(ValueError):
            mobile.capture_keyboard_diagnostic({}, 'private text', lambda: True)

    def test_wrong_paste_is_rejected_without_exporting_input(self):
        with self.assertRaisesRegex(ValueError, 'Unexpected terminal input') as error:
            mobile.wait_for_terminal_paste(None, lambda: ['private text'], 'expected fixture')
        self.assertNotIn('private text', str(error.exception))

    def test_one_native_tap_still_requires_the_actual_keyboard_state(self):
        tree = ast.parse(inspect.getsource(mobile.terminal_keyboard_check))
        tap = next(node for node in ast.walk(tree) if isinstance(node, ast.FunctionDef) and node.name == 'tap')
        commands, checks, samples = [], [], {}

        def wait_for(read, allowed, label):
            value = read()
            if not allowed(value):
                raise ValueError(label)
            return value

        values = {'wait_for': wait_for, 'evaluate': lambda script: {'point': {'x': 32, 'y': 476}, 'hitCode': 1},
                  'samples': samples, 'serial': 12, 'command': lambda *args: commands.append(args),
                  'native_keyboard': lambda: checks.append(True) or True}
        exec(compile(ast.Module(body=[tap], type_ignores=[]), '<production tap>', 'exec'), values)
        with self.assertRaisesRegex(ValueError, 'Wrong UIKit keyboard state'):
            values['tap']('return {x:32,y:476};', keyboard=False, phase=2)
        self.assertEqual(commands, [('/execute/sync', {'script': 'mobile: tap', 'args': [{'x': 32, 'y': 476}]})])
        self.assertEqual(checks, [True])
        self.assertEqual(samples['tap_requests'][0]['phase'], 2)
        self.assertEqual(samples['tap_requests'][0]['serial'], 12)


if __name__ == '__main__':
    unittest.main()
