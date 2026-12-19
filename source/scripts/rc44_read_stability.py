#!/usr/bin/env python3
"""Isolated installed-backend/CLI acceptance scheduler; never a GUI-render pass.

No shell execution, global configuration, agent launch, prompt or real message.
The caller launches the installed GUI on the freshly prepared fixture root.
"""
import argparse
import asyncio
import hashlib
import json
import math
import os
from pathlib import Path
import re
import subprocess
import tempfile
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

SCOPE = "rc44-isolated-read-fixture-v1"


class ResourceSampleError(OSError):
    def __init__(self, stage, code):
        super().__init__(code, "resource sampling failed")
        self.stage_code, self.winerror = stage, code


class WindowsResourceAPI:
    """Numeric Win32 counters only; no shell, command lines or process memory."""
    def __init__(self):
        import ctypes as c
        from ctypes import wintypes as w
        self.c, self.w = c, w
        self.kernel = c.WinDLL("kernel32", use_last_error=True)
        class Memory(c.Structure):
            _fields_ = [("cb", w.DWORD), ("PageFaultCount", w.DWORD)] + [(name, c.c_size_t) for name in
                ("PeakWorkingSetSize", "WorkingSetSize", "QuotaPeakPagedPoolUsage", "QuotaPagedPoolUsage", "QuotaPeakNonPagedPoolUsage", "QuotaNonPagedPoolUsage", "PagefileUsage", "PeakPagefileUsage")]
        class Entry(c.Structure):
            _fields_ = [("dwSize", w.DWORD), ("cntUsage", w.DWORD), ("pid", w.DWORD), ("heap", c.c_size_t),
                ("module", w.DWORD), ("threads", w.DWORD), ("parent", w.DWORD), ("priority", w.LONG),
                ("flags", w.DWORD), ("name", w.WCHAR * 260)]
        self.Memory, self.Entry = Memory, Entry
        signatures = {
            "OpenProcess": ([w.DWORD, w.BOOL, w.DWORD], w.HANDLE),
            "CloseHandle": ([w.HANDLE], w.BOOL),
            "GetProcessTimes": ([w.HANDLE] + [c.POINTER(w.FILETIME)] * 4, w.BOOL),
            "K32GetProcessMemoryInfo": ([w.HANDLE, c.POINTER(Memory), w.DWORD], w.BOOL),
            "CreateToolhelp32Snapshot": ([w.DWORD, w.DWORD], w.HANDLE),
            "Process32FirstW": ([w.HANDLE, c.POINTER(Entry)], w.BOOL),
            "Process32NextW": ([w.HANDLE, c.POINTER(Entry)], w.BOOL),
            "TerminateProcess": ([w.HANDLE, w.UINT], w.BOOL),
            "GetExitCodeProcess": ([w.HANDLE, c.POINTER(w.DWORD)], w.BOOL),
        }
        for name, (args, result) in signatures.items():
            function = getattr(self.kernel, name); function.argtypes = args; function.restype = result

    def failed(self, stage):
        raise ResourceSampleError(stage, self.c.get_last_error())

    def process(self, pid):
        c, w = self.c, self.w
        handle = self.kernel.OpenProcess(0x1000, False, pid)  # QUERY_LIMITED_INFORMATION suffices on Windows 2022.
        if not handle: self.failed(0)
        try:
            times = [w.FILETIME() for _ in range(4)]
            if not self.kernel.GetProcessTimes(handle, *(c.byref(value) for value in times)): self.failed(1)
            memory = self.Memory(); memory.cb = c.sizeof(memory)
            if not self.kernel.K32GetProcessMemoryInfo(handle, c.byref(memory), memory.cb): self.failed(2)
            ticks = lambda value: (value.dwHighDateTime << 32) | value.dwLowDateTime
            return {"start": ticks(times[0]), "cpu_seconds": (ticks(times[2]) + ticks(times[3])) / 10_000_000,
                    "rss_bytes": memory.WorkingSetSize}
        finally:
            self.kernel.CloseHandle(handle)

    def parents(self):
        c = self.c
        handle = self.kernel.CreateToolhelp32Snapshot(2, 0)
        if handle == c.c_void_p(-1).value: self.failed(3)
        try:
            entry = self.Entry(); entry.dwSize = c.sizeof(entry)
            if not self.kernel.Process32FirstW(handle, c.byref(entry)): self.failed(4)
            rows = []
            while True:
                rows.append((entry.pid, entry.parent, entry.name.casefold()=="msedgewebview2.exe"))
                if not self.kernel.Process32NextW(handle, c.byref(entry)):
                    if c.get_last_error() != 18: self.failed(4)  # ERROR_NO_MORE_FILES
                    return rows
        finally:
            self.kernel.CloseHandle(handle)

    def terminate(self, pid, expected_start):
        c,w=self.c,self.w
        handle=self.kernel.OpenProcess(0x1000|1,False,pid)
        if not handle:self.failed(0)
        try:
            times=[w.FILETIME() for _ in range(4)]
            if not self.kernel.GetProcessTimes(handle,*(c.byref(value) for value in times)):self.failed(1)
            observed=(times[0].dwHighDateTime<<32)|times[0].dwLowDateTime
            if observed!=expected_start:return False
            if not self.kernel.TerminateProcess(handle,0):self.failed(5)
            return True
        finally:self.kernel.CloseHandle(handle)

    def identity(self,pid):
        c,w=self.c,self.w;handle=self.kernel.OpenProcess(0x1000,False,pid)
        if not handle:self.failed(0)
        try:
            code=w.DWORD()
            if not self.kernel.GetExitCodeProcess(handle,c.byref(code)):self.failed(1)
            if code.value!=259:raise ResourceSampleError(0,87)
            times=[w.FILETIME() for _ in range(4)]
            if not self.kernel.GetProcessTimes(handle,*(c.byref(value) for value in times)):self.failed(1)
            return (times[0].dwHighDateTime<<32)|times[0].dwLowDateTime
        finally:self.kernel.CloseHandle(handle)


