"""A disappearing Rust temporary file must not terminate the runner."""
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from supervise_macos import directory_bytes


class MacStorageTests(unittest.TestCase):
    def measure(self, path, *, code=1, total='57', warning=None):
        result = subprocess.CompletedProcess(['du'], code, total + '\t' + str(path) + '\n',
                                             warning or f'du: {path}/targets/rustc-temp: No such file or directory\n')
        def run(*args, **kwargs):
            if kwargs.get('check') and code:
                raise subprocess.CalledProcessError(code, args[0], result.stdout, result.stderr)
            return result
        with patch('supervise_macos.subprocess.run', side_effect=run):
            return directory_bytes(path)

    def test_disappeared_descendant_preserves_the_reported_total(self):
        with tempfile.TemporaryDirectory() as root:
            self.assertEqual(self.measure(Path(root)), 57 * 1024)

    def test_permission_errors_are_not_ignored(self):
        with tempfile.TemporaryDirectory() as root:
            with self.assertRaises(subprocess.CalledProcessError):
                self.measure(Path(root), warning=f'du: {root}/private: Permission denied\n')

    def test_mixed_errors_are_not_ignored(self):
        with tempfile.TemporaryDirectory() as root:
            warning = f'du: {root}/temp: No such file or directory\ndu: {root}/private: Permission denied\n'
            with self.assertRaises(subprocess.CalledProcessError):
                self.measure(Path(root), warning=warning)

    def test_missing_root_is_not_a_disappeared_temporary_file(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / 'missing'
            with self.assertRaises((FileNotFoundError, subprocess.CalledProcessError)):
                self.measure(path, warning=f'du: {path}: No such file or directory\n')

    def test_invalid_total_is_not_a_zero_byte_cache(self):
        with tempfile.TemporaryDirectory() as root:
            with self.assertRaises((ValueError, subprocess.CalledProcessError)):
                self.measure(Path(root), total='')

    def test_over_budget_total_is_preserved_despite_a_disappeared_file(self):
        with tempfile.TemporaryDirectory() as root:
            size_kib = 26 * 1024 ** 2
            self.assertEqual(self.measure(Path(root), total=str(size_kib)), size_kib * 1024)


if __name__ == '__main__':
    unittest.main()
