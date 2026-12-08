"""Read original footprint metrics plus actual native application coalitions."""
import ctypes
import datetime
import errno
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

assert sys.platform == 'darwin' and os.environ.get('RUNNER_ENVIRONMENT') == 'github-hosted'

RUSAGE_V4 = 4
libproc = ctypes.CDLL("/usr/lib/libproc.dylib", use_errno=True)
read_usage = libproc.proc_pid_rusage
read_usage.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_void_p]
read_usage.restype = ctypes.c_int


class Usage(ctypes.Structure):
    _fields_ = [
        ("uuid", ctypes.c_uint8 * 16),
        ("user", ctypes.c_uint64), ("system", ctypes.c_uint64),
        ("wakeups_and_pages", ctypes.c_uint64 * 4),
        ("resident", ctypes.c_uint64), ("footprint", ctypes.c_uint64),
        ("started", ctypes.c_uint64), ("remaining_before_peak", ctypes.c_uint64 * 19),
        ("lifetime_peak", ctypes.c_uint64), ("remaining", ctypes.c_uint64 * 6),
    ]


def usage(pid):
    info = Usage()
    if read_usage(pid, RUSAGE_V4, ctypes.byref(info)) != 0:
        raise OSError(ctypes.get_errno(), "proc_pid_rusage failed")
    return info


def footprint_categories(pid):
    report = subprocess.check_output(
        ["/usr/bin/footprint", "-p", str(pid), "-f", "bytes", "--swapped"],
        text=True, stderr=subprocess.STDOUT, timeout=8,
    )
    total = re.search(r"Footprint: +([\d,]+) B", report)
    if total is None:
        raise RuntimeError("no process footprint in report")
    categories = {}
    columns = re.compile(r"^\s*([\d,]+) B\s+([\d,]+) B\s+([\d,]+) B\s+([\d,]+) B\s+(\d+)\s+(.+)$")
    for line in report.splitlines():
        match = columns.match(line)
        if match and match[6] in ("MALLOC_LARGE", "MALLOC_SMALL", "MALLOC_REALLOC",
                                 "MALLOC_NANO", "MALLOC_TINY", "WebKit malloc", "stack"):
            values = [int(field.replace(",", "")) for field in match.groups()[:5]]
            categories[match[6]] = dict(zip(("dirty", "swapped", "clean", "reclaimable", "regions"), values))
    return {"bytes": int(total[1].replace(",", "")), "categories": categories}


# XNU f6217f891ac0bb64f3d375211650a4c1ff8ca1ea, proc_info_private.h:
# two coalition IDs followed by three reserved uint64_t fields (40 bytes).
class Coalitions(ctypes.Structure):
    _fields_ = [('ids', ctypes.c_uint64 * 2), ('reserved', ctypes.c_uint64 * 3)]


libproc.proc_pidinfo.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_uint64,
                               ctypes.c_void_p, ctypes.c_int]
libproc.proc_pidinfo.restype = ctypes.c_int
libproc.proc_pidpath.argtypes = [ctypes.c_int, ctypes.c_void_p, ctypes.c_uint32]
libproc.proc_pidpath.restype = ctypes.c_int
libproc.proc_listpids.argtypes = [ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p, ctypes.c_int]
libproc.proc_listpids.restype = ctypes.c_int


def coalition_ids(pid):
    value = Coalitions()
    assert ctypes.sizeof(value) == 40
    got = libproc.proc_pidinfo(pid, 20, 0, ctypes.byref(value), ctypes.sizeof(value))
    if got != ctypes.sizeof(value):
        raise OSError(ctypes.get_errno(), f'Incomplete coalition data for PID {pid}: {got}')
    return tuple(value.ids)


def executable(pid):
    buffer = ctypes.create_string_buffer(4096)
    if libproc.proc_pidpath(pid, buffer, len(buffer)) <= 0:
        raise OSError(ctypes.get_errno(), f'No executable path for PID {pid}')
    return buffer.value.decode()


def user_pids():
    # PROC_UID_ONLY reads only the observer's own effective user.
    needed = libproc.proc_listpids(4, os.getuid(), None, 0)
    assert 0 < needed < 65536 * ctypes.sizeof(ctypes.c_int)
    buffer = (ctypes.c_int * (needed // ctypes.sizeof(ctypes.c_int) + 128))()
    got = libproc.proc_listpids(4, os.getuid(), buffer, ctypes.sizeof(buffer))
    assert 0 < got < ctypes.sizeof(buffer) and got % ctypes.sizeof(ctypes.c_int) == 0
    return [int(p) for p in buffer[:got // ctypes.sizeof(ctypes.c_int)] if p > 0]


def identity(pid):
    before = usage(pid)
    path = executable(pid)
    coalitions = coalition_ids(pid)
    after = usage(pid)
    assert before.started == after.started > 0
    # The kernel reads the historical peak before the current ledger balance.
    # A live process can allocate between those reads; retain both raw values.
    peak_below_current = after.lifetime_peak < after.footprint
    return dict(pid=pid, startAbstime=int(after.started), executable=path,
                resourceCoalition=int(coalitions[0]), jetsamCoalition=int(coalitions[1]),
                physicalFootprintBytes=int(after.footprint), residentBytes=int(after.resident),
                lifetimePeakBytes=int(after.lifetime_peak),
                reportedPeakBelowCurrent=peak_below_current,
                rawV4WhenReportedPeakBelowCurrent=bytes(after).hex() if peak_below_current else None,
                userTimeNs=int(after.user),
                systemTimeNs=int(after.system))


def same_identity(expected):
    try:
        actual = identity(expected['pid'])
    except OSError as error:
        if error.errno == errno.ESRCH:
            return False
        raise
    if actual['startAbstime'] != expected['startAbstime']:
        return False
    assert all(actual[k] == expected[k]
               for k in ['pid', 'executable', 'resourceCoalition']), 'Observed identity changed without a new birth'
    return True


def group(gui, observer_coalition):
    assert same_identity(gui)
    assert gui['resourceCoalition'] > 0 and gui['resourceCoalition'] != observer_coalition
    rows, failures = [], []
    for pid in user_pids():
        try:
            coalitions = coalition_ids(pid)
            if coalitions[0] != gui['resourceCoalition']:
                continue
            row = identity(pid)
            assert row['resourceCoalition'] == gui['resourceCoalition']
            rows.append(row)
        except OSError as error:
            failures.append(dict(pid=pid, errorClass=type(error).__name__, errno=error.errno))
    assert len({row['pid'] for row in rows}) == len(rows)
    assert any(row['pid'] == gui['pid'] and row['startAbstime'] == gui['startAbstime'] for row in rows)
    return dict(monotonic=time.monotonic(), processes=rows, readErrors=failures,
                sumPhysicalFootprintBytes=sum(row['physicalFootprintBytes'] for row in rows),
                metric='sum of per-process proc_pid_rusage v4 physical footprint',
                uniquePidsOnly=True, noClaimOfUnsampledPeakOrSystemSharedDaemonAttribution=True)
