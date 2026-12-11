#!/usr/bin/env python3
"""Exercise four paired Linux residents and measure recovery at a fixed session load."""

import argparse
import base64
from contextlib import ExitStack, contextmanager
import importlib.util
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import signal
import socket
import statistics
import subprocess
import tempfile
import time
import urllib.error
import urllib.request


def baseline():
    spec = importlib.util.spec_from_file_location(
        "runtime_baseline", Path(__file__).with_name("runtime-baseline.py")
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


measure = baseline()
MIB = 1024 * 1024
PSS_CEILING = 1536 * 1024
DISK_CEILING = 6 * 1024 * MIB
RESIDENT_FIELDS = (
    "tasks", "event_registrations", "session_waiters", "directory_leases",
    "terminal_views", "terminal_resources", "chat_views", "chat_resources",
)


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def process_start(pid):
    return (Path("/proc") / str(pid) / "stat").read_text().rsplit(")", 1)[1].split()[19]


@contextmanager
def process(program, *args, log, env=None, cwd=None):
    with log.open("w") as output:
        child = subprocess.Popen([str(program), *args], env=env, cwd=cwd,
                                 stdin=subprocess.DEVNULL, stdout=output, stderr=output)
        try:
            yield child
        finally:
            if child.poll() is None:
                child.terminate()
                try:
                    child.wait(timeout=12)
                except subprocess.TimeoutExpired:
                    child.kill()
                    child.wait()


class Resident:
    def __init__(self, stack, program, scratch, name, relay, output):
        self.name = name
        self.program = program
        self.home = scratch / name
        self.runtime = scratch / (name + "-runtime")
        store = self.home / ".khor"
        store.mkdir(parents=True)
        (store / "relays.json").write_text(json.dumps({
            "relays": [{"url": relay}], "only_mine": True,
        }))
        self.env = dict(HOME=str(self.home), KHOR_HOME=str(self.home),
                        KHOR_RUNTIME_DIR=str(self.runtime), KHOR_NAME=name,
                        KHOR_BIND_IP="127.0.0.1", KHOR_NO_MDNS="1",
                        KHOR_WEB_MODE="loopback", KHOR_WEB_PORT="0",
                        LC_ALL="C", PATH=os.defpath, SHELL="/bin/sh", KHOR_SHELL="/bin/sh")
        self.keeper = stack.enter_context(process(program, "serve", log=output / (name + ".log"),
                                                  env=self.env, cwd=self.home))

        def ready():
            require(self.keeper.poll() is None, f"{name} keeper exited before readiness")
            try:
                endpoint = json.loads((store / "endpoint.json").read_text())
            except (FileNotFoundError, json.JSONDecodeError):
                return None
            if endpoint["web"]["state"] != "listening":
                return None
            return endpoint

        endpoint = measure.until(ready, 45)
        self.pid = endpoint["pid"]
        self.start = process_start(self.pid)
        executable = Path(os.readlink(f"/proc/{self.pid}/exe"))
        require(scratch in executable.parents, f"{name} is outside the isolated test directory")
        self.executable = executable.name
        self.address = endpoint["web"]["addr"]
        self.key = (store / "web.key").read_text().strip()
        self.api("sessions", by="recent")

    def cli(self, *args, input=None):
        result = subprocess.run([str(self.program), *args], cwd=self.home, env=self.env, input=input,
                                capture_output=True, text=True, timeout=60)
        require(result.returncode == 0, f"{self.name} CLI {args[0]} exited {result.returncode}")
        return result.stdout.strip()

    def api(self, operation, timeout=12, method="POST", **args):
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        body = None if method == "GET" else json.dumps(args).encode()
        ask = urllib.request.Request(
            f"http://{self.address}/api/{operation}", body,
            {"Authorization": "Bearer " + self.key, "Content-Type": "application/json"},
            method=method,
        )
        try:
            with opener.open(ask, timeout=timeout) as reply:
                return json.load(reply)
        except urllib.error.HTTPError as error:
            why = error.read(512).decode(errors="replace").replace(self.key, "[redacted]")
            raise RuntimeError(f"{self.name} {operation} returned {error.code}: {why}") from None

    def identity(self, session):
        record = self.home / ".khor/sessions" / session.replace("/", "-") / "host.json"
        host = json.loads(record.read_text())
        return tuple((host[key], process_start(host[key])) for key in ("host_pid", "child_pid"))

    def terminal_generation(self, session):
        return json.loads(self.cli("terminal", "read", session))["output"]["generation"]

    def resources(self):
        sample = self.api("_runtime_resources", method="GET")
        node = sample["node"]
        return dict(tasks=sample["tasks"], event_registrations=node["event_registrations"],
                    session_waiters=node["session_waiters"], directory_leases=node["directory_leases"],
                    terminal_views=sample["terminal"]["views"],
                    terminal_resources=sample["terminal"]["resources"],
                    chat_views=sample["chat"]["views"], chat_resources=sample["chat"]["resources"],
                    sync=node["sync"])


@contextmanager
def attachment(web, session, kind):
    lease = dict(id=session, lease=web.api("attachment_begin", id=session, kind=kind))
    try:
        if kind == "terminal":
            require(web.api("term_open", cols=100, rows=30, **lease) is None, "PTY attach failed")
            web.api("term_attach", **lease)
            web.api("term_ready", **lease)
        else:
            require(web.api("chat_open", **lease) is True, "ACP attach failed")
        yield lease
    finally:
        web.api("term_leave" if kind == "terminal" else "chat_leave", **lease)


def terminal_echo(web, lease, serial, recovering=False):
    left, right = "soak-echo-", str(serial)
    feed = web.api("term_stream", since=0, **lease)
    cursor = feed["seq"]
    marker = (left + right + "\r\n").encode()
    started = time.monotonic()
    next_probe = started
    probes = 0

    def echoed():
        nonlocal next_probe, probes
        feed = web.api("term_stream", since=cursor, **lease)
        require(not feed["gone"], "PTY ended before echo")
        if marker in base64.b64decode(feed["bytes"]):
            return dict(seconds=round(time.monotonic()-started, 3), probes=probes)
        now = time.monotonic()
        if feed["stall"] is None and now >= next_probe and (recovering or probes == 0):
            # Probe input has no side effects beyond printing the marker.
            web.api("term_key", keys=f"printf '%s%s\\n' {left} {right}\r", **lease)
            probes += 1
            next_probe = now + 4
        return None

    try:
        return measure.until(echoed, 100 if recovering else 25)
    except RuntimeError as error:
        raise RuntimeError(f"PTY probe {right} failed after {probes} inputs: {error}") from error


def agent_turn(web, lease, serial):
    started = time.monotonic()
    next_capture = started
    capture = None
    attempts = 0
    cursor = web.api("chat_poll", since=0, **lease)["next"]

    def host_ready():
        nonlocal cursor, next_capture, capture, attempts
        batch = web.api("chat_poll", since=cursor, **lease)
        require(not batch["gone"], "ACP ended during reconnect")
        cursor = batch["next"]
        if batch["stall"] is not None:
            return None
        for frame in batch["frames"]:
            if frame["kind"] == "captured" and frame["token"] == capture:
                if frame["result"]["kind"] == "available":
                    return cursor
                next_capture = time.monotonic()
        now = time.monotonic()
        if now >= next_capture:
            # A poll can see the old local pipe before it detects the break.
            # Only the owning host can answer this read-only history capture.
            capture = secrets.token_hex(16)
            web.api("chat_capture", id=lease["id"], lease=lease["lease"], token=capture)
            attempts += 1
            next_capture = now + 4
        return None

    cursor = measure.until(host_ready, 75)
    recovery = dict(seconds=round(time.monotonic()-started, 3), host_captures=attempts)
    web.api("chat_say", text=f"soak prompt {serial}", token=f"soak-prompt-{serial}", **lease)
    answered = set()
    observed = {}

    def turned():
        batch = web.api("chat_poll", since=cursor, **lease)
        observed.update(next=batch["next"], lost=batch["lost"], rejoining=batch["stall"] is not None,
                        frames=[frame["kind"] for frame in batch["frames"]])
        require(not batch["gone"], "ACP ended before turn receipt")
        for frame in batch["frames"]:
            if frame["kind"] == "elicit" and frame["ask"] not in answered:
                web.api("chat_respond", ask=frame["ask"],
                        response={"action": "accept", "content": {"count": 2}}, **lease)
                answered.add(frame["ask"])
            if frame["kind"] == "turn":
                require(answered and frame["stop"] == "EndTurn", "ACP turn did not complete")
                return True

    try:
        measure.until(turned, 25)
    except RuntimeError as error:
        raise RuntimeError(f"ACP probe {serial} failed (cursor={cursor}, last poll={observed}): {error}") from error
    return recovery


def slow_reader(web, large, small, sample):
    body = json.dumps({"machine": "", "path": str(large)}).encode()
    with socket.socket() as slow:
        slow.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4096)
        slow.settimeout(15)
        slow.connect(("127.0.0.1", int(web.address.rsplit(":", 1)[1])))
        slow.sendall((f"POST /api/read_text HTTP/1.1\r\nHost: {web.address}\r\n"
                      f"Authorization: Bearer {web.key}\r\nContent-Length: {len(body)}\r\n"
                      "Connection: close\r\n\r\n").encode() + body)
        header = bytearray()
        while not header.endswith(b"\r\n\r\n") and len(header) < 4096:
            chunk = slow.recv(1)
            require(chunk, "slow reader missed its HTTP response")
            header.extend(chunk)
        require(header.startswith(b"HTTP/1.1 200 "), "slow reader did not receive its document")

        def document_admitted():
            try:
                return web.api("read_text", machine="", path=str(small))["text"] == "ready\n"
            except RuntimeError as error:
                if "returned 503" in str(error):
                    return False
                raise

        require(not document_admitted(), "slow reader did not hold a document slot")
        start = time.monotonic()
        sample("slow_reader")
        measure.until(lambda: document_admitted() or None, 25)
        return round(time.monotonic() - start, 3)


