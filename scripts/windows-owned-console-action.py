"""Deliver one console action only to an exact newly owned foreground process."""
from pathlib import Path
import ctypes
from ctypes import wintypes
import hashlib
import json
import os
import re
import sys
import time
import traceback


def digest(path):
    value = hashlib.sha256()
    with Path(path).open('rb') as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b''):
            value.update(block)
    return value.hexdigest()


class Api:
    def __init__(self):
        assert os.name == 'nt'
        self.kernel = ctypes.WinDLL('kernel32', use_last_error=True)
        k = self.kernel
        k.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
        k.OpenProcess.restype = wintypes.HANDLE
        k.CloseHandle.argtypes = [wintypes.HANDLE]
        k.CloseHandle.restype = wintypes.BOOL
        k.GetProcessTimes.argtypes = [wintypes.HANDLE] + [ctypes.c_void_p] * 4
        k.GetProcessTimes.restype = wintypes.BOOL
        k.GetExitCodeProcess.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD)]
        k.GetExitCodeProcess.restype = wintypes.BOOL
        k.QueryFullProcessImageNameW.argtypes = [wintypes.HANDLE, wintypes.DWORD,
            wintypes.LPWSTR, ctypes.POINTER(wintypes.DWORD)]
        k.QueryFullProcessImageNameW.restype = wintypes.BOOL
        k.CreateToolhelp32Snapshot.argtypes = [wintypes.DWORD, wintypes.DWORD]
        k.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
        k.AttachConsole.argtypes = [wintypes.DWORD]
        k.AttachConsole.restype = wintypes.BOOL
        k.FreeConsole.argtypes = []
        k.FreeConsole.restype = wintypes.BOOL
        k.GetConsoleProcessList.argtypes = [ctypes.POINTER(wintypes.DWORD), wintypes.DWORD]
        k.GetConsoleProcessList.restype = wintypes.DWORD
        k.GetConsoleWindow.argtypes = []
        k.GetConsoleWindow.restype = wintypes.HWND
        k.SetConsoleCtrlHandler.argtypes = [ctypes.c_void_p, wintypes.BOOL]
        k.SetConsoleCtrlHandler.restype = wintypes.BOOL
        k.GenerateConsoleCtrlEvent.argtypes = [wintypes.DWORD, wintypes.DWORD]
        k.GenerateConsoleCtrlEvent.restype = wintypes.BOOL

    def identity(self, pid, physical=True):
        handle = self.kernel.OpenProcess(0x1000, False, int(pid))
        if not handle:
            error = ctypes.get_last_error()
            if error == 87:
                return None
            raise ctypes.WinError(error)
        try:
            status = wintypes.DWORD()
            assert self.kernel.GetExitCodeProcess(handle, ctypes.byref(status))
            if status.value != 259:
                return None
            times = [ctypes.c_uint64() for _ in range(4)]
            assert self.kernel.GetProcessTimes(handle, *(ctypes.byref(value) for value in times))
            size = wintypes.DWORD(32768)
            image = ctypes.create_unicode_buffer(size.value)
            assert self.kernel.QueryFullProcessImageNameW(handle, 0, image, ctypes.byref(size))
            row = dict(pid=int(pid), birth=times[0].value, image=image.value)
            if physical:
                path = Path(image.value)
                row.update(bytes=path.stat().st_size, sha256=digest(path))
            return row
        finally:
            assert self.kernel.CloseHandle(handle)

    def parents(self):
        class Entry(ctypes.Structure):
            _fields_ = [('size', wintypes.DWORD), ('usage', wintypes.DWORD),
                ('pid', wintypes.DWORD), ('heap', ctypes.c_size_t), ('module', wintypes.DWORD),
                ('threads', wintypes.DWORD), ('parent', wintypes.DWORD),
                ('priority', wintypes.LONG), ('flags', wintypes.DWORD), ('name', wintypes.WCHAR * 260)]
        first = self.kernel.Process32FirstW
        next_row = self.kernel.Process32NextW
        for function in [first, next_row]:
            function.argtypes = [wintypes.HANDLE, ctypes.POINTER(Entry)]
            function.restype = wintypes.BOOL
        snapshot = self.kernel.CreateToolhelp32Snapshot(2, 0)
        assert snapshot and snapshot != ctypes.c_void_p(-1).value
        rows = {}
        try:
            entry = Entry()
            entry.size = ctypes.sizeof(entry)
            assert first(snapshot, ctypes.byref(entry))
            while True:
                rows[int(entry.pid)] = int(entry.parent)
                if not next_row(snapshot, ctypes.byref(entry)):
                    assert ctypes.get_last_error() == 18
                    break
            return rows
        finally:
            assert self.kernel.CloseHandle(snapshot)

    def console(self):
        rows = (wintypes.DWORD * 64)()
        count = self.kernel.GetConsoleProcessList(rows, len(rows))
        assert count <= len(rows)
        return sorted(int(rows[i]) for i in range(count))

    def same(self, expected, physical=True):
        actual = self.identity(expected['pid'], physical)
        assert actual is not None and actual['birth'] == expected['birth']
        assert Path(actual['image']).resolve() == Path(expected['image']).resolve()
        if physical:
            assert actual['bytes'] == expected['bytes'] and actual['sha256'] == expected['sha256']
        return actual


