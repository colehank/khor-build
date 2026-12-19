"""Read only the owned app and its debug endpoint's necessary ancestry.

No process enumeration, unrelated command lines, PEB/VM reads, compilation,
PowerShell, credentials or user files. Output is the fixed proof protocol.
"""
import ctypes as c
from ctypes import wintypes as w
from contextlib import contextmanager
import json
import os
from pathlib import Path
import socket
import struct
import sys

STAGE = "request"


class ProofError(Exception):
    def __init__(self, kind="operation", status=0, check=0):
        self.kind, self.status, self.check = kind, status, check


def stage(value):
    global STAGE
    STAGE = value
    print(json.dumps({"progress": True, "stage": value}), flush=True)


def require(condition, check=0, kind="ownership"):
    if not condition:
        raise ProofError(kind, check=check)


class Win32:
    def __init__(self):
        self.kernel = c.WinDLL("kernel32", use_last_error=True)
        self.user = c.WinDLL("user32", use_last_error=True)
        self.gdi = c.WinDLL("gdi32", use_last_error=True)
        self.ip = c.WinDLL("iphlpapi", use_last_error=True)
        self.nt = c.WinDLL("ntdll", use_last_error=True)
        self.shell = c.WinDLL("shell32", use_last_error=True)
        self.bind(self.kernel, "OpenProcess", [w.DWORD, w.BOOL, w.DWORD], w.HANDLE)
        self.bind(self.kernel, "CloseHandle", [w.HANDLE], w.BOOL)
        self.bind(self.kernel, "GetProcessTimes", [w.HANDLE] + [c.POINTER(w.FILETIME)] * 4, w.BOOL)
        self.bind(self.kernel, "GetExitCodeProcess", [w.HANDLE, c.POINTER(w.DWORD)], w.BOOL)
        self.bind(self.kernel, "QueryFullProcessImageNameW", [w.HANDLE, w.DWORD, w.LPWSTR, c.POINTER(w.DWORD)], w.BOOL)
        self.bind(self.kernel, "LocalFree", [c.c_void_p], c.c_void_p)
        self.bind(self.nt, "NtQueryInformationProcess", [w.HANDLE, w.ULONG, c.c_void_p, w.ULONG, c.POINTER(w.ULONG)], c.c_long)
        self.bind(self.ip, "GetExtendedTcpTable", [c.c_void_p, c.POINTER(w.DWORD), w.BOOL, w.ULONG, w.ULONG, w.ULONG], w.DWORD)
        self.bind(self.shell, "CommandLineToArgvW", [w.LPCWSTR, c.POINTER(c.c_int)], c.POINTER(w.LPWSTR))
        self.bind(self.user, "GetWindowThreadProcessId", [w.HWND, c.POINTER(w.DWORD)], w.DWORD)
        self.bind(self.user, "IsWindowVisible", [w.HWND], w.BOOL)
        self.bind(self.user, "GetClientRect", [w.HWND, c.POINTER(w.RECT)], w.BOOL)
        self.bind(self.user, "GetDC", [w.HWND], w.HDC)
        self.bind(self.user, "ReleaseDC", [w.HWND, w.HDC], c.c_int)
        self.bind(self.gdi, "GetDeviceCaps", [w.HDC, c.c_int], c.c_int)
        self.callback = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
        self.bind(self.user, "EnumWindows", [self.callback, w.LPARAM], w.BOOL)

    @staticmethod
    def bind(library, name, args, result):
        function = getattr(library, name)
        function.argtypes, function.restype = args, result

    @staticmethod
    def failed(code=None):
        code = c.get_last_error() if code is None else code
        kind = "permission" if code == 5 else "not-found" if code in (2, 3, 87, 1168) else "resource" if code in (8, 14, 1450) else "operation"
        # HRESULT_FROM_WIN32, never the human error text or a path.
        value = (0x80070000 | (code & 0xFFFF)) if code > 0 else code
        if value >= 0x80000000:
            value -= 0x100000000
        raise ProofError(kind, value)

    @contextmanager
    def handle(self, pid):
        # Query only. No PROCESS_VM_READ / write / injection access.
        handle = self.kernel.OpenProcess(0x1400, False, pid)
        if not handle:
            self.failed()
        try:
            yield handle
        finally:
            self.kernel.CloseHandle(handle)

    def alive(self, handle):
        code = w.DWORD()
        if not self.kernel.GetExitCodeProcess(handle, c.byref(code)):
            self.failed()
        return code.value == 259

    def started(self, handle):
        times = [w.FILETIME() for _ in range(4)]
        if not self.kernel.GetProcessTimes(handle, *(c.byref(value) for value in times)):
            self.failed()
        return (times[0].dwHighDateTime << 32) | times[0].dwLowDateTime

    def image(self, handle):
        size = w.DWORD(32768)
        name = c.create_unicode_buffer(size.value)
        if not self.kernel.QueryFullProcessImageNameW(handle, 0, name, c.byref(size)):
            self.failed()
        return name.value

    def parent(self, handle, pid):
        class Basic(c.Structure):
            _fields_ = [("reserved", c.c_void_p), ("unused_peb", c.c_void_p),
                        ("reserved2", c.c_void_p * 2), ("pid", c.c_size_t), ("parent", c.c_size_t)]
        info, needed = Basic(), w.ULONG()
        require(c.sizeof(Basic) == 48, kind="argument")
        status = self.nt.NtQueryInformationProcess(handle, 0, c.byref(info), c.sizeof(info), c.byref(needed))
        if status < 0:
            raise ProofError("permission" if status & 0xFFFFFFFF == 0xC0000022 else "operation", status)
        require(info.pid == pid)
        return info.parent

    def descendant(self, browser, browser_pid, app_pid, app_start):
        # Only ancestry needed to decide whether this endpoint belongs to our
        # app. No names/command lines are queried until membership is proved.
        seen = {browser_pid}
        child_start = self.started(browser)
        if child_start < app_start or not self.alive(browser):
            return False
        parent = self.parent(browser, browser_pid)
        for _ in range(64):
            if parent == app_pid:
                return app_start <= child_start
            if not parent or parent in seen:
                return False
            seen.add(parent)
            with self.handle(parent) as handle:
                born = self.started(handle)
                if born > child_start or not self.alive(handle):
                    return False  # Reused parent PID cannot prove ancestry.
                child_start, parent = born, self.parent(handle, parent)
        return False

    def listener(self, port):
        class Row(c.Structure):
            _fields_ = [(name, w.DWORD) for name in ("state", "local", "port", "remote", "remote_port", "pid")]
        size = w.DWORD()
        status = self.ip.GetExtendedTcpTable(None, c.byref(size), False, socket.AF_INET, 3, 0)
        if status not in (0, 122):
            self.failed(status)
        for _ in range(3):  # Required Win32 buffer-size negotiation, not a probe retry.
            require(4 <= size.value <= 16 * 1024 * 1024, kind="resource")
            data = c.create_string_buffer(size.value)
            status = self.ip.GetExtendedTcpTable(data, c.byref(size), False, socket.AF_INET, 3, 0)
            if status == 122:
                continue
            if status:
                self.failed(status)
            count = w.DWORD.from_buffer(data).value
            require(4 + count * c.sizeof(Row) <= c.sizeof(data), kind="argument")
            owners = set()
            for index in range(count):
                row = Row.from_buffer(data, 4 + index * c.sizeof(Row))
                # Inspect owner PID only for this job's one loopback endpoint.
                if socket.ntohs(row.port & 0xFFFF) != port:
                    continue
                address = socket.inet_ntoa(struct.pack("<I", row.local))
                if address in ("127.0.0.1", "0.0.0.0") and row.state == 2:
                    owners.add(row.pid)
            require(len(owners) == 1, check=9)
            return owners.pop()
        raise ProofError("resource")

    def command_line(self, handle):
        # ProcessCommandLineInformation (60) returns an OS-owned metadata copy
        # into our local buffer. Do not fall back to reading a remote PEB/VM.
        class Unicode(c.Structure):
            _fields_ = [("length", w.USHORT), ("maximum", w.USHORT), ("buffer", c.c_void_p)]
        needed = w.ULONG()
        status = self.nt.NtQueryInformationProcess(handle, 60, None, 0, c.byref(needed))
        if status & 0xFFFFFFFF not in (0, 0xC0000004, 0xC0000023, 0x80000005):
            raise ProofError("type-unavailable", status)
        require(c.sizeof(Unicode) <= needed.value <= 1024 * 1024, kind="resource")
        data = c.create_string_buffer(needed.value)
        status = self.nt.NtQueryInformationProcess(handle, 60, data, needed.value, c.byref(needed))
        if status < 0:
            raise ProofError("permission" if status & 0xFFFFFFFF == 0xC0000022 else "operation", status)
        text = Unicode.from_buffer(data)
        base = c.addressof(data)
        require(text.length % 2 == 0 and text.buffer is not None
                and base <= text.buffer <= text.buffer + text.length <= base + c.sizeof(data), kind="argument")
        return c.wstring_at(text.buffer, text.length // 2)

    def profile(self, handle, expected):
        count = c.c_int()
        args = self.shell.CommandLineToArgvW(self.command_line(handle), c.byref(count))
        if not args:
            self.failed()
        try:
            require(0 < count.value <= 32768, kind="resource")
            values = [args[index] for index in range(count.value)]
        finally:
            self.kernel.LocalFree(c.cast(args, c.c_void_p))
        profiles = []
        for index, value in enumerate(values):
            if value.lower().startswith("--user-data-dir="):
                profiles.append(value.split("=", 1)[1])
            elif value.lower() == "--user-data-dir" and index + 1 < len(values):
                profiles.append(values[index + 1])
        if len(profiles) != 1:
            return False
        actual = os.path.normcase(os.path.realpath(profiles[0]))
        expected = os.path.normcase(str(expected))
        try:
            return os.path.commonpath([actual, expected]) == expected
        except ValueError:
            return False

    def display(self, pid):
        candidates = []

        @self.callback
        def inspect(hwnd, unused):
            owner = w.DWORD()
            # No other window's title, bounds or process metadata is read.
            if self.user.GetWindowThreadProcessId(hwnd, c.byref(owner)) and owner.value == pid and self.user.IsWindowVisible(hwnd):
                bounds = w.RECT()
                if self.user.GetClientRect(hwnd, c.byref(bounds)) and bounds.right > 0 and bounds.bottom > 0:
                    candidates.append((bounds.right * bounds.bottom, hwnd))
            return True

        if not self.user.EnumWindows(inspect, 0):
            self.failed()
        require(bool(candidates), check=5)
        hwnd = max(candidates, key=lambda item: item[0])[1]
        dc = self.user.GetDC(hwnd)
        require(bool(dc), check=5)
        try:
            rate = self.gdi.GetDeviceCaps(dc, 116)
            return rate if 1 < rate <= 1000 else None
        finally:
            self.user.ReleaseDC(hwnd, dc)


def proof(request):
    require(sys.platform == "win32" and c.sizeof(c.c_void_p) == 8, kind="argument")
    require(os.environ.get("GITHUB_ACTIONS") == "true" and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted", kind="argument")
    app_pid, port = request.get("appPid"), request.get("port")
    require(type(app_pid) is int and 0 < app_pid < 2**32 and type(port) is int and 0 < port < 65536, kind="argument")
    root = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    application = Path(request["application"]).resolve(strict=True)
    profile = Path(request["profile"]).resolve(strict=True)
    require(application.is_relative_to(root) and profile.is_relative_to(root)
            and application.name.lower() == "khor-gui.exe" and profile.name.startswith("private-webview-"), kind="argument")
    stage("display-type")  # Load/bind system APIs; never compile another program.
    api = Win32()
    stage("app-process")
    with api.handle(app_pid) as app:
        require(api.alive(app), check=1)
        require(application.samefile(api.image(app)), check=2)
        app_start = api.started(app)
        stage("listen-port")
        browser_pid = api.listener(port)
        with api.handle(browser_pid) as browser:
            stage("parent-chain")
            require(api.descendant(browser, browser_pid, app_pid, app_start), check=3)
            stage("browser-process")
            image = Path(api.image(browser)).name.lower()
            require(image == "msedgewebview2.exe", check=7)
            browser_start = api.started(browser)
            stage("profile")
            require(api.profile(browser, profile), check=4)
            stage("display-rate")
            rate = api.display(app_pid)
            stage("facts")
            require(api.listener(port) == browser_pid, check=9)
            require(api.alive(app) and api.alive(browser), check=1)
            return {"appAlive": True, "imageMatches": True, "descendsFromApp": True,
                    "profileMatches": True, "windowFound": True, "refreshHz": rate,
                    "appPid": app_pid, "browserPid": browser_pid, "browserName": image,
                    "appStart": str(app_start), "browserStart": str(browser_start)}


if __name__ == "__main__":
    try:
        stage("request")
        request = json.loads(os.environ.pop("KHOR_NATIVE_PROOF_REQUEST"))
        facts = proof(request)
        print(json.dumps({"ok": True, "facts": facts}), flush=True)
    except ProofError as error:
        print(json.dumps({"ok": False, "stage": STAGE, "kind": error.kind,
                          "hresult": error.status, "categoryCode": 0, "checkCode": error.check}), flush=True)
        sys.exit(31)
    except Exception as error:
        kind = "type-unavailable" if isinstance(error, AttributeError) else "argument" if isinstance(error, (TypeError, ValueError)) else "missing-value" if isinstance(error, KeyError) else "operation"
        print(json.dumps({"ok": False, "stage": STAGE, "kind": kind,
                          "hresult": 0, "categoryCode": 0, "checkCode": 0}), flush=True)
        sys.exit(31)