def live_owned_tree(api, known):
    """Only follow still-owned parent generations; retired/reused PIDs cannot grant ownership."""
    live={};errors=0
    for pid,start in known.items():
        try:
            value=api.identity(pid)
            if value==start:live[pid]=start
        except OSError as error:
            if getattr(error,'winerror',None) not in (87,1168):errors+=1
    parents=api.parents()
    while True:
        added=False
        for row in parents:
            pid,parent=row[:2]
            if parent not in live or pid in live:continue
            try:
                value=api.identity(pid)
                if value>=live[parent]:live[pid]=value;known[pid]=value;added=True
            except OSError as error:
                if getattr(error,'winerror',None) not in (87,1168):errors+=1
        if not added:return live,errors


def owned_tree_control(args):
    if sys.platform!='win32' or os.environ.get('GITHUB_ACTIONS')!='true' or os.environ.get('RUNNER_ENVIRONMENT')!='github-hosted':
        raise ValueError('owned tree control requires hosted Windows')
    root,marker=fixture(args.root)
    path=args.tree_record.resolve();base=args.evidence_dir.resolve()
    if path.parent!=base or not re.fullmatch(r'rc44-startup-tree-[0-9]+\.json',path.name) or not root.is_relative_to(base):
        raise ValueError('owned tree record must remain in its isolated fixture parent')
    api=WindowsResourceAPI()
    if args.capture_owned_tree:
        if path.exists() or not args.gui_pid:raise ValueError('new record and spawned GUI pid required')
        known={args.gui_pid:api.identity(args.gui_pid)}
        live,errors=live_owned_tree(api,known)
        with path.open('x') as out:json.dump({'scope':SCOPE,'instance':marker['instance'],'known':list(known.items())},out)
        print(json.dumps({'captured':len(live),'errors':errors}));return
    value=json.loads(path.read_text())
    if value.get('scope')!=SCOPE or value.get('instance')!=marker['instance']:raise ValueError('tree record belongs to another fixture')
    known={int(pid):int(start) for pid,start in value['known']};ended=None;began=time.monotonic();terminated=0
    while time.monotonic()-began<20:
        live,errors=live_owned_tree(api,known)
        if errors:raise ResourceSampleError(6,5)
        if live:
            ended=None
            if time.monotonic()-began<3:
                time.sleep(.1);continue  # Let the ordinary close guard retire naturally first.
            for pid,start in live.items():
                try:terminated+=bool(api.terminate(pid,start))
                except OSError as error:
                    if getattr(error,'winerror',None) not in (87,1168):raise
        else:
            ended=ended or time.monotonic()
            if time.monotonic()-ended>=1:
                path.unlink();print(json.dumps({'remaining':0,'terminated':terminated,'quiet_ms':1000,'duration_ms':round((time.monotonic()-began)*1000,3)}));return
        time.sleep(.1)
    raise TimeoutError('owned app tree did not retire')