def deliver(plan, result):
    assert os.name == 'nt' and os.environ.get('GITHUB_ACTIONS') == 'true'
    assert plan['schema'] == 1 and re.fullmatch('[0-9a-f]{32}', plan['nonce'])
    assert plan['action'] in ['ctrl_c', 'ctrl_break', 'console_close']
    assert digest(__file__) == plan['helperSHA256']
    root = Path(plan['privateRoot']).resolve(strict=True)
    target, spawner = plan['target'], plan['spawner']
    protected = set(plan['protectedPids'])
    assert spawner['pid'] in protected and target['pid'] not in protected
    assert target['pid'] != os.getpid()
    api = Api()
    api.same(spawner, False)
    before = api.same(target)
    if plan['kind'] == 'owned-python-console-probe':
        assert Path(before['image']).resolve() == Path(sys.executable).resolve()
    else:
        assert plan['kind'] == 'owned-khor-foreground'
        path = Path(before['image']).resolve()
        assert path.is_relative_to(root) and path.name.lower() == 'khor.exe'
    parents = api.parents()
    assert parents.get(target['pid']) == parents.get(os.getpid()) == spawner['pid']
    assert not api.console(), 'Console helper must start detached from the runner'
    assert api.kernel.AttachConsole(target['pid'])
    attached = True
    callback_type = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.DWORD)
    callback = callback_type(lambda event: True)
    try:
        assert api.kernel.SetConsoleCtrlHandler(ctypes.cast(callback, ctypes.c_void_p), True)
        members = api.console()
        assert set(members) == {target['pid'], os.getpid()}
        assert not (set(members) & protected), 'A protected process shares this console'
        window = api.kernel.GetConsoleWindow()
        assert window
        api.same(target)
        api.same(spawner, False)
        assert api.parents().get(target['pid']) == spawner['pid']
        result.update(targetBefore=before, consoleMembersBefore=members,
            consoleWindow=int(window), noProtectedProcessAttached=True,
            helperStartedDetached=True, exactOwnedTargetAndSpawnerBirthVerified=True)
        if plan['action'] == 'console_close':
            # The observer is no longer attached when Windows closes the sole
            # owned target's window. It can therefore preserve the result.
            assert api.kernel.FreeConsole()
            attached = False
            assert not api.console()
            api.same(target)
            user = ctypes.WinDLL('user32', use_last_error=True)
            user.IsWindow.argtypes = [wintypes.HWND]
            user.IsWindow.restype = wintypes.BOOL
            user.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
            user.PostMessageW.restype = wintypes.BOOL
            assert user.IsWindow(window)
            assert user.PostMessageW(window, 0x0010, 0, 0)
            result['helperDetachedBeforeWindowClose'] = True
        else:
            event = 0 if plan['action'] == 'ctrl_c' else 1
            assert api.kernel.GenerateConsoleCtrlEvent(event, 0)
            result['actualConsoleControlEvent'] = event
            time.sleep(0.1)
        result['actionActuallyRequested'] = True
    finally:
        if attached:
            assert api.kernel.FreeConsole()
    result['helperEndedDetached'] = not api.console()
    assert result['helperEndedDetached']


if __name__ == '__main__':
    assert len(sys.argv) == 3
    plan_path, output = map(Path, sys.argv[1:])
    plan = json.loads(plan_path.read_text())
    root = Path(plan['privateRoot']).resolve(strict=True)
    assert plan_path.resolve().is_relative_to(root) and output.resolve().is_relative_to(root)
    result = dict(exit=1, action=plan['action'], nonce=plan['nonce'], helperPid=os.getpid(),
        helperSHA256=digest(__file__), noProductFunctionOrReplyReplaced=True, wholeGoalComplete=False)
    try:
        deliver(plan, result)
        result['exit'] = 0
    except BaseException as error:
        result.update(error=repr(error), traceback=traceback.format_exc())
    with output.open('x', encoding='utf-8') as stream:
        json.dump(result, stream, indent=2)
        stream.write('\n')
        stream.flush()
        os.fsync(stream.fileno())
    raise SystemExit(result['exit'])