def blackout(web, seconds):
    def tc(*args):
        subprocess.run(["tc", "qdisc", *args], check=True, timeout=5, capture_output=True)

    tc("replace", "dev", "lo", "root", "netem", "loss", "100%")
    started = time.monotonic()
    try:
        try:
            web.api("sessions", timeout=1, by="recent")
        except (OSError, urllib.error.URLError):
            pass
        else:
            raise RuntimeError("loopback traffic survived controlled blackout")
        time.sleep(max(0, seconds - (time.monotonic() - started)))
    finally:
        tc("del", "dev", "lo", "root")


def footprint(scratch, residents, identities, rows):
    tracked = {}
    for resident in residents:
        tracked[resident.keeper.pid] = ("keeper", resident.name)
        tracked[resident.pid] = ("node", resident.name)
        require(process_start(resident.pid) == resident.start, f"{resident.name} node changed")
    for session, (resident, expected) in identities.items():
        require(resident.identity(session) == expected, f"{session} host changed")
        tracked[expected[0][0]] = ("session_host", resident.name)
        tracked[expected[1][0]] = ("session_child", resident.name)

    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        pid = int(entry.name)
        try:
            stat = (entry / "stat").read_text().rsplit(")", 1)[1].split()
            if stat[0] == "Z" and stat[1] == "1" and pid not in tracked:
                try:
                    os.waitpid(pid, os.WNOHANG)
                except ChildProcessError:
                    pass
                continue
            executable = Path(os.readlink(entry / "exe"))
            if pid not in tracked and scratch not in executable.parents:
                continue
            mem = measure.fields(entry / "smaps_rollup")
            role, name = tracked.get(pid, ("helper", None))
            rows.append(dict(role=role, name=name, pid=pid, start=stat[19],
                             executable=executable.name, pss_kib=measure.number(mem, "Pss"),
                             anon_kib=measure.number(mem, "Pss_Anon"),
                             private_kib=measure.number(mem, "Private_Dirty"),
                             swap_kib=measure.number(mem, "Swap"), threads=int(stat[17]),
                             fds=len(list((entry / "fd").iterdir())),
                             cpu_ticks=int(stat[11]) + int(stat[12]),
                             child_cpu_ticks=int(stat[13]) + int(stat[14])))
        except (FileNotFoundError, ProcessLookupError, PermissionError):
            continue
    require(set(tracked) <= {row["pid"] for row in rows}, "missing persistent process in sample")