def windows_resource_sample(pid, api):
    root = api.process(pid)
    descendants = {pid}
    parents = api.parents()
    while True:
        added = {row[0] for row in parents if row[1] in descendants} - descendants
        if not added: break
        descendants.update(added)
    cpu = {(pid, root["start"]): root["cpu_seconds"]}
    values = {**root, "tree_cpu_seconds": root["cpu_seconds"], "tree_rss_bytes": root["rss_bytes"],
              "process_count": 1, "tree_errors": 0, "tree_skipped": 0, "tree_webview_processes":0}
    webview={row[0] for row in parents if len(row)>2 and row[2]}
    for child in descendants - {pid}:
        try:
            row = api.process(child)
            if row["start"] < root["start"]:
                values["tree_skipped"] += 1  # Parent PID reuse, not this app's child.
                continue
            cpu[(child, row["start"])] = row["cpu_seconds"]
            values["tree_cpu_seconds"] += row["cpu_seconds"]
            values["tree_rss_bytes"] += row["rss_bytes"]
            values["process_count"] += 1
            values["tree_webview_processes"] += child in webview
        except OSError as error:
            if getattr(error, "winerror", None) in (87, 1168): values["tree_skipped"] += 1
            else: values["tree_errors"] += 1
    values["_cpu_by_process"] = cpu
    return values


def observer_counters(pid, parent, api):
    """Only a live sibling launched by the same CI driver can be sampled."""
    if not pid or not any(row[:2] == (pid, parent) for row in api.parents()):
        raise ValueError("expected the installed GUI owned by this test driver")
    identity = api.identity(pid)
    values = windows_resource_sample(pid, api)
    if (values["start"] != identity or api.identity(pid) != identity
            or values["tree_errors"] or not values["tree_webview_processes"]):
        raise ValueError("incomplete GUI process tree")
    return {"guiCpuSeconds": values["cpu_seconds"], "treeCpuSeconds": values["tree_cpu_seconds"],
            "rssBytes": values["rss_bytes"], "treeRssBytes": values["tree_rss_bytes"]}


def resource_error_facts(error):
    winerror = getattr(error, "winerror", 0) or 0
    code = (1 if isinstance(error, subprocess.TimeoutExpired) else 2 if isinstance(error, PermissionError) or winerror == 5
            else 3 if isinstance(error, ProcessLookupError) or winerror in (87, 1168)
            else 4 if isinstance(error, (ValueError, IndexError)) else 6 if isinstance(error, ResourceSampleError)
            else 5 if isinstance(error, OSError) else 9)
    return {"resource_error_code": code, "resource_stage_code": getattr(error, "stage_code", -1), "winerror": winerror}


def percentile(values, percent):
    return sorted(values)[max(0, math.ceil(len(values) * percent / 100) - 1)] if values else None


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def fixture(root):
    root = root.resolve(strict=True)
    marker = json.loads((root / "rc44-fixture.json").read_text())
    if marker.get("scope") != SCOPE or Path(marker["root"]).resolve() != root or root == Path.home().resolve():
        raise ValueError("refusing an unowned/non-isolated root")
    return root, marker


