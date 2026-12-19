"""Hermetic Codex app-server boundary. Uses only the caller's disposable HOME."""
import ctypes
import json
import os
from pathlib import Path
import sys
import time

home = Path(os.environ["HOME"])
codex = Path(os.environ["CODEX_HOME"])
if "--version" in sys.argv:
    print("codex-cli 0.178.0")
    raise SystemExit
if sys.argv[1:] != ["app-server"]:
    raise SystemExit("unexpected isolated Codex operation")
held = []
owned = set()
turn_number = 0
def take_writer(native):
    path = codex / "thread-writer-locks" / (native + ".lock")
    file = path.open("a+b")
    if os.name == "nt":
        import msvcrt
        from ctypes import wintypes
        class Overlapped(ctypes.Structure):
            _fields_ = [("Internal", ctypes.c_size_t), ("InternalHigh", ctypes.c_size_t),
                        ("Offset", wintypes.DWORD), ("OffsetHigh", wintypes.DWORD),
                        ("hEvent", wintypes.HANDLE)]
        overlap = Overlapped()
        lock = ctypes.WinDLL("kernel32", use_last_error=True).LockFileEx
        lock.argtypes = [wintypes.HANDLE, wintypes.DWORD, wintypes.DWORD,
                         wintypes.DWORD, wintypes.DWORD, ctypes.POINTER(Overlapped)]
        lock.restype = wintypes.BOOL
        if not lock(msvcrt.get_osfhandle(file.fileno()), 3, 0, 0xffffffff, 0xffffffff, ctypes.byref(overlap)):
            file.close()
            raise RuntimeError("isolated native writer already held")
        held.append((file, overlap))
    else:
        import fcntl
        fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
        held.append(file)

def send(request, result=None, error=None):
    print(json.dumps(dict(jsonrpc="2.0", id=request, **({"error":error} if error else {"result":result}))), flush=True)

for line in sys.stdin:
    message = json.loads(line)
    request, method, params = message.get("id"), message.get("method"), message.get("params", {})
    if request is None:
        continue
    native = params.get("threadId")
    # Test diagnostics are synthetic method/ID facts, never user history.
    with (home / "methods.jsonl").open("a") as log:
        log.write(json.dumps(dict(agent="isolated-codex", method=method, native=native)) + "\n")
    fault_path = home / "fault"
    fault = fault_path.read_text() if fault_path.exists() else ""
    if method == "initialize":
        send(request, {})
    elif method == "account/read":
        send(request, {"requiresOpenaiAuth":True, "account":{"type":"apiKey"}})
    elif method == "model/list":
        send(request, {"data":[], "nextCursor":None})
    elif method == "config/read":
        send(request, {"config":{}})
    elif method == "thread/resume":
        if not native or not list((codex / "sessions").rglob("*" + native + ".jsonl")):
            send(request, error={"code":-32602,"message":"isolated original thread missing"})
            continue
        if fault == "load-fail:" + native:
            send(request, error={"code":-32000,"message":"isolated original-session unavailable"})
            continue
        if fault == "load-disconnect:" + native:
            raise SystemExit(19)
        try:
            take_writer(native)
        except Exception:
            send(request, error={"code":-32000,"message":"isolated original writer conflict"})
            continue
        if fault == "load-hold:" + native:
            (home / "load-held").write_text("ready")
            deadline = time.monotonic() + 20
            while fault_path.exists() and fault_path.read_text() == fault:
                if time.monotonic() > deadline:
                    raise SystemExit("isolated load barrier timed out")
                time.sleep(.02)
        owned.add(native)
        original = next((codex / "sessions").rglob("*" + native + ".jsonl"))
        send(request, {"thread":{"id":native, "cwd":params.get("cwd"), "path":str(original.resolve())}, "model":"fixture", "approvalPolicy":"on-request",
                       "sandbox":{"type":"workspaceWrite"}})
    elif method == "turn/start" and os.environ.get("KHOR_FIXTURE_CHAT") == "1" and native in owned:
        # Only the installed reading matrix opts in. The native-lock owner is
        # the sole writer, while Khor journals real protocol notifications.
        text = "".join(item.get("text", "") for item in params.get("input", []) if item.get("type") == "text")
        turn_number += 1
        turn = "isolated-turn-" + str(turn_number)
        answer = "RC44 journal answer " + text
        path = next((codex / "sessions").rglob("*" + native + ".jsonl"))
        with path.open("a") as history:
            for kind, body in [("user_message", text), ("agent_message", answer)]:
                history.write(json.dumps({"type":"event_msg", "payload":{"type":kind, "message":body}}) + "\n")
        send(request, {"turn":{"id":turn}})
        def note(method, data):
            print(json.dumps({"jsonrpc":"2.0", "method":method, "params":data}), flush=True)
        note("turn/started", {"threadId":native, "turn":{"id":turn}})
        note("item/agentMessage/delta", {"threadId":native, "turnId":turn, "itemId":turn + "-answer", "delta":answer})
        note("turn/completed", {"threadId":native, "turn":{"id":turn, "status":"completed"}})
    else:
        send(request, error={"code":-32601,"message":"unexpected isolated operation: " + str(method)})
