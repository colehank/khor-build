"""Guard the simulator shared-RSS regression without weakening memory checks."""
import ctypes
import errno
import unittest
from unittest.mock import Mock

from supervise_macos import DarwinMemory, RusageInfoV0, memory_error, sample_memory

GIB = 1024 ** 3


class MacMemoryTests(unittest.TestCase):
    def test_shared_resident_pages_do_not_spend_the_footprint_budget_twice(self):
        live = {10: {'rss': 9 * GIB}, 11: {'rss': 9 * GIB}}
        meter = Mock()
        meter.footprint.side_effect = [GIB, GIB]
        meter.pressure.return_value = 1
        observed, footprint, pressure = sample_memory(live, meter)
        self.assertEqual(sum(p['rss'] for p in observed.values()), 18 * GIB)
        self.assertEqual(footprint, 2 * GIB)
        self.assertEqual(memory_error(footprint, 14 * GIB, pressure, None, 100), (None, None))
        self.assertIsNotNone(memory_error(15 * GIB, 14 * GIB, pressure, None, 100)[0])

    def test_transient_pressure_recovers_but_five_seconds_critical_stops(self):
        self.assertEqual(memory_error(GIB, 14 * GIB, 4, None, 100), (None, 100))
        self.assertEqual(memory_error(GIB, 14 * GIB, 4, 100, 104.9), (None, 100))
        self.assertIsNotNone(memory_error(GIB, 14 * GIB, 4, 100, 105)[0])
        self.assertEqual(memory_error(GIB, 14 * GIB, 1, 100, 104), (None, None))
        self.assertEqual(memory_error(GIB, 14 * GIB, 4, None, 105), (None, 105))

    def test_pid_exit_is_skipped_but_permission_denial_is_fatal(self):
        meter = DarwinMemory.__new__(DarwinMemory)
        def failed(pid, flavor, destination):
            ctypes.set_errno(errno.ESRCH)
            return -1
        meter.proc = failed
        self.assertIsNone(meter.footprint(999))
        def denied(pid, flavor, destination):
            ctypes.set_errno(errno.EPERM)
            return -1
        meter.proc = denied
        with self.assertRaises(PermissionError):
            meter.footprint(999)
        with self.assertRaises(PermissionError):
            sample_memory({999: {'rss': GIB}}, meter)

    def test_kernel_abi_matches_the_installed_apple_sdk(self):
        self.assertEqual(ctypes.sizeof(RusageInfoV0), 96)
        self.assertEqual(RusageInfoV0.phys_footprint.offset, 72)


if __name__ == '__main__':
    unittest.main()