def environment(root):
    env = dict(os.environ)
    env.update(KHOR_HOME=str(root), KHOR_VENDOR_HOME=str(root / "vendors"), KHOR_READ_TRACE="1")
    return env


def prepare(args):
    if not re.fullmatch(r"[a-fA-F0-9]{40}", args.candidate_sha or ""):
        raise ValueError("prepare requires the exact 40-character candidate SHA")
    base = args.evidence_dir.resolve()
    base.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="rc44-isolated-", dir=base)).resolve()
    marker = {"scope": SCOPE, "root": str(root), "candidate": args.candidate_sha,
              "instance": os.urandom(4).hex(), "cli_sha256": digest(args.cli), "helper_sha256": digest(args.helper)}
    (root / "rc44-fixture.json").write_text(json.dumps(marker, indent=2) + "\n")
    (root / "vendors").mkdir()
    answer = subprocess.run([str(args.helper), "init", str(root), str(args.rows)], env=environment(root),
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=120, check=True)
    seed = json.loads(answer.stdout.decode().strip().splitlines()[-1])
    if seed.get("listed", 0) < args.rows or seed.get("seeded") != args.rows:
        raise RuntimeError("fixture row count did not reach its declared scale")
    marker["seed"] = seed
    (root / "rc44-fixture.json").write_text(json.dumps(marker, indent=2) + "\n")
    print(json.dumps({"root": str(root), "candidate": marker["candidate"], "seed": seed}, indent=2))