def allocated(root):
    seen = set()
    used = 0
    for directory, _, files in os.walk(root):
        for file in files:
            try:
                meta = os.lstat(Path(directory) / file)
            except FileNotFoundError:
                continue
            identity = meta.st_dev, meta.st_ino
            if identity not in seen:
                seen.add(identity)
                used += meta.st_blocks * 512
    return used


def summarize(samples, names, resident_counters=False):
    result = {}
    for name in names:
        def node_rows(phase=None):
            return [node for sample in samples if phase is None or sample["phase"] == phase
                    for node in sample["processes"] if node["role"] == "node" and node["name"] == name]

        before, after = node_rows("baseline"), node_rows("recovery")
        require(before and after, f"missing stable windows for {name}")
        first = statistics.median(row["pss_kib"] for row in before)
        last = statistics.median(row["pss_kib"] for row in after)
        windows = {}
        fields = ("fds", "threads", *RESIDENT_FIELDS) if resident_counters else ("fds", "threads")
        for field in fields:
            baseline_range = [min(row[field] for row in before), max(row[field] for row in before)]
            recovery_range = [min(row[field] for row in after), max(row[field] for row in after)]
            windows[field] = dict(baseline=baseline_range, recovery=recovery_range,
                                  within_baseline=(baseline_range[0] <= recovery_range[0] and
                                                   recovery_range[1] <= baseline_range[1]))
        result[name] = dict(before_pss_kib=first, after_pss_kib=last, delta_pss_kib=last-first,
                            peak_swap_kib=max(r["swap_kib"] for r in node_rows()),
                            samples=[len(before), len(after)], **windows)
        if resident_counters:
            final = after[-1]["sync"]
            clean = (final["reported_peers"] == len(names) - 1
                     and final["running_peers"] == final["failed_peers"] == 0
                     and final["pending_documents"] == final["apart_documents"] == 0)
            peak = max(row["sync"]["pending_documents"] for row in node_rows())
            result[name]["sync"] = dict(peak_reported_pending_documents=peak,
                                        final_recovery_observation=final, drained_in_recovery=clean)
    return result


