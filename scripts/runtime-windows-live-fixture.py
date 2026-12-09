"""Observe real Windows MSI replacement and an explicitly controlled native restart.

Loaded only by the isolated canonical install checker on an official Windows runner.
No installer, product function, protocol reply, or product source is replaced.
"""
import base64
import ctypes
from ctypes import wintypes
import hashlib
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import socket
import subprocess
import sys
import time
import urllib.parse
import uuid


def digest(path):
    result = hashlib.sha256()
    with Path(path).open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            result.update(block)
    return result.hexdigest()


class Fixture:
    def __init__(self, checker):
        assert os.name == "nt" and os.environ.get("GITHUB_ACTIONS") == "true"
        self.config = json.loads(Path(__file__).with_name("runtime-windows-msi-live-upgrade.json").read_text())
        self.root = Path(os.environ["UPGRADE_PRIVATE"]) / "live"
        self.root.mkdir(mode=0o700)
        for name in ("home", "runtime", "tmp"):
            (self.root / name).mkdir(mode=0o700)
        self.home = self.root / "home"
        self.store = self.home / ".khor"
        self.report = Path(os.environ["REPORT_DIR"])
        self.env = dict(os.environ)
        for key in list(self.env):
            if key.endswith("_TOKEN") or key.endswith("_API_KEY") or key.startswith("KHOR_"):
                self.env.pop(key, None)
        self.shell = Path(os.environ["SystemRoot"]) / "System32/cmd.exe"
        assert self.shell.is_file()
        with socket.socket() as reserved:
            reserved.bind(("127.0.0.1", 0))
            self.port = reserved.getsockname()[1]
        self.env.update(HOME=str(self.home), USERPROFILE=str(self.home), KHOR_HOME=str(self.home),
                        KHOR_RUNTIME_DIR=str(self.root / "runtime"), TMP=str(self.root / "tmp"),
                        TEMP=str(self.root / "tmp"), TMPDIR=str(self.root / "tmp"),
                        KHOR_BIND_IP="127.0.0.1", KHOR_NAME="windows-msi-live-lab",
                        KHOR_NO_MDNS="1", KHOR_WEB_MODE="loopback", KHOR_WEB_PORT=str(self.port),
                        KHOR_SHELL=str(self.shell))
        headless = runpy.run_path(str(checker.parent / "check-headless-install.py"))
        self.Browser = headless["Browser"]
        self.wait_for = headless["wait_for"]
        self.kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        self.kernel.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
        self.kernel.OpenProcess.restype = wintypes.HANDLE
        self.kernel.CloseHandle.argtypes = [wintypes.HANDLE]
        self.kernel.CloseHandle.restype = wintypes.BOOL
        self.kernel.GetProcessTimes.argtypes = [wintypes.HANDLE] + [ctypes.c_void_p] * 4
        self.kernel.GetProcessTimes.restype = wintypes.BOOL
        self.kernel.GetExitCodeProcess.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD)]
        self.kernel.GetExitCodeProcess.restype = wintypes.BOOL
        self.kernel.QueryFullProcessImageNameW.argtypes = [wintypes.HANDLE, wintypes.DWORD,
                                                         wintypes.LPWSTR, ctypes.POINTER(wintypes.DWORD)]
        self.kernel.QueryFullProcessImageNameW.restype = wintypes.BOOL
        self.kernel.TerminateProcess.argtypes = [wintypes.HANDLE, wintypes.UINT]
        self.kernel.TerminateProcess.restype = wintypes.BOOL
        self.kernel.CreateToolhelp32Snapshot.argtypes = [wintypes.DWORD, wintypes.DWORD]
        self.kernel.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
        self.secrets = set()
        self.current_active = False
        self.owned = {}
        self.identity_handles = {}
        self.keepers = []
        self.logs = []
        self.sessions = []
        self.program = None
        self.client = None
        self.closed = False
        self.canary = None
        self.protected = {}
        parents = self.process_parents()
        ancestor = os.getpid()
        while ancestor and ancestor not in self.protected:
            try:
                row = self.identity(ancestor, physical=False)
            except OSError as error:
                row = dict(pid=ancestor, birth=None, imageUnavailable=error.winerror)
            self.protected[ancestor] = row
            ancestor = parents.get(ancestor, 0)
        self.result = dict(controlledNativeRestartDeclared=True, automaticNativeHandoverQualified=False,
                           automaticRollbackQualified=False, formalSignedCandidateQualified=False,
                           actualInstalledFileOpenBusyQualified=False, wholeGoalComplete=False,
                           events=[], source=self.config["source"], noProductSourceModified=True)
        self.record("fixture_prepared", privateRoot=str(self.root), port=self.port,
                    helperSHA256=digest(__file__), defaultThreadStacks=True,
                    protectedRunnerAncestors=list(self.protected.values()))
        self.start_console_canary()

    def start_console_canary(self):
        self.canary_nonce = uuid.uuid4().hex
        self.canary_heartbeat = self.report / "console-canary-heartbeat.jsonl"
        self.canary_stop = self.root / "console-canary.stop"
        script = self.root / "console-canary.py"
        script.write_text("import json,os,time\nfrom pathlib import Path\n"
            + "stop=Path(" + repr(str(self.canary_stop)) + ")\n"
            + "with Path(" + repr(str(self.canary_heartbeat)) + ").open('a',encoding='utf-8') as out:\n"
            + " while not stop.exists():\n"
            + "  out.write(json.dumps(dict(pid=os.getpid(),nonce=" + repr(self.canary_nonce)
            + ",timestamp=time.time()))+'\\n');out.flush();time.sleep(1)\n", encoding="utf-8")
        self.canary = subprocess.Popen([sys.executable, "-B", "-S", str(script)],
            cwd=self.home, env=self.env, stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            self.canary_identity = self.identity(self.canary.pid, physical=False)
            assert self.canary_identity is not None
            self.wait_for(lambda: True if self.canary_heartbeat.exists() and
                          self.canary_heartbeat.read_text().endswith("\n") else None,
                          "same-console canary", 10)
            processes = (wintypes.DWORD * 4096)()
            self.kernel.GetConsoleProcessList.argtypes = [ctypes.POINTER(wintypes.DWORD), wintypes.DWORD]
            self.kernel.GetConsoleProcessList.restype = wintypes.DWORD
            count = self.kernel.GetConsoleProcessList(processes, len(processes))
            assert 0 < count <= len(processes)
            attached = set(processes[:count])
            assert {os.getpid(), self.canary.pid} <= attached
            assert not attached.intersection(set(self.protected) - {os.getpid()}), "Runner console shared"
            self.protected[self.canary.pid] = self.canary_identity
            self.record("independent_console_canary_started", identity=self.canary_identity,
                        sameConsoleProcessIds=sorted(attached), runnerConsoleNotShared=True,
                        defaultSignalBehaviorPreserved=True)
        except BaseException:
            if self.canary.poll() is None:
                self.canary.terminate()
            self.canary.wait(timeout=10)
            self.canary = None
            raise

    def canary_state(self):
        assert self.canary is not None
        identity = self.identity(self.canary.pid, physical=False)
        lines = self.canary_heartbeat.read_text().splitlines()
        heartbeat = next(json.loads(line) for line in reversed(lines) if line.endswith("}"))
        age = time.time() - heartbeat["timestamp"]
        alive = (self.canary.poll() is None and identity == self.canary_identity
                 and heartbeat["pid"] == self.canary.pid and heartbeat["nonce"] == self.canary_nonce
                 and 0 <= age <= 15)
        return dict(pid=self.canary.pid, birth=self.canary_identity["birth"],
                    exit=self.canary.poll(), heartbeatAgeSeconds=age, alive=alive)

    def retire_console_canary(self):
        if self.canary is None:
            return
        passed = False
        try:
            self.record("console_canary_survived_product_cleanup")
            passed = True
        finally:
            self.canary_stop.write_text("stop\n", encoding="utf-8")
            try:
                self.canary.wait(timeout=5)
            except subprocess.TimeoutExpired:
                assert self.identity(self.canary.pid, physical=False) == self.canary_identity
                self.canary.terminate()
                self.canary.wait(timeout=10)
                passed = False
            exit_code = self.canary.returncode
            self.canary = None
        assert passed and exit_code == 0, "Same-console canary failed"
        self.result.update(consoleCanarySurvivedAllProductCleanup=True,
                           runnerAncestorsNeverAdoptedOrStopped=True)

    def record(self, event, **values):
        if self.canary is not None:
            values["consoleCanary"] = self.canary_state()
        self.result["events"].append(dict(event=event, monotonic=time.monotonic(), **values))
        (self.report / "live-transition.json").write_text(json.dumps(self.result, indent=2) + "\n", encoding="utf-8")
        print("WINDOWS_LIVE_PHASE " + event, flush=True)
        if "consoleCanary" in values:
            assert values["consoleCanary"]["alive"], "Same-console canary lost"

    def identity(self, pid, *, physical=True):
        handle = self.kernel.OpenProcess(0x1000, False, int(pid))
        if not handle:
            error = ctypes.get_last_error()
            if error == 87:
                return None
            raise ctypes.WinError(error)
        try:
            exit_code = wintypes.DWORD()
            assert self.kernel.GetExitCodeProcess(handle, ctypes.byref(exit_code))
            if exit_code.value != 259:
                return None
            times = [ctypes.c_uint64() for _ in range(4)]
            assert self.kernel.GetProcessTimes(handle, *(ctypes.byref(value) for value in times))
            size = wintypes.DWORD(32768)
            image = ctypes.create_unicode_buffer(size.value)
            assert self.kernel.QueryFullProcessImageNameW(handle, 0, image, ctypes.byref(size))
            row = dict(pid=int(pid), birth=times[0].value, image=image.value)
            if physical:
                row.update(bytes=Path(image.value).stat().st_size, sha256=digest(image.value))
            return row
        finally:
            assert self.kernel.CloseHandle(handle)

    def adopt(self, row):
        assert row is not None
        assert row["pid"] not in self.protected, "Refusing runner ancestor or console canary adoption"
        assert row["pid"] not in self.owned or self.owned[row["pid"]]["birth"] == row["birth"], "Owned PID reused"
        if row["pid"] not in self.identity_handles:
            # A query handle keeps the process object and its PID reserved until
            # cleanup. Retain the original birth checks rather than adopting a
            # later process that happened to receive an old numeric PID.
            handle = self.kernel.OpenProcess(0x1000, False, row["pid"])
            assert handle
            retained = False
            try:
                times = [ctypes.c_uint64() for _ in range(4)]
                assert self.kernel.GetProcessTimes(handle, *(ctypes.byref(value) for value in times))
                assert times[0].value == row["birth"], "Owned process changed before identity pin"
                self.identity_handles[row["pid"]] = (handle, row["birth"])
                retained = True
            finally:
                if not retained:
                    assert self.kernel.CloseHandle(handle)
        assert self.identity_handles[row["pid"]][1] == row["birth"]
        self.owned[row["pid"]] = row
        return row

    def release_identity_handles(self):
        released = []
        errors = []
        for pid, (handle, birth) in list(self.identity_handles.items()):
            try:
                times = [ctypes.c_uint64() for _ in range(4)]
                assert self.kernel.GetProcessTimes(handle, *(ctypes.byref(value) for value in times))
                assert times[0].value == birth
            except BaseException as error:
                errors.append(repr(error))
            finally:
                if self.kernel.CloseHandle(handle):
                    del self.identity_handles[pid]
                    released.append(dict(pid=pid, birth=birth))
                else:
                    errors.append("CloseHandle(owned identity) failed")
        self.record("owned_process_identity_handles_released", identities=released,
                    remainingHandles=len(self.identity_handles), errors=errors,
                    noProductProcessStartedStoppedOrPidGuardRelaxed=True)
        assert not errors and not self.identity_handles, "Owned identity handle cleanup failed"

    def same(self, original, *, physical=True):
        actual = self.identity(original["pid"], physical=physical)
        assert actual is not None and actual["birth"] == original["birth"], "Original process identity lost"
        if physical:
            assert actual == original, "Original process image changed"
        return actual

    def stop(self, row):
        assert row["pid"] not in self.protected, "Refusing runner ancestor or console canary termination"
        actual = self.identity(row["pid"], physical=False)
        if actual is None:
            return
        assert self.owned[row["pid"]]["birth"] == row["birth"] == actual["birth"], "Refusing reused PID"
        handle = self.kernel.OpenProcess(0x1001, False, row["pid"])
        assert handle
        try:
            times = [ctypes.c_uint64() for _ in range(4)]
            assert self.kernel.GetProcessTimes(handle, *(ctypes.byref(value) for value in times))
            assert times[0].value == row["birth"], "Refusing reused PID before termination"
            assert self.kernel.TerminateProcess(handle, 1)
        finally:
            assert self.kernel.CloseHandle(handle)
        self.wait_for(lambda: True if self.identity(row["pid"], physical=False) is None else None,
                      "owned Windows process exit", 15)

    def cli(self, *args):
        self.record("fixture_cli_started", verb=args[0])
        value = subprocess.run([str(self.program), *args], cwd=self.home, env=self.env,
                               stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=45)
        # Entry links and diagnostic secrets remain private; do not put CLI output in failures.
        if value.returncode:
            stdout, stderr = value.stdout, value.stderr
            for secret in self.secrets:
                stdout, stderr = stdout.replace(secret, "<private>"), stderr.replace(secret, "<private>")
            self.record("fixture_cli_failed", verb=args[0], exit=value.returncode,
                        stdout=stdout, stderr=stderr)
        self.record("fixture_cli_finished", verb=args[0], exit=value.returncode)
        assert value.returncode == 0, dict(command=args[0], exit=value.returncode)
        return value.stdout.strip()

    def launch(self, label):
        log = (self.root / ("live-" + label + "-resident.private.log")).open("wb")
        self.logs.append(log)
        startup = subprocess.STARTUPINFO()
        startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        startup.wShowWindow = subprocess.SW_HIDE
        keeper = subprocess.Popen([str(self.program), "serve"], cwd=self.home, env=self.env,
                                  stdin=subprocess.DEVNULL, stdout=log, stderr=log,
                                  creationflags=subprocess.CREATE_NEW_CONSOLE, startupinfo=startup)
        row = self.adopt(self.identity(keeper.pid, physical=False))
        self.keepers.append((keeper, row))
        self.record("keeper_started", label=label, identity=row)
        return keeper

    def resident(self, expected, *, dedicated):
        permission_began = None
        def ready():
            nonlocal permission_began
            try:
                try:
                    raw = (self.store / "endpoint.json").read_text()
                except PermissionError as error:
                    now = time.monotonic()
                    if permission_began is None:
                        permission_began = now
                    elapsed = now - permission_began
                    retry = getattr(error, "winerror", None) in [5, 32, 33] and elapsed < 2
                    self.record("resident_endpoint_read_permission_observed",
                        winerror=getattr(error, "winerror", None), errno=error.errno,
                        elapsedSeconds=elapsed, retryWithinOriginalResidentBudget=retry,
                        maximumContinuousPermissionRetrySeconds=2)
                    if not retry:
                        raise
                    return None
                permission_began = None
                endpoint = json.loads(raw)
                if endpoint.get("ipc_cookie"):
                    self.secrets.add(endpoint["ipc_cookie"])
                row = self.identity(endpoint["pid"])
                if row is None:
                    return None
                path = Path(row["image"]).resolve()
                assert self.root.resolve() in path.parents, "Resident outside this fixture"
                assert row["sha256"] in self.config["permittedResidentSHA256"], "Unknown resident image"
                self.adopt(row)
                if row["sha256"] != expected:
                    return None
                socket.create_connection(("127.0.0.1", endpoint["ipc_port"]), timeout=0.25).close()
                socket.create_connection(("127.0.0.1", self.port), timeout=0.25).close()
                if dedicated:
                    assert path.name.lower() == "khor-server.exe"
                if self.config.get("observeResidentRoles", False):
                    roles = runpy.run_path(str(Path(__file__).with_name("windows-resident-roles.py")))
                    roles["observe"](self, row)
                return row
            except (FileNotFoundError, KeyError, ValueError, ConnectionError, TimeoutError):
                return None
        return self.wait_for(ready, "frozen native resident", 85)

    def browser(self):
        parts = self.cli("web").split()
        link = next(value for value in parts if value.startswith("http://") and "?k=" in value)
        url = urllib.parse.urlsplit(link)
        assert url.hostname == "127.0.0.1" and url.port == self.port
        key = urllib.parse.parse_qs(url.query)["k"][0]
        self.secrets.add(key)
        return self.Browser("http://" + url.netloc, key)

    def process_parents(self):
        class Entry(ctypes.Structure):
            _fields_ = [("dwSize", wintypes.DWORD), ("cntUsage", wintypes.DWORD),
                        ("pid", wintypes.DWORD), ("heap", ctypes.c_size_t),
                        ("module", wintypes.DWORD), ("threads", wintypes.DWORD),
                        ("parent", wintypes.DWORD), ("priority", wintypes.LONG),
                        ("flags", wintypes.DWORD), ("exe", wintypes.WCHAR * 260)]
        first, following = self.kernel.Process32FirstW, self.kernel.Process32NextW
        for function in (first, following):
            function.argtypes = [wintypes.HANDLE, ctypes.POINTER(Entry)]
            function.restype = wintypes.BOOL
        snapshot = self.kernel.CreateToolhelp32Snapshot(2, 0)
        assert snapshot and snapshot != ctypes.c_void_p(-1).value
        try:
            entry = Entry()
            entry.dwSize = ctypes.sizeof(entry)
            parents = {}
            ok = first(snapshot, ctypes.byref(entry))
            while ok:
                parents[int(entry.pid)] = int(entry.parent)
                ok = following(snapshot, ctypes.byref(entry))
            assert ctypes.get_last_error() == 18
            return parents
        finally:
            assert self.kernel.CloseHandle(snapshot)

    def agent_child(self, host):
        parents = self.process_parents()
        descendants = {host["pid"]}
        while True:
            expanded = descendants | {pid for pid, parent in parents.items() if parent in descendants}
            if expanded == descendants:
                break
            descendants = expanded
        stub = Path(os.environ["MSI_LIVE_STUB"]).resolve()
        agents = []
        for pid in descendants - {host["pid"]}:
            row = self.identity(pid)
            if row is not None and Path(row["image"]).resolve() == stub:
                assert row["sha256"] == self.config["members"][2]["sha256"]
                agents.append(row)
        assert len(agents) == 1, "One real pinned ACP agent below the owned host required"
        self.same(host)
        return agents[0]

    def host_info(self, session):
        record = json.loads((self.store / "sessions" / session.replace("/", "-") / "host.json").read_text())
        if record.get("cookie"):
            self.secrets.add(record["cookie"])
        host = self.identity(record["host_pid"])
        assert host
        # ACP records intentionally use the host PID for close ordering. Resolve
        # the actual pinned provider in the owned descendant tree separately.
        child = self.agent_child(host) if session.startswith("tui/") else self.identity(record["child_pid"])
        assert host and child
        assert host["pid"] != child["pid"]
        assert self.root.resolve() in Path(host["image"]).resolve().parents, "Foreign session host"
        assert host["sha256"] in self.config["permittedHostSHA256"], "Unknown session host"
        return [self.adopt(host), self.adopt(child)]

    def generation(self, session):
        return json.loads(self.cli("terminal", "read", session))["output"]["generation"]

    def echo(self, client, view, label):
        before = client.api("term_stream", since=0, **view)["seq"]
        token = label + uuid.uuid4().hex
        expected = ("WINDOWS_LIVE_" + token).encode()
        # The expected joined string is absent from the typed command itself.
        client.api("term_key", keys="for %v in (" + token + ") do @echo WINDOWS_LIVE_%v\r", **view)
        def echoed():
            frame = client.api("term_stream", since=before, **view)
            assert not frame["gone"]
            return True if expected in base64.b64decode(frame["bytes"]) else None
        self.wait_for(echoed, "real cmd.exe execution", 25)

    def tick(self, client, view, minimum):
        def observed():
            frame = client.api("term_stream", since=0, **view)
            assert not frame["gone"]
            values = re.findall(rb"WINDOWS_TICK:(\d+)", base64.b64decode(frame["bytes"]))
            latest = max((int(value) for value in values), default=-1)
            return latest if latest > minimum else None
        return self.wait_for(observed, "original PTY background producer", 25)

    def chat(self, client, session):
        view = {"id": session, "lease": client.api("attachment_begin", id=session, kind="chat")}
        opened = client.api("chat_open", **view)
        assert isinstance(opened, bool)
        state = client.api("chat_poll", since=0, **view)
        assert state["gone"] is False
        self.record("chat_view_ready", session=session, created=opened, gone=state["gone"])
        return view

    def wait_frame(self, client, view, cursor, kind, after=None):
        def poll():
            nonlocal cursor
            frame = client.api("chat_poll", since=cursor, **view)
            assert not frame["gone"]
            cursor = frame["next"]
            for entry in frame["frames"]:
                if entry["kind"] == kind and (after is None or after(entry)):
                    return entry, cursor
            return None
        return self.wait_for(poll, "ACP " + kind, 25)

    def pending(self, client, view, label):
        cursor = client.api("chat_poll", since=0, **view)["next"]
        client.api("chat_say", text="Windows MSI selection " + label,
                   token="release-turn-" + label + "-1234", **view)
        frame, _ = self.wait_frame(client, view, cursor, "elicit")
        return frame["ask"]

    def finish(self, client, view, ask):
        frame, cursor = self.wait_frame(client, view, 0, "elicit", lambda item: item["ask"] == ask)
        # Reattachment may replay the pending notification; send the answer once.
        client.api("chat_respond", ask=frame["ask"], response={"action": "accept", "content": {"count": 2}},
                   **view)
        turn, _ = self.wait_frame(client, view, cursor, "turn")
        assert turn["stop"] == "EndTurn"
        frames = client.api("chat_poll", since=cursor, **view)["frames"]
        answers = [row for row in frames if row["kind"] == "elicit_answered" and row["ask"] == ask]
        turns = [row for row in frames if row["kind"] == "turn" and row["stop"] == "EndTurn"]
        assert len(answers) == len(turns) == 1, "One physical answer and completed turn required"
        return dict(ask=ask, responseRequests=1, hostAnswerEvents=len(answers), completedTurns=len(turns))

    def open_pair(self, label):
        terminal = self.client.api("open_shell", machine="", cwd=str(self.home), command="",
                                   title="Windows MSI " + label, token="msi-live-shell-" + label)
        self.sessions.append(terminal)
        with self.client.attach(terminal) as view:
            self.echo(self.client, view, label)
        stub = Path(os.environ["MSI_LIVE_STUB"])
        assert digest(stub) == self.config["members"][2]["sha256"]
        dialog = self.cli("open", "-d", "--gui", "--title", "Windows MSI ACP " + label, "--",
                          stub.as_posix(), "--extended", "--unique-session")
        self.sessions.append(dialog)
        pair = dict(terminal=terminal, dialog=dialog, terminalHost=self.host_info(terminal),
                    dialogHost=self.host_info(dialog), generation=self.generation(terminal))
        return pair

    def continuity(self):
        for key in ("terminalHost", "dialogHost"):
            assert self.host_info(self.original[key[:-4].lower()]) == self.original[key]
        assert self.generation(self.original["terminal"]) == self.original["generation"]
        self.same(self.producer)

    def before_upgrade(self, folder, metadata):
        assert self.program is None
        self.program = folder / "khor.exe"
        assert digest(self.program) == self.config["oldCliSHA256"]
        assert metadata["cli"]["build"]["source"] == self.config["baselineSource"]
        shutil.copyfile(self.program, self.root / "cleanup-old-cli.exe")
        assert self.cli("root") == str(self.home)
        self.store.mkdir(mode=0o700, exist_ok=True)
        (self.store / "relays.json").write_text('{"relays":[],"only_mine":true}\n', encoding="utf-8")
        self.launch("previous")
        self.old_node = self.resident(self.config["oldCliSHA256"], dedicated=False)
        self.client = self.browser()
        self.original = self.open_pair("previous")
        nonce = uuid.uuid4().hex
        producer = self.root / "tick-producer.py"
        pid_file = self.root / "tick-producer.json"
        producer.write_text("import json,os,time\nfrom pathlib import Path\n"
                            + "Path(" + repr(str(pid_file)) + ").write_text(json.dumps(dict(pid=os.getpid(),nonce="
                            + repr(nonce) + ")))\n"
                            + "for i in range(1200):\n print('WINDOWS_TICK:'+str(i),flush=True)\n time.sleep(1)\n",
                            encoding="utf-8")
        with self.client.attach(self.original["terminal"]) as view:
            self.client.api("term_key", keys='start "" /b "' + sys.executable + '" -B -S "' + str(producer) + '"\r',
                            **view)
            tick = self.tick(self.client, view, -1)
        self.wait_for(lambda: True if pid_file.exists() else None, "owned producer PID", 10)
        pid_info = json.loads(pid_file.read_text())
        assert pid_info["nonce"] == nonce
        self.producer = self.adopt(self.identity(pid_info["pid"]))
        assert Path(self.producer["image"]).resolve() == Path(sys.executable).resolve()
        chat = self.chat(self.client, self.original["dialog"])
        self.ask = self.pending(self.client, chat, "before-msi")
        self.initial_tick = tick
        self.record("previous_live_ready", resident=self.old_node, pair=self.original,
                    producer=self.producer, pendingAsk=self.ask, latestTick=tick)

    def after_upgrade(self, folder, metadata):
        assert metadata["cli"]["build"]["source"] == self.config["packageBuildSource"]
        assert self.program == folder / "khor.exe" and digest(self.program) == self.config["currentCliSHA256"]
        # Observe the installation boundary before any controlled intervention.
        for key in ("terminalHost", "dialogHost"):
            for row in self.original[key]:
                self.same(row)
        self.same(self.producer)
        keeper_states = [self.identity(row["pid"], physical=False) for _, row in self.keepers]
        self.record("msi_replaced_files_original_work_alive", keeperStates=keeper_states,
                    oldNodeState=self.identity(self.old_node["pid"], physical=False),
                    originalHostsAndChildrenAlive=True, originalProducerAlive=True)
        # Windows MSI activation is external. This declared test replaces the
        # legacy supervisor, which cannot select a dedicated node-server role.
        for _, row in self.keepers:
            self.stop(row)
        time.sleep(2)
        for row in list(self.owned.values()):
            if row["pid"] == self.old_node["pid"]:
                self.stop(row)
        # A legacy watcher may have switched before it was stopped. Adopt only
        # this private endpoint with one of the pinned original product hashes.
        try:
            endpoint = json.loads((self.store / "endpoint.json").read_text())
            row = self.identity(endpoint["pid"])
            if row is not None:
                assert self.root.resolve() in Path(row["image"]).resolve().parents
                assert row["sha256"] in self.config["permittedResidentSHA256"]
                self.stop(self.adopt(row))
        except FileNotFoundError:
            pass
        self.record("legacy_supervisor_and_node_controlled_stop", activeSessionHostsNotStopped=True)
        self.launch("current")
        current = self.resident(self.config["currentServerSHA256"], dedicated=True)
        self.current_active = True
        self.client = self.browser()
        self.continuity()
        with self.client.attach(self.original["terminal"]) as view:
            self.echo(self.client, view, "AfterMSI")
            tick = self.tick(self.client, view, self.initial_tick)
        response = self.finish(self.client, self.chat(self.client, self.original["dialog"]), self.ask)
        self.record("current_dedicated_node_rejoined_original_work", resident=current,
                    pair=self.original, latestTick=tick, answer=response,
                    originalHostChildPidBirthImageAndGenerationPreserved=True)
        fresh = self.open_pair("current")
        for key in ("terminalHost", "dialogHost"):
            assert fresh[key][0]["sha256"] == self.config["currentHostSHA256"]
            assert Path(fresh[key][0]["image"]).name.lower() == "khor-session-host.exe"
        view = self.chat(self.client, fresh["dialog"])
        fresh_response = self.finish(self.client, view, self.pending(self.client, view, "fresh-current"))
        self.record("fresh_current_role_sessions_interactive", pair=fresh, answer=fresh_response)
        self.result.update(msiBoundaryOriginalWorkAlive=True, controlledNativeRestartRejoinedOriginalWork=True,
                           originalPtyProducerAndPendingAcpPassed=True, freshCurrentRoleSessionsPassed=True)
        tick = self.automatic_current_node_crash_recovery(current, fresh, tick)
        self.native_downgrade_and_restore(folder, fresh, tick)
        self.stage_activation_diagnostic_inputs(folder)
        self.close()

    def stage_activation_diagnostic_inputs(self, folder):
        target = Path(os.environ["UPGRADE_PRIVATE"]) / "activation-inputs"
        target.mkdir(mode=0o700)
        files = {}
        for path in sorted(folder.rglob("*")):
            assert not path.is_symlink(), "Private install bundle must not contain links"
            if path.is_file():
                files[path.relative_to(folder).as_posix()] = dict(bytes=path.stat().st_size, sha256=digest(path))
        total = sum(row["bytes"] for row in files.values())
        assert shutil.disk_usage(target).free >= 2 * total + 2 * 1024**3
        shutil.copytree(folder, target / "current")
        for name, expected in files.items():
            path = target / "current" / name
            assert path.stat().st_size == expected["bytes"] and digest(path) == expected["sha256"]
        for name, key in [("khor.exe", "currentCliSHA256"), ("khor-server.exe", "currentServerSHA256"),
                          ("khor-session-host.exe", "currentHostSHA256")]:
            assert files[name]["sha256"] == self.config[key]
        old = target / "previous-cli.exe"
        shutil.copyfile(self.root / "cleanup-old-cli.exe", old)
        assert digest(old) == self.config["oldCliSHA256"]
        manifest = dict(files=files, previousCliSHA256=digest(old), source=self.config["packageBuildSource"],
                        noProductRebuildOrModification=True, diagnosticNotYetRun=True)
        (target / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        self.record("actual_frozen_installed_bundle_copied_for_separate_selection_diagnostic",
                    files=files, previousCliSHA256=digest(old), diagnosticNotYetRun=True)

    def pair_continuity(self, pair):
        for key in ("terminalHost", "dialogHost"):
            session = pair["terminal" if key == "terminalHost" else "dialog"]
            assert self.host_info(session) == pair[key], "Host or real child changed across native install"
        assert self.generation(pair["terminal"]) == pair["generation"], "PTY generation changed"
        self.same(self.producer)

    def automatic_current_node_crash_recovery(self, resident, fresh, previous_tick):
        keeper = self.same(self.keepers[-1][1], physical=False)
        old_view = self.chat(self.client, self.original["dialog"])
        new_view = self.chat(self.client, fresh["dialog"])
        old_ask = self.pending(self.client, old_view, "old-host-before-node-crash")
        new_ask = self.pending(self.client, new_view, "new-host-before-node-crash")
        self.record("automatic_node_crash_pending_work_ready", resident=resident, keeper=keeper,
                    originalPair=self.original, currentPair=fresh, oldAsk=old_ask, newAsk=new_ask)
        # Exact owned PID/FILETIME only; neither the keeper nor any host is stopped.
        self.stop(resident)
        self.record("owned_current_node_terminated_for_real_crash", resident=resident, keeper=keeper)
        # This only reads the endpoint and probes readiness. It does not launch a process.
        replacement = self.resident(self.config["currentServerSHA256"], dedicated=True)
        assert (replacement["pid"], replacement["birth"]) != (resident["pid"], resident["birth"])
        same_keeper = self.same(keeper, physical=False)
        self.client = self.browser()
        for pair in [self.original, fresh]:
            self.pair_continuity(pair)
            with self.client.attach(pair["terminal"]) as view:
                self.echo(self.client, view, "AfterAutomaticWindowsNodeRestart")
        with self.client.attach(self.original["terminal"]) as view:
            tick = self.tick(self.client, view, previous_tick)
        old_answer = self.finish(self.client, self.chat(self.client, self.original["dialog"]), old_ask)
        new_answer = self.finish(self.client, self.chat(self.client, fresh["dialog"]), new_ask)
        self.record("automatic_current_node_rejoined_both_host_generations", beforeNode=resident,
                    afterNode=replacement, keeperBefore=keeper, keeperAfter=same_keeper,
                    originalPair=self.original, currentPair=fresh, latestTick=tick,
                    oldAnswer=old_answer, newAnswer=new_answer,
                    noTestLaunchOrMsiDuringCrashRecovery=True)
        self.result.update(automaticCurrentNodeCrashRecoveryPassed=True,
                           sameKeeperAcrossOwnedNodeCrash=True,
                           bothHostGenerationsAndOnceOnlyApprovalsAcrossCrashPassed=True)
        return tick

    def native_transaction(self, action, package, label, destination=None):
        package = Path(package).resolve()
        private = Path(os.environ["UPGRADE_PRIVATE"]).resolve()
        assert private in package.parents, "Only the frozen private MSI may run"
        expected = (self.config["baselineAssets"][0] if package.parent.name == "baseline"
                    else self.config["members"][0])
        assert package.stat().st_size == expected["bytes"] and digest(package) == expected["sha256"]
        self.record("native_msi_transaction_started", label=label, action=action,
                    packageSHA256=expected["sha256"], destination=str(destination) if destination else None)
        # This is the unchanged original checker function, not a replacement MSI driver.
        value = self.native_invoke_msi(action, package, destination)
        self.record("native_msi_transaction_finished", label=label, argv=value.args,
                    exit=value.returncode, packageSHA256=expected["sha256"])
        assert value.returncode in (0, 3010), "Original native MSI transaction failed"

    def native_programs(self, folder, source, label, *, dedicated):
        value = self.native_same_programs(folder, source, require_server=dedicated)
        expected = self.config["currentCliSHA256"] if dedicated else self.config["oldCliSHA256"]
        assert digest(folder / "khor.exe") == expected
        self.record("native_installed_source_checked", label=label, source=source, actual=value,
                    directory=str(folder), cliSHA256=expected,
                    serverSHA256=digest(folder / "khor-server.exe") if dedicated else None,
                    hostSHA256=digest(folder / "khor-session-host.exe") if dedicated else None)
        if dedicated:
            assert digest(folder / "khor-server.exe") == self.config["currentServerSHA256"]
            assert digest(folder / "khor-session-host.exe") == self.config["currentHostSHA256"]

    def controlled_restart_for_installed_version(self, label, expected, *, dedicated):
        # Installation-boundary observations run before this explicit intervention.
        for _, row in self.keepers:
            self.stop(row)
        try:
            endpoint = json.loads((self.store / "endpoint.json").read_text())
            row = self.identity(endpoint["pid"])
            if row is not None:
                assert self.root.resolve() in Path(row["image"]).resolve().parents
                assert row["sha256"] in self.config["permittedResidentSHA256"]
                self.stop(self.adopt(row))
        except FileNotFoundError:
            pass
        self.record("native_generation_controlled_stop", label=label, sessionHostsNotStopped=True)
        self.launch(label)
        resident = self.resident(expected, dedicated=dedicated)
        self.current_active = dedicated
        self.client = self.browser()
        return resident

    def native_downgrade_and_restore(self, folder, fresh, previous_tick):
        private = Path(os.environ["UPGRADE_PRIVATE"]).resolve()
        candidate = private / "candidate" / self.config["members"][0]["name"]
        baseline = private / "baseline" / self.config["baselineAssets"][0]["name"]
        original_view = self.chat(self.client, self.original["dialog"])
        current_view = self.chat(self.client, fresh["dialog"])
        original_ask = self.pending(self.client, original_view, "before-native-downgrade")
        current_ask = self.pending(self.client, current_view, "current-host-before-downgrade")
        self.record("native_downgrade_pending_work_ready", originalPair=self.original,
                    currentPair=fresh, originalAsk=original_ask, currentAsk=current_ask)
        self.current_active = False
        self.native_transaction("/x", candidate, "remove-current-for-native-downgrade")
        self.native_transaction("/i", baseline, "install-official-previous-for-native-downgrade", folder)
        # The real OS package owner has replaced the installation before any stop/start.
        for pair in [self.original, fresh]:
            for key in ("terminalHost", "dialogHost"):
                for row in pair[key]:
                    self.same(row)
        self.same(self.producer)
        self.record("native_downgrade_boundary_all_original_and_current_hosts_alive",
                    originalPair=self.original, currentPair=fresh)
        self.native_programs(folder, self.config["baselineSource"], "downgraded-official", dedicated=False)
        old = self.controlled_restart_for_installed_version("downgraded-official",
                    self.config["oldCliSHA256"], dedicated=False)
        self.continuity()
        self.pair_continuity(fresh)
        with self.client.attach(self.original["terminal"]) as view:
            self.echo(self.client, view, "AfterNativeDowngrade")
            down_tick = self.tick(self.client, view, previous_tick)
        with self.client.attach(fresh["terminal"]) as view:
            self.echo(self.client, view, "NewHostUnderPreviousNode")
        original_answer = self.finish(self.client, self.chat(self.client, self.original["dialog"]), original_ask)
        current_answer = self.finish(self.client, self.chat(self.client, fresh["dialog"]), current_ask)
        rollback_fresh = self.open_pair("fresh-previous-after-downgrade")
        for key in ("terminalHost", "dialogHost"):
            assert rollback_fresh[key][0]["sha256"] == self.config["oldCliSHA256"]
        view = self.chat(self.client, rollback_fresh["dialog"])
        self.finish(self.client, view, self.pending(self.client, view, "fresh-previous-interactive"))
        self.pair_continuity(fresh)
        self.record("native_previous_node_rejoined_both_host_generations", resident=old,
                    originalPair=self.original, currentPair=fresh, previousFreshPair=rollback_fresh,
                    originalAnswer=original_answer, currentHostAnswer=current_answer, latestTick=down_tick)
        return_view = self.chat(self.client, rollback_fresh["dialog"])
        return_ask = self.pending(self.client, return_view, "previous-host-before-current-restoration")
        self.native_transaction("/i", candidate, "restore-current-after-native-downgrade")
        for pair in [self.original, fresh, rollback_fresh]:
            for key in ("terminalHost", "dialogHost"):
                for row in pair[key]:
                    self.same(row)
        self.same(self.producer)
        self.record("native_current_restoration_boundary_all_three_host_pairs_alive")
        self.native_programs(folder, self.config["packageBuildSource"], "restored-current", dedicated=True)
        current = self.controlled_restart_for_installed_version("restored-current",
                    self.config["currentServerSHA256"], dedicated=True)
        for pair in [self.original, fresh, rollback_fresh]:
            self.pair_continuity(pair)
            with self.client.attach(pair["terminal"]) as view:
                self.echo(self.client, view, "AllGenerationsAfterRestoration")
        with self.client.attach(self.original["terminal"]) as view:
            return_tick = self.tick(self.client, view, down_tick)
        returned_answer = self.finish(self.client, self.chat(self.client, rollback_fresh["dialog"]), return_ask)
        self.record("native_restored_current_rejoined_all_host_generations", resident=current,
                    originalPair=self.original, currentPair=fresh, previousFreshPair=rollback_fresh,
                    answer=returned_answer, latestTick=return_tick)
        self.result.update(nativeDowngradeRejoinedOriginalAndCurrentHosts=True,
                           previousVersionFreshPtyAndAcpPassed=True,
                           restoredCurrentRejoinedAllHostGenerations=True,
                           nativeDowngradeDeclaredAsUninstallCurrentThenInstallOfficialPrevious=True,
                           automaticNativeHandoverQualified=False, automaticRollbackQualified=False)

    def unlink_private_resident_log(self, log):
        assert log.parent.resolve() == self.root.resolve()
        assert log.name.startswith("live-") and log.name.endswith("-resident.private.log")
        began = time.monotonic()
        deadline = began + 2.0
        retries = 0
        while True:
            try:
                log.unlink()
                return dict(sharingRetries=retries, seconds=time.monotonic() - began)
            except OSError as error:
                # A brief sharing violation was observed after every recorded
                # process had exited. Retry only that measured private-log error.
                remaining = deadline - time.monotonic()
                if getattr(error, "winerror", None) != 32 or remaining <= 0:
                    raise
                retries += 1
                self.record("private_resident_log_sharing_retry", name=log.name,
                            winerror=32, attempt=retries, budgetSeconds=2.0)
                time.sleep(min(0.05, max(0, deadline - time.monotonic())))

    def close(self):
        if self.closed:
            return
        self.closed = True
        errors = []
        if self.program and self.program.exists():
            try:
                for session in self.sessions:
                    self.cli("close", session)
                if self.current_active:
                    self.cli("quit")
            except BaseException as error:
                errors.append(repr(error))
        # Never scan or terminate an executable name, a foreign HOME or an
        # unrecorded process tree. Every fallback is one owned PID/birth pair.
        for row in reversed(list(self.owned.values())):
            try:
                self.stop(row)
            except BaseException as error:
                errors.append(repr(error))
        for keeper, _ in self.keepers:
            try:
                keeper.wait(timeout=10)
            except BaseException as error:
                errors.append(repr(error))
        for log in self.logs:
            log.close()
        # Product logs can contain private endpoint secrets. Do not upload them.
        for log in self.root.glob("live-*-resident.private.log"):
            try:
                self.unlink_private_resident_log(log)
            except BaseException as error:
                errors.append(repr(error))
        try:
            self.release_identity_handles()
        except BaseException as error:
            errors.append(repr(error))
        try:
            self.retire_console_canary()
        except BaseException as error:
            errors.append(repr(error))
        self.record("owned_fixture_cleaned", errors=errors, cleanupPassed=not errors)
        assert not errors, "Owned fixture cleanup failed"