class Run:
    def __init__(self, args):
        self.args = args
        self.root, self.marker = fixture(args.root)
        if digest(args.cli) != self.marker["cli_sha256"] or digest(args.helper) != self.marker["helper_sha256"]:
            raise ValueError("CLI/helper changed since fixture preparation")
        url = urllib.parse.urlsplit(args.backend_url)
        if url.scheme not in ("http", "https") or url.hostname not in ("127.0.0.1", "localhost", "::1") or url.username or url.password or url.query or url.fragment:
            raise ValueError("backend must be a credential-free loopback URL")
        self.base = args.backend_url.rstrip("/")
        self.headers = {"Content-Type": "application/json"}
        token = os.environ.get("RC44_API_TOKEN")
        if token:
            self.headers["X-Khor-Window-Token" if args.transport == "window" else "Authorization"] = token if args.transport == "window" else "Bearer " + token
        if args.transport == "window":
            self.headers["Origin"] = "http://tauri.localhost"
        self.args.evidence_dir.mkdir(parents=True, exist_ok=True)
        self.output = (args.evidence_dir / "read-stability.jsonl").open("x", buffering=1)
        self.started = time.monotonic()
        self.phase = "starting"
        self.sequence = 0
        self.samples = []
        self.expected_draft = None
        self.write_attempts = 0
        self.write_confirmations = 0
        self.write_unconfirmed = 0
        self.metrics = []
        self.process_start = None
        self.resource_api = None
        self.resource_samples = []
        self.resource_previous = None
        self.lock_recovered = False
        self.final_draft_confirmed = False

    def emit(self, **row):
        row.update(at_ms=round((time.monotonic() - self.started) * 1000, 3), phase=self.phase)
        self.output.write(json.dumps(row, separators=(",", ":")) + "\n")
        return row

    def fetch(self, command, args):
        data = json.dumps(args).encode()
        request = urllib.request.Request(self.base + "/" + command, data=data, headers=self.headers, method="POST")
        try:
            with urllib.request.urlopen(request, timeout=30) as response:
                return response.status, json.loads(response.read(32 * 1024 * 1024 + 1))
        except urllib.error.HTTPError as error:
            # Parse for classification only. Never put response/error text in evidence.
            body = error.read(8192).decode(errors="replace")
            return error.code, "busy" if "document transfer state busy" in body else "business"

    async def read(self, command, args=None, reader=0):
        self.sequence += 1
        serial = self.sequence
        started = time.monotonic()
        row = {"request": serial, "transport": "http", "operation": command, "reader": reader}
        value = None
        try:
            status, value = await asyncio.to_thread(self.fetch, command, args or {})
            row["status"] = status
            row["outcome"] = "ok" if status == 200 else value
            if status == 200 and command == "sessions":
                ids = [item["id"] for item in value]
                expected = {f"shell/rc44-{self.marker['instance']}-{index:04}" for index in range(self.marker["seed"]["seeded"])}
                row.update(rows=len(ids), duplicates=len(ids) - len(set(ids)), missing_fixture_rows=len(expected - set(ids)))
            if status == 200 and command == "session_drafts":
                row["drafts"] = len(value)
        except (urllib.error.URLError, TimeoutError, OSError, ValueError) as error:
            row["outcome"] = "timeout" if isinstance(error, TimeoutError) else "transport"
        row["duration_ms"] = round((time.monotonic() - started) * 1000, 3)
        self.samples.append(self.emit(**row))
        return value if row["outcome"] == "ok" else None

    async def beat(self, period, until, action, offset=0):
        scheduled = time.monotonic() + offset
        while scheduled < until:
            await asyncio.sleep(max(0, scheduled - time.monotonic()))
            if time.monotonic() >= until:
                break
            await action()
            # One request per owner; record real request counts instead of
            # stacking work when an operation outlives its normal beat.
            scheduled = max(scheduled + period, time.monotonic())

    async def cli(self):
        started = time.monotonic()
        process = await asyncio.create_subprocess_exec(str(self.args.cli), "sessions", "--all", env=environment(self.root),
                                                       stdout=asyncio.subprocess.DEVNULL, stderr=asyncio.subprocess.PIPE)
        try:
            _, stderr = await asyncio.wait_for(process.communicate(), 90)
            result = "ok" if process.returncode == 0 else "busy" if b"document transfer state busy" in stderr else "error"
            for line in stderr.decode(errors="replace").splitlines():
                if line.startswith("KHOR_READ_METRICS "):
                    try:
                        self.metrics.append(json.loads(line.removeprefix("KHOR_READ_METRICS ")))
                    except ValueError:
                        pass
        except asyncio.TimeoutError:
            process.kill()
            await process.wait()
            result = "timeout"
        self.samples.append(self.emit(transport="cli", operation="sessions", outcome=result,
                                      duration_ms=round((time.monotonic() - started) * 1000, 3)))

    async def write_draft(self):
        self.sequence += 1
        serial = self.sequence
        rows = await self.read("session_drafts")
        if rows is None:
            return
        key = f"term:shell/rc44-{self.marker['instance']}-0000"
        revision = {"id": f"fixture-write-{serial}", "key": key, "text": f"Synthetic revision {serial}", "at_ms": serial + 2}
        parents = [row["id"] for row in rows if row["key"] == key]
        self.write_attempts += 1
        answer = await self.read("session_draft_edit", {"revision": revision, "parents": parents})
        if answer is not None:
            confirmed = any(row["id"] == revision["id"] for row in answer)
            self.emit(operation="draft_confirmation", confirmed=confirmed)
            if confirmed:
                self.expected_draft = revision["id"]
                self.write_confirmations += 1
            else:
                self.write_unconfirmed += 1
        else:
            self.write_unconfirmed += 1
        # A write is never retried. Timeout/ambiguous receipts stay explicit.

    async def resources(self):
        if not self.args.gui_pid:
            return
        began = time.monotonic()
        def sample():
            if sys.platform == "win32":
                if self.resource_api is None: self.resource_api = WindowsResourceAPI()
                return windows_resource_sample(int(self.args.gui_pid), self.resource_api)
            fields = subprocess.check_output(["ps", "-p", str(self.args.gui_pid), "-o", "lstart=", "-o", "%cpu=", "-o", "rss="], stderr=subprocess.DEVNULL, timeout=3).decode().split()
            return {"start": " ".join(fields[:-2]), "cpu_percent": float(fields[-2]), "rss_bytes": int(fields[-1]) * 1024}
        try:
            values = await asyncio.to_thread(sample)
            start = values.pop("start")
            cpu = values.pop("_cpu_by_process", None)
            sampled = time.monotonic()
            if self.resource_previous is not None and cpu is not None:
                previous_at, previous_cpu, previous_root = self.resource_previous
                elapsed = sampled - previous_at
                if elapsed > 0 and self.process_start == start:
                    values["cpu_percent"] = max(0, values["cpu_seconds"] - previous_root) / elapsed * 100
                    values["tree_cpu_percent"] = sum(max(0, total - previous_cpu.get(key, 0)) for key, total in cpu.items()) / elapsed * 100
                    values["tree_exited_count"] = len(previous_cpu.keys() - cpu.keys())
            if cpu is not None: self.resource_previous = (sampled, cpu, values["cpu_seconds"])
            values["sample_duration_ms"] = round((sampled - began) * 1000, 3)
            if self.process_start is None:
                self.process_start = start
            if self.process_start != start:
                row = self.emit(operation="resources", outcome="process_replaced", resource_error_code=7, **values)
            else:
                row = self.emit(operation="resources", process_role="gui", outcome="ok", resource_error_code=0, **values)
        except Exception as error:
            row = self.emit(operation="resources", outcome="unavailable", sample_duration_ms=round((time.monotonic()-began)*1000,3), **resource_error_facts(error))
        self.resource_samples.append(row)

    async def phase_run(self, name, seconds, readers, sync_offset=None, cli_count=0):
        self.phase = name
        self.emit(operation="phase_begin", duration_s=seconds, readers=readers, sync_offset_s=sync_offset)
        until = time.monotonic() + seconds
        tasks = []
        if not self.args.gui_owned_readers:
            tasks = [self.beat(2, until, lambda i=i: self.read("sessions", {"by": "recent" if i == 0 else "category"}, i)) for i in range(readers)]
            tasks += [self.beat(2, until, lambda: self.read("session_drafts")), self.beat(10, until, lambda: self.read("devices"))]
        if self.args.gui_pid:
            tasks += [self.beat(10, until, self.resources)]
        if sync_offset is not None:
            tasks += [self.beat(5, until, lambda: self.read("sync_now"), sync_offset), self.beat(7, until, self.write_draft, 0.25)]
        async def cli_series():
            for _ in range(cli_count):
                await self.cli()
                await asyncio.sleep(min(7, max(0, until - time.monotonic())))
        await asyncio.gather(*tasks, cli_series())
        self.emit(operation="phase_end")

    async def lock_case(self):
        self.phase = "forced_lock_22s"
        process = await asyncio.create_subprocess_exec(str(self.args.helper), "hold", str(self.root), env=environment(self.root),
                                                       stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.DEVNULL)
        held = json.loads(await asyncio.wait_for(process.stdout.readline(), 8))
        if held.get("lock") != "held":
            raise RuntimeError("22s lock was not established")
        self.emit(operation="lock_held", seconds=22)
        async def switch():
            await asyncio.sleep(5)
            self.emit(operation="navigation_depart", note="GUI owner must mirror this event")
            await asyncio.sleep(7)
            self.emit(operation="navigation_return", note="GUI owner must mirror this event")
        async def released():
            row = json.loads(await asyncio.wait_for(process.stdout.readline(), 25))
            if row.get("lock") != "released":
                raise RuntimeError("lock release was not observed")
            self.emit(operation="lock_released")
            await asyncio.wait_for(process.wait(), 3)
            started = time.monotonic()
            while time.monotonic() - started <= 5:
                if await self.read("sessions", {"by": "recent"}) is not None:
                    elapsed = round((time.monotonic() - started) * 1000, 3)
                    self.lock_recovered = elapsed <= 5000
                    self.emit(operation="lock_recovery", recovered=self.lock_recovered, duration_ms=elapsed)
                    return
                await asyncio.sleep(0.25)
            self.emit(operation="lock_recovery", recovered=False)
        try:
            await asyncio.gather(self.beat(2, time.monotonic() + 28, lambda: self.read("sessions", {"by": "recent"})), switch(), released())
        finally:
            if process.returncode is None:
                process.kill()
                await process.wait()

    async def run(self):
        self.emit(operation="scope", candidate=self.marker["candidate"], evidence_kind="gui_owned_readers_external_evidence_required" if self.args.gui_owned_readers else "installed_backend_and_cli_equivalent_readers", gui_render_verified=False, provider_history=False)
        await self.phase_run("single_30m", self.args.single_seconds, 1, cli_count=20)
        await self.phase_run("double_sync_same_phase", self.args.stress_seconds / 2, 2, 0, 10)
        await self.phase_run("double_sync_offset_1s", self.args.stress_seconds / 2, 2, 1, 10)
        await self.lock_case()
        rows = await self.read("session_drafts")
        self.final_draft_confirmed = self.expected_draft is not None and rows is not None and any(row["id"] == self.expected_draft for row in rows)
        self.emit(operation="final_draft", confirmed=self.final_draft_confirmed, attempts=self.write_attempts, receipts=self.write_confirmations, unconfirmed=self.write_unconfirmed)
        (self.args.evidence_dir / "cli-read-metrics.json").write_text(json.dumps(self.metrics, indent=2) + "\n")
        summary = {"candidate": self.marker["candidate"], "gui_render_verified": False, "cold_start_verified": False, "lock_recovered_within_5s": self.lock_recovered, "writes": {"attempts":self.write_attempts,"confirmed":self.write_confirmations,"unconfirmed":self.write_unconfirmed}, "phases": {}}
        for phase in ("single_30m", "double_sync_same_phase", "double_sync_offset_1s"):
            selected = [row for row in self.samples if row["phase"] == phase]
            summary["phases"][phase] = {}
            for transport in ("http", "cli"):
                readings = [row for row in selected if row["transport"] == transport and row["operation"] == "sessions"]
                durations = [row["duration_ms"] for row in readings if row["outcome"] == "ok"]
                summary["phases"][phase][transport] = {"requests": len(readings), "success": len(durations), "busy": sum(row["outcome"] == "busy" for row in readings), "failures": sum(row["outcome"] != "ok" for row in readings), "row_integrity_failures": sum(bool(row.get("duplicates", 0) or row.get("missing_fixture_rows", 0)) for row in readings), "p50_ms": percentile(durations, 50), "p95_ms": percentile(durations, 95), "max_ms": max(durations, default=None)}
        normal = [row for row in self.samples if row["phase"] != "forced_lock_22s"]
        summaries = list(summary["phases"].values())
        summary["background_checks_pass"] = (all(row["outcome"] == "ok" for row in normal)
            and summary["phases"]["single_30m"]["cli"]["success"] >= 20
            and all(phase["cli"]["p95_ms"] is not None and phase["cli"]["p95_ms"] <= 2000 for phase in summaries)
            and self.write_attempts > 0 and self.write_unconfirmed == 0 and self.final_draft_confirmed and self.lock_recovered)
        summary["backend_gate_pass"] = None if self.args.gui_owned_readers else summary["background_checks_pass"] and all(phase["http"]["success"] >= 100 and phase["http"]["p95_ms"] <= 500 and phase["http"]["row_integrity_failures"] == 0 for phase in summaries)
        summary["gui_read_metrics_required"] = self.args.gui_owned_readers
        summary["resources"] = {"attempts":len(self.resource_samples), "success":sum(row["outcome"]=="ok" for row in self.resource_samples),
            "failures":sum(row["outcome"]!="ok" for row in self.resource_samples),
            "error_counts":[{"code":code,"count":sum(row.get("resource_error_code")==code for row in self.resource_samples)} for code in range(10)],
            "tree_errors":sum(row.get("tree_errors",0) for row in self.resource_samples),
            "webview_missing_samples":sum(row.get("tree_webview_processes")==0 for row in self.resource_samples)}
        summary["resource_metrics_complete"] = bool(self.resource_samples) and summary["resources"]["failures"]==0 and summary["resources"]["tree_errors"]==0 and summary["resources"]["webview_missing_samples"]==0 if self.args.gui_pid else False
        summary["failure_counts"] = [{"phase_code":phase_code,"outcome_code":code,"count":sum(row["outcome"]==outcome and row["phase"]==phase for row in self.samples)}
            for phase_code,phase in enumerate(("starting","single_30m","double_sync_same_phase","double_sync_offset_1s","forced_lock_22s"))
            for code,outcome in enumerate(("ok","busy","error","timeout","transport","business"))]
        (self.args.evidence_dir / "read-stability-summary.json").write_text(json.dumps(summary, indent=2) + "\n")
        self.output.close()
        print(json.dumps(summary, indent=2))
        if not summary["background_checks_pass"] or summary["backend_gate_pass"] is False:
            raise SystemExit(1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prepare", action="store_true")
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--resource-self-test", action="store_true", help="numeric counters for this Python process on a fresh hosted Windows runner")
    parser.add_argument("--observer-resources", action="store_true")
    parser.add_argument("--capture-owned-tree", action="store_true")
    parser.add_argument("--retire-owned-tree", action="store_true")
    parser.add_argument("--tree-record", type=Path)
    parser.add_argument("--candidate-sha")
    parser.add_argument("--cli", type=Path)
    parser.add_argument("--helper", type=Path)
    parser.add_argument("--evidence-dir", type=Path)
    parser.add_argument("--root", type=Path)
    parser.add_argument("--rows", type=int, default=139)
    parser.add_argument("--backend-url")
    parser.add_argument("--gui-pid", type=int)
    parser.add_argument("--gui-owned-readers", action="store_true", help="real GUI owns periodic reads; frontend evidence is required separately")
    parser.add_argument("--transport", choices=("web", "window", "bridge"), default="web")
    parser.add_argument("--single-seconds", type=float, default=1800)
    parser.add_argument("--stress-seconds", type=float, default=1800)
    args = parser.parse_args()
    if args.self_test:
        assert percentile(list(range(1, 21)), 95) == 19
        assert percentile([], 95) is None
        assert environment(Path("isolated"))["KHOR_VENDOR_HOME"] == str(Path("isolated/vendors"))
        print("scheduler pure helpers passed; no backend, process, lock or user data was touched")
        return
    if args.observer_resources:
        if sys.platform != "win32" or os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
            parser.error("observer comparison requires a fresh hosted Windows runner")
        print(json.dumps(observer_counters(args.gui_pid, os.getppid(), WindowsResourceAPI())))
        return
    if args.resource_self_test:
        if sys.platform!="win32" or os.environ.get("GITHUB_ACTIONS")!="true" or os.environ.get("RUNNER_ENVIRONMENT")!="github-hosted":
            parser.error("native resource self-test requires fresh hosted Windows")
        began=time.monotonic()
        try:
            values=windows_resource_sample(os.getpid(),WindowsResourceAPI())
            values.pop("_cpu_by_process");values.pop("start")
            print(json.dumps({"passed":True,"sample_duration_ms":round((time.monotonic()-began)*1000,3),**values}))
        except Exception as error:
            print(json.dumps({"passed":False,**resource_error_facts(error)}));raise SystemExit(1)
        return
    if args.capture_owned_tree or args.retire_owned_tree:
        if not args.root or not args.tree_record or not args.evidence_dir:parser.error('owned tree control requires root, private record and parent')
        try:owned_tree_control(args)
        except Exception as error:
            print(json.dumps({'passed':False,**resource_error_facts(error)}));raise SystemExit(1)
        return
    if not args.cli or not args.helper or not args.evidence_dir:
        parser.error("--cli, --helper and --evidence-dir are required")
    args.cli, args.helper = args.cli.resolve(strict=True), args.helper.resolve(strict=True)
    if args.prepare:
        prepare(args)
    elif not args.root or not args.backend_url:
        parser.error("run requires --root and --backend-url; launch the installed app on the prepared root first")
    else:
        asyncio.run(Run(args).run())


if __name__ == "__main__":
    main()
