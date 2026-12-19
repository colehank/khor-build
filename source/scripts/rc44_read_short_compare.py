#!/usr/bin/env python3
"""Linux installed-binary diagnosis, isolated roots, no installation or GUI claim.

Each arm has a bounded measurement window (preparation excluded). Runs the two
arms sequentially to avoid measuring their CPU competition as a product change.
Only static outcomes, durations, counts, binary hashes and sanitized metrics leave
child processes. The dev bridge binds loopback; no web face/key is required.
"""
import argparse
from collections import deque
from concurrent.futures import ThreadPoolExecutor
import fcntl
import json
import math
import os
from pathlib import Path
import re
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request

from rc44_read_stability import SCOPE, digest, environment, percentile


def metrics_line(raw):
    """Do not persist arbitrary stderr or values added by an older binary."""
    if not raw.startswith(b"KHOR_READ_METRICS "):
        return None
    try:
        value = json.loads(raw[len(b"KHOR_READ_METRICS "):])
        stages = value["stages"]
        if value.get("schema") != 1 or not isinstance(stages, (dict, list)):
            return None
        clean = {}
        items = stages.items() if isinstance(stages, dict) else ((row.get("stage"), row) for row in stages if isinstance(row, dict))
        for name, facts in list(items)[:64]:
            if not isinstance(name, str) or not re.fullmatch(r"[a-z_]{1,64}", name) or not isinstance(facts, dict):
                continue
            clean[name] = {key: number for key, number in facts.items()
                           if key in ("count", "errors", "total_us", "max_us", "samples", "p50_us", "p95_us", "total_bytes", "byte_events")
                           and (number is None or isinstance(number, (int, float)) and not isinstance(number, bool) and math.isfinite(number))}
        return {"schema": 1, "role": value.get("role") if value.get("role") in ("cli", "gui") else "unknown", "stages": clean}
    except (ValueError, KeyError, TypeError):
        return None


def summary(rows):
    ready = [r["duration_ms"] for r in rows if r["outcome"] == "ok"]
    return {"attempted": len(rows), "ok": len(ready), "failed": len(rows) - len(ready),
            "p50_ms": percentile(ready, 50), "p95_ms": percentile(ready, 95),
            "max_ms": max(ready) if ready else None}