def run(args, output):
    smoke = args.mode == "smoke"
    warmup, stable, exercise, period, interval = (
        (2, 6, 1, 1, 2) if smoke else (600, 7200, 244800, 600, 60)
    )
    outage = 50
    metadata = dict(mode=args.mode, warmup_s=warmup, stable_window_s=stable,
                    exercise_s=exercise, cycle_period_s=period, sample_interval_s=interval,
                    blackout_s=outage, pss_ceiling_kib=PSS_CEILING, disk_ceiling=DISK_CEILING,
                    resident_counters=args.require_resident_counters)
    samples = []
    with tempfile.TemporaryDirectory(prefix="khor-runtime-soak-") as directory, ExitStack() as stack:
        scratch = Path(directory)
        disk_roots = [scratch, output] if scratch.stat().st_dev != output.stat().st_dev else [scratch]

        def check_free_space():
            require(all(shutil.disk_usage(root).free >= 10 * 1024 * MIB for root in disk_roots),
                    "test disk is below 10 GiB free")

        check_free_space()
        program = Path(shutil.copy2(args.cli, scratch / "khor"))
        agent = Path(shutil.copy2(args.agent, scratch / "acp-stub"))
        if args.sidecars:
            sidecars = [Path(shutil.copy2(args.cli.parent / name, scratch / name))
                        for name in ("khor-server", "khor-session-host")]
            metadata["sidecar_sha256"] = {path.name: measure.digest(path) for path in sidecars}
        metadata["cli_sha256"] = measure.digest(program)
        metadata["agent_sha256"] = measure.digest(agent)
        metadata["clock_ticks"] = os.sysconf("SC_CLK_TCK")
        metadata["build"] = json.loads(subprocess.check_output([str(program), "_release_info"], timeout=12))
        (output / "build.json").write_text(json.dumps(metadata, indent=2) + "\n")
        relay_log = output / "relay.log"
        relay_process = stack.enter_context(process(program, "relay", "--dev", "--bind", "127.0.0.1:0",
                                                    "--state", str(scratch / "relay"), log=relay_log))

        def relay_address():
            require(relay_process.poll() is None, "isolated relay exited")
            match = re.search(r"http://127\.0\.0\.1:[0-9]+", relay_log.read_text())
            return match[0] if match else None

        relay = measure.until(relay_address, 15)
        residents = [Resident(stack, program, scratch, name, relay, output)
                     for name in ("alpha", "beta", "gamma", "delta")]
        web, beta, gamma, delta = residents
        if args.expect_node_server:
            require(all(node.executable == "khor-server" for node in residents), "missing node sidecar")
        for node in residents[1:]:
            node.cli("pair", "-", input=web.cli("invite") + "\n")
        peers = {node.name for node in residents[1:]}
        measure.until(lambda: (peers <= {device["name"] for device in web.api("devices")}) or None, 35)

        def shell(home, token):
            return web.api("open_shell", timeout=35, machine=home.name, cwd=str(home.home), command="",
                           title=token, token=token)

        def acp(home):
            wrapper = home.home / "fixture-provider"
            wrapper.write_text(f"#!/bin/sh\nexec '{agent}' --extended --unique-session\n")
            wrapper.chmod(0o700)
            home.cli("agents", "add", "fixture", str(wrapper))
            report = web.api("khor_agent", timeout=35, action="manage", machine=home.name, payload={
                "operation": "acp_open", "cwd": str(home.home), "agent": "fixture",
                "title": "soak-agent-" + home.name, "token": "soak-agent-token-" + home.name,
                "environment": {},
            })
            return report["data"]["session"]

        live_terminal = [(beta, shell(beta, "soak-base-pty-beta")),
                         (delta, shell(delta, "soak-base-pty-delta"))]
        live_chat = [(gamma, acp(gamma)), (delta, acp(delta))]
        identities = {session: (node, measure.until(lambda: node.identity(session), 30))
                      for node, session in live_terminal + live_chat}
        generations = {session: node.terminal_generation(session) for node, session in live_terminal}
        large = web.home / "slow-reader.txt"
        with large.open("wb") as file:
            for _ in range(12):
                file.write(b"s" * MIB)
        small = web.home / "small-reader.txt"
        small.write_text("ready\n")
        epoch = time.monotonic()
        rows = stack.enter_context((output / "samples.jsonl").open("w"))
        events = stack.enter_context((output / "cycles.jsonl").open("w"))
        residents_by_name = {node.name: node for node in residents}

        def sample(phase):
            row = dict(phase=phase, elapsed_s=round(time.monotonic()-epoch, 3),
                       processes=[], disk_bytes=allocated(scratch) + allocated(output))
            try:
                footprint(scratch, residents, identities, row["processes"])
                row["pss_total_kib"] = sum(p["pss_kib"] for p in row["processes"])
                require(row["pss_total_kib"] <= PSS_CEILING,
                        f"test processes exceeded {PSS_CEILING / 1024:g} MiB of PSS")
                require(row["disk_bytes"] <= DISK_CEILING, "test scratch exceeded 6 GiB")
                check_free_space()
                if args.require_resident_counters:
                    for process in row["processes"]:
                        if process["role"] == "node":
                            process.update(residents_by_name[process["name"]].resources())
                            if process["name"] == web.name and phase in ("slow_reader", "views_closed"):
                                views = 2 if phase == "slow_reader" else 0
                                require(all(process[key] == views for key in (
                                    "terminal_views", "terminal_resources", "chat_views", "chat_resources",
                                )), f"Web leases or shared resources are incorrect during {phase}")
            except Exception as error:
                row["failure"] = str(error)
                raise
            finally:
                measure.emit(rows, row)
            samples.append(row)

        def observe(phase, duration):
            end = time.monotonic() + duration
            while time.monotonic() < end:
                sample(phase)
                time.sleep(max(0, min(interval, end-time.monotonic())))

        def cycle(index):
            started = time.monotonic()
            with ExitStack() as open_views:
                terms = [open_views.enter_context(attachment(web, sid, "terminal"))
                         for _, sid in live_terminal]
                chats = [open_views.enter_context(attachment(web, sid, "chat"))
                         for _, sid in live_chat]
                wait = slow_reader(web, large, small, sample)
                blackout(web, outage)
                terminal_recovery = [terminal_echo(web, lease, f"{index}-{n}", recovering=True)
                                     for n, lease in enumerate(terms)]
                measure.emit(events, dict(cycle=index, phase="pty_recovered",
                                          terminal_recovery=terminal_recovery))
                acp_recovery = [agent_turn(web, chat, f"{index}-{n}")
                                for n, chat in enumerate(chats)]
            if args.require_resident_counters:
                sample("views_closed")
            for node, session in live_terminal:
                require(node.terminal_generation(session) == generations[session],
                        "PTY generation changed after the network recovered")
            extra = shell(beta, f"soak-temporary-pty-{index}")
            try:
                host_pid, host_start = measure.until(lambda: beta.identity(extra), 15)[0]
                with attachment(web, extra, "terminal") as lease:
                    terminal_echo(web, lease, f"temporary-{index}")
            finally:
                web.api("close_session", id=extra)

            def host_reaped():
                try:
                    stat = (Path("/proc") / str(host_pid) / "stat").read_text().rsplit(")", 1)[1].split()
                except FileNotFoundError:
                    return True
                return (stat[0] == "Z" or stat[19] != host_start) or None

            measure.until(host_reaped, 25)
            title = f"soak-sync-{index}"
            beta.api("rename_session", id=live_terminal[0][1], title=title)
            synced = time.monotonic()
            for node in (web, gamma, delta):
                measure.until(lambda: any(row["id"] == live_terminal[0][1] and row["title"] == title
                                          for row in node.api("sessions", by="recent")) or None, 55)
            measure.emit(events, dict(cycle=index, phase="complete", slow_reader_release_s=wait,
                                      blackout_s=outage, terminal_recovery=terminal_recovery,
                                      acp_recovery=acp_recovery,
                                      sync_s=round(time.monotonic()-synced, 3), temporary_host_exited=True,
                                      cycle_s=round(time.monotonic()-started, 3)))

        observe("warmup", warmup)
        observe("baseline", stable)
        end = time.monotonic() + exercise
        index = 0
        while time.monotonic() < end:
            next_cycle = time.monotonic() + period
            sample("exercise")
            cycle(index)
            index += 1
            observe("exercise", max(0, min(next_cycle, end) - time.monotonic()))
        observe("recovery", stable)
        report = summarize(samples, [node.name for node in residents], args.require_resident_counters)
        scope = "resident-process-and-functional" if args.require_resident_counters else "process-and-functional"
        (output / "summary.json").write_text(json.dumps(dict(
            mode=args.mode, cycle_count=index, nodes=report, scope=scope,
            internal_task_and_subscription_counts=args.require_resident_counters,
        ), indent=2) + "\n")
        require(smoke or all(node["delta_pss_kib"] <= 32 * 1024 for node in report.values()),
                "stable node PSS increased by more than 32 MiB")
        stable_fields = ("fds", "threads", *RESIDENT_FIELDS) if args.require_resident_counters else ("fds", "threads")
        require(smoke or all(node[field]["within_baseline"]
                             for node in report.values() for field in stable_fields),
                "stable process or resident counts did not return to the baseline range")
        if args.require_resident_counters:
            require(smoke or all(node["sync"]["drained_in_recovery"] for node in report.values()),
                    "sync backlog did not clear with reports from every peer during recovery")
        for home, sid in live_chat + live_terminal:
            home.api("close_session", id=sid)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("agent", type=Path, help="the acp-stub fixture binary")
    parser.add_argument("output", type=Path)
    parser.add_argument("--mode", required=True, choices=("smoke", "72h"))
    parser.add_argument("--sidecars", action="store_true", help="stage the sibling node and host")
    parser.add_argument("--expect-node-server", action="store_true")
    parser.add_argument("--require-resident-counters", action="store_true")
    args = parser.parse_args()
    private = (os.getpid() == 1 and Path("/proc/self").resolve().name == "1"
               and {name for _, name in socket.if_nameindex()} == {"lo"})
    if not private:
        parser.error("run as PID 1 in an isolated Linux PID and loopback-only network namespace")
    args.cli = args.cli.resolve(strict=True)
    args.agent = args.agent.resolve(strict=True)
    args.output = args.output.resolve()
    args.output.mkdir(mode=0o700)
    (args.output / "status.json").write_text(json.dumps({"state": "running", "mode": args.mode}) + "\n")
    signal.signal(signal.SIGTERM, measure.stop)
    try:
        run(args, args.output)
    except (Exception, SystemExit) as error:
        (args.output / "status.json").write_text(json.dumps({"state": "failed", "reason": str(error)}) + "\n")
        raise
    (args.output / "status.json").write_text(json.dumps({"state": "complete", "mode": args.mode}) + "\n")


if __name__ == "__main__":
    main()
