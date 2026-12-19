"""Resize only the visible Khor window belonging to this hosted test instance."""
import ctypes
from ctypes import wintypes
import json
import os
from pathlib import Path
import sys


def resize(pid, program, width, height):
    user = ctypes.WinDLL("user32", use_last_error=True)
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)

    def bind(lib, name, *args, result=wintypes.BOOL):
        proc = getattr(lib, name)
        proc.argtypes = args
        proc.restype = result
        return proc

    win = wintypes.HWND
    dword = wintypes.DWORD
    handle = wintypes.HANDLE
    open_process = bind(kernel, "OpenProcess", dword, wintypes.BOOL, dword, result=handle)
    close = bind(kernel, "CloseHandle", handle)
    image = bind(kernel, "QueryFullProcessImageNameW", handle, dword,
                 wintypes.LPWSTR, ctypes.POINTER(dword))
    callback = ctypes.WINFUNCTYPE(wintypes.BOOL, win, wintypes.LPARAM)
    windows = bind(user, "EnumWindows", callback, wintypes.LPARAM)
    owner = bind(user, "GetWindowThreadProcessId", win, ctypes.POINTER(dword), result=dword)
    visible = bind(user, "IsWindowVisible", win)
    client = bind(user, "GetClientRect", win, ctypes.POINTER(wintypes.RECT))
    move = bind(user, "SetWindowPos", win, win, *([ctypes.c_int] * 4), wintypes.UINT)
    dpi = bind(user, "GetDpiForWindow", win, result=wintypes.UINT)
    bind(user, "SetProcessDpiAwarenessContext", handle)(-4)
    process = open_process(0x1000, False, pid)
    if not process:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        size = dword(32768)
        name = ctypes.create_unicode_buffer(size.value)
        if not image(process, 0, name, ctypes.byref(size)) or not program.samefile(name.value):
            raise RuntimeError("process is not the installed test app")
        candidates = []

        @callback
        def inspect(hwnd, unused):
            found = dword()
            bounds = wintypes.RECT()
            if (owner(hwnd, ctypes.byref(found)) and found.value == pid and visible(hwnd)
                    and client(hwnd, ctypes.byref(bounds)) and bounds.right and bounds.bottom):
                candidates.append((bounds.right * bounds.bottom, hwnd))
            return True

        if not windows(inspect, 0) or not candidates:
            raise RuntimeError("test app has no visible native window")
        hwnd = max(candidates)[1]
        scale = dpi(hwnd) / 96
        if not scale or not move(hwnd, None, 0, 0, round(width * scale),
                                 round(height * scale), 0x0004 | 0x0010):
            raise ctypes.WinError(ctypes.get_last_error())
        return {"outerWidth": width, "outerHeight": height, "scale": scale}
    finally:
        close(process)


if __name__ == "__main__":
    if (sys.platform != "win32" or os.environ.get("GITHUB_ACTIONS") != "true"
            or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted"):
        sys.exit("requires an isolated GitHub-hosted Windows runner")
    _, pid, exe, width, height = sys.argv
    app = Path(exe).resolve(strict=True)
    if not app.is_relative_to(Path(os.environ["RUNNER_TEMP"]).resolve()) or app.name != "khor-gui.exe":
        sys.exit("requires the private installed app")
    print(json.dumps(resize(int(pid), app, int(width), int(height))))