class Arm:
    def __init__(self, args, role):
        self.args, self.role = args, role
        self.cli = getattr(args, role + "_cli").resolve(strict=True)
        self.bridge = getattr(args, role + "_bridge").resolve(strict=True)
        self.root = Path(tempfile.mkdtemp(prefix=role + "-", dir=args.evidence_dir)).resolve()
        self.instance = os.urandom(4).hex()
        (self.root / "vendors").mkdir()
        (self.root / "rc44-fixture.json").write_text(json.dumps({"scope": SCOPE, "root": str(self.root), "instance": self.instance}) + "\n")
        self.env = environment(self.root)
        self.env["KHOR_READ_TRACE"] = "1" if args.trace else "0"
        # The explicit vendor root wins over native provider overrides. Remove
        # overrides as well so old comparison binaries stay isolated.
        for key in ("CODEX_HOME", "CLAUDE_CONFIG_DIR", "BRIDGE_SLOW_VOLUME_MS"):
            self.env.pop(key, None)
        self.rows, self.metrics = [], deque(maxlen=512)
        self.children = set()
        self.started = None
        self.deadline = None
        self.process = None
        self.base = None
        self.resource_start = None
        self.readers = []

    def emit(self, operation, outcome, start, **facts):
        row = {"arm": self.role, "operation": operation, "outcome": outcome,
               "at_ms": round((start - self.started) * 1000, 3),
               "duration_ms": round((time.monotonic() - start) * 1000, 3), **facts}
        self.rows.append(row)
        return row

    def remaining(self, maximum):
        return max(0.01, min(maximum, self.deadline - time.monotonic()))

    def spawn(self, command, **options):
        child = subprocess.Popen(command, cwd=self.root, env=self.env, start_new_session=True, **options)
        self.children.add(child)
        return child

    def stop(self, child):
        if child.poll() is None:
            os.killpg(child.pid, signal.SIGTERM)
            try:
                child.wait(timeout=2)
            except subprocess.TimeoutExpired:
                os.killpg(child.pid, signal.SIGKILL)
                child.wait(timeout=2)
        self.children.discard(child)

    def cli_read(self, operation):
        start = time.monotonic()
        child = self.spawn([str(self.cli), "sessions", "--all"], stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        try:
            _, error = child.communicate(timeout=self.remaining(15))
            outcome = "ok" if child.returncode == 0 else "busy" if b"document transfer state busy" in error else "error"
            for line in error.splitlines():
                metric = metrics_line(line)
                if metric is not None:
                    self.metrics.append({"operation": operation, **metric})
            return self.emit(operation, outcome, start, exit_code=child.returncode)
        except subprocess.TimeoutExpired:
            self.stop(child)
            return self.emit(operation, "timeout", start)
        finally:
            self.children.discard(child)

    def http_read(self, operation):
        start = time.monotonic()
        request = urllib.request.Request(self.base + "/sessions", data=b'{"by":"recent"}',
                                         headers={"Content-Type": "application/json"}, method="POST")
        try:
            # Avoid inherited machine-wide proxies even for loopback.
            with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(request, timeout=self.remaining(10)) as response:
                raw = response.read(8 * 1024 * 1024 + 1)
                if len(raw) > 8 * 1024 * 1024:
                    return self.emit(operation, "oversize", start)
                values = json.loads(raw)
                ids = [row["id"] for row in values]
                expected = {f"shell/rc44-{self.instance}-{index:04}" for index in range(self.args.rows)}
                missing, duplicate = len(expected - set(ids)), len(ids) - len(set(ids))
                return self.emit(operation, "ok" if not missing and not duplicate else "rows_invalid", start,
                                 count=len(ids), missing=missing, duplicates=duplicate)
        except urllib.error.HTTPError as error:
            body = error.read(8192)
            return self.emit(operation, "busy" if b"document transfer state busy" in body else "business", start, status=error.code)
        except (TimeoutError, socket.timeout):
            return self.emit(operation, "timeout", start)
        except (OSError, ValueError, KeyError, TypeError):
            return self.emit(operation, "transport", start)

    def start_bridge(self):
        with socket.socket() as reserve:
            reserve.bind(("127.0.0.1", 0))
            port = reserve.getsockname()[1]
        self.env["BRIDGE_PORT"] = str(port)
        self.base = f"http://127.0.0.1:{port}"
        ready = threading.Event()
        start = time.monotonic()
        self.process = self.spawn([str(self.bridge)], stdout=subprocess.PIPE, stderr=subprocess.PIPE)

        def stdout():
            for line in self.process.stdout:
                if line.startswith(b"bridge listening on 127.0.0.1:"):
                    ready.set()

        def stderr():
            for line in self.process.stderr:
                metric = metrics_line(line)
                if metric is not None:
                    self.metrics.append({"operation": "bridge", **metric})

        for run in (stdout, stderr):
            thread = threading.Thread(target=run, daemon=True)
            self.readers.append(thread)
            thread.start()
        end = time.monotonic() + self.remaining(15)
        while time.monotonic() < end and self.process.poll() is None:
            if ready.wait(timeout=min(0.05, max(0, end - time.monotonic()))):
                self.emit("bridge_start", "ok", start)
                return True
        self.emit("bridge_start", "exited" if self.process.poll() is not None else "timeout", start)
        return False

    def resources(self):
        if self.process is None or self.process.poll() is not None:
            return None
        try:
            # Read only our owned bridge PID, never enumerate other processes.
            fields = Path(f"/proc/{self.process.pid}/stat").read_text().rpartition(")")[2].split()
            io = dict(line.split(":", 1) for line in Path(f"/proc/{self.process.pid}/io").read_text().splitlines())
            return {"cpu_seconds": (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK"),
                    "rss_bytes": int(fields[21]) * os.sysconf("SC_PAGE_SIZE"),
                    "read_bytes": int(io["read_bytes"]), "rchar": int(io["rchar"])}
        except (OSError, ValueError, KeyError, IndexError):
            return None

    def contention(self):
        gate = self.root / ".khor/trust-mutation/gate"
        if gate.is_symlink() or not gate.is_file() or gate.stat().st_size != 0:
            raise ValueError("isolated fixture gate is not a regular empty file")
        with gate.open("r+b") as held:
            try:
                fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                self.emit("short_lock", "unavailable", time.monotonic())
                return
            start = time.monotonic()
            with ThreadPoolExecutor(max_workers=2) as workers:
                cli = workers.submit(self.cli_read, "contended_cli")
                http = workers.submit(self.http_read, "contended_http")
                # Actual cross-process flock, only our newly created fixture.
                threading.Event().wait(min(2, self.remaining(2)))
                fcntl.flock(held, fcntl.LOCK_UN)
                self.emit("short_lock", "released", start)
                cli.result()
                http.result()
        if time.monotonic() < self.deadline:
            self.http_read("recovered_http")
            self.cli_read("recovered_cli")

    def run(self):
        prepared = subprocess.run([str(self.args.helper), "init", str(self.root), str(self.args.rows)],
                                  cwd=self.root, env=self.env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=120)
        if prepared.returncode:
            raise RuntimeError("fixture initialization failed")
        seed = json.loads(prepared.stdout.decode().strip().splitlines()[-1])
        if seed.get("listed", 0) < self.args.rows or seed.get("seeded") != self.args.rows:
            raise RuntimeError("fixture did not expose the declared rows")
        self.started = time.monotonic()
        self.deadline = self.started + self.args.seconds
        try:
            self.cli_read("cold_cli")
            if self.start_bridge():
                self.resource_start = self.resources()
                self.http_read("first_http")
                for _ in range(20):
                    if time.monotonic() >= self.deadline - 5:
                        break
                    self.cli_read("warm_cli")
                for _ in range(20):
                    if time.monotonic() >= self.deadline - 4:
                        break
                    self.http_read("warm_http")
                if time.monotonic() < self.deadline - 2:
                    self.contention()
        finally:
            resource_end = self.resources()
            for child in list(self.children):
                self.stop(child)
            for reader in self.readers:
                reader.join(timeout=0.5)
        stages = {operation: summary([row for row in self.rows if row["operation"] == operation])
                  for operation in sorted({row["operation"] for row in self.rows})}
        return {"arm": self.role, "binary_sha256": {"cli": digest(self.cli), "bridge": digest(self.bridge), "helper": digest(self.args.helper)},
                "window_seconds": self.args.seconds, "elapsed_seconds": round(time.monotonic() - self.started, 3),
                "trace": self.args.trace, "fixture_rows": self.args.rows, "seeded": seed.get("seeded"),
                "cli_twenty_complete": stages.get("warm_cli", {}).get("attempted") == 20,
                "cli_twenty_successful": stages.get("warm_cli", {}).get("ok") == 20,
                "summaries": stages, "samples": self.rows, "metrics": list(self.metrics),
                "bridge_resources_start": self.resource_start, "bridge_resources_end": resource_end,
                "gui_render_verified": False, "provider_history": False, "peer_sync": False}


def self_test():
    assert metrics_line(b"secret/path=anything") is None
    value = metrics_line(b'KHOR_READ_METRICS {"schema":1,"role":"cli","stages":{"cli_command":{"count":2,"p95_us":14,"body":"private"},"/private/path":{"count":1}}}')
    assert value["stages"] == {"cli_command": {"count": 2, "p95_us": 14}}
    assert metrics_line(b'KHOR_READ_METRICS {"schema":1,"role":"gui","stages":[{"stage":"session_list_query","count":2,"total_bytes":123}]}')["stages"]["session_list_query"]["total_bytes"] == 123
    assert summary([{"outcome": "timeout", "duration_ms": 1}])["p95_ms"] is None
    assert summary([{"outcome": "ok", "duration_ms": n} for n in range(1, 21)])["p95_ms"] == 19
    print(json.dumps({"self_test": True, "processes_started": 0, "locks_acquired": 0}))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arm in ("baseline", "candidate"):
        parser.add_argument("--" + arm + "-cli", type=Path)
        parser.add_argument("--" + arm + "-bridge", type=Path)
    parser.add_argument("--helper", type=Path)
    parser.add_argument("--evidence-dir", type=Path)
    parser.add_argument("--seconds", type=int, choices=range(30, 61), default=30, metavar="30..60", help="measurement budget per arm; preparation excluded")
    parser.add_argument("--rows", type=int, default=139)
    parser.add_argument("--trace", action=argparse.BooleanOptionalAction, default=True)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return
    if sys.platform != "linux":
        parser.error("execute on the isolated Ubuntu worker only")
    if not all((args.baseline_cli, args.baseline_bridge, args.candidate_cli, args.candidate_bridge, args.helper, args.evidence_dir)) or not 1 <= args.rows <= 1000:
        parser.error("four existing CLI/bridge binaries, helper, evidence-dir and 1..1000 rows are required")
    for path in (args.baseline_cli, args.baseline_bridge, args.candidate_cli, args.candidate_bridge, args.helper):
        if not path.is_file() or not os.access(path, os.X_OK):
            parser.error("an executable is missing")
    args.helper = args.helper.resolve(strict=True)
    args.evidence_dir.mkdir(parents=True, exist_ok=True)
    output = args.evidence_dir / "short-compare.json"
    if output.exists():
        parser.error("evidence destination already contains a result")
    results = []
    for role in ("baseline", "candidate"):
        try:
            results.append(Arm(args, role).run())
        except (OSError, ValueError, RuntimeError, subprocess.SubprocessError):
            # Do not echo raw child errors or command arguments.
            results.append({"arm": role, "outcome": "setup_failed"})
    ratios = {}
    for operation in ("cold_cli", "bridge_start", "first_http", "warm_cli", "warm_http"):
        before, after = (result.get("summaries", {}).get(operation, {}).get("p95_ms") for result in results)
        ratios[operation] = round(after / before, 4) if before and after is not None else None
    report = {"schema": 1, "kind": "isolated_linux_short_diagnosis", "arms": results, "candidate_over_baseline_p95": ratios,
              "full_acceptance": False, "notes": "Independent roots; preparation excluded; incomplete 20 CLI counts are explicit; no install or real GUI."}
    with output.open("x") as stream:
        json.dump(report, stream, indent=2)
        stream.write("\n")
    print(json.dumps({"result": "short-compare.json", "arms": [{"arm": result["arm"], "cli_twenty_complete": result.get("cli_twenty_complete", False), "summaries": result.get("summaries", {}), "outcome": result.get("outcome", "measured")} for result in results], "candidate_over_baseline_p95": ratios}))
    if any("summaries" not in result for result in results):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
