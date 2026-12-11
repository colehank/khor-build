#!/usr/bin/env python3
"""Measure a staged Linux CLI with a fresh home inside a loopback-only network namespace."""

import argparse
import base64
import concurrent.futures
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import signal
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
import uuid


def run(program, home, port, output, env, warmup, seconds, interval, idle_only, occupied,
        expected_node=None, restart_node=False, web_off=False, network="loopback",
        pty_capacity=False, expect_keeper=False):
    def cli(*args):
        return subprocess.run([str(program), *args], cwd=home, env=env, check=True,
                              capture_output=True, text=True, timeout=30).stdout.strip()

    web_expected = not (occupied or web_off)
    metadata = json.loads(cli("_release_info"))
    metadata.update(kernel=platform.release(), cpus=os.cpu_count(),
                    executable_sha256=digest(program), web_port=port,
                    warmup_seconds=warmup, phase_seconds=seconds,
                    interval_seconds=interval, web_expected=web_expected,
                    network=network,
                    web_mode="off" if web_off else "lan", web_port_occupied=occupied,
                    allocator_profile="jemalloc" if "MALLOC_CONF" in env else None,
                    expected_node=expected_node, expect_keeper=expect_keeper,
                    restart_node=restart_node, pty_capacity=pty_capacity)
    (output / "build.json").write_text(json.dumps(metadata, indent=2) + "\n")
    endpoint = home / ".khor/endpoint.json"
    scratch = program.parent
    sessions = []
    elapsed_from = time.monotonic()
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with (output / "serve.log").open("w") as log, (output / "samples.jsonl").open("w") as rows:
        keeper = subprocess.Popen([str(program), "serve"], env=env, cwd=home,
                                  stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        try:
            def ready(previous=None):
                if keeper.poll() is not None:
                    raise RuntimeError("keeper exited before readiness")
                if not endpoint.exists():
                    return None
                info = json.loads(endpoint.read_text())
                if web_off:
                    state = info.get("web", {}).get("state")
                    if state == "starting":
                        return None
                    if state != "disabled":
                        raise RuntimeError("the resident did not report Web disabled")
                pid = info["pid"]
                if pid == previous:
                    return None
                executable = Path(os.readlink(f"/proc/{pid}/exe"))
                if scratch not in executable.parents:
                    raise RuntimeError("node executable is outside the private test directory")
                if expected_node and executable.name != expected_node:
                    raise RuntimeError(f"keeper launched {executable.name}, expected {expected_node}")
                if expect_keeper:
                    supervisor = Path(os.readlink(f"/proc/{keeper.pid}/exe"))
                    registered = int((home / ".khor/serve.pid").read_text())
                    node_parent = int(Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[1])
                    if (supervisor.name != "khor-keeper"
                            or supervisor.parent.parent != scratch / "runtime-keepers"
                            or registered != keeper.pid or node_parent != keeper.pid):
                        raise RuntimeError("expected the registered embedded keeper to supervise the node")
                with socket.socket() as probe:
                    if probe.connect_ex(("127.0.0.1", info["ipc_port"])) != 0:
                        return None
                return pid

            node = until(ready, 30)

            def api(verb, **args):
                key = (home / ".khor/web.key").read_text().strip()
                request = urllib.request.Request(
                    f"http://127.0.0.1:{port}/api/{verb}", json.dumps(args).encode(),
                    {"Authorization": f"Bearer {key}", "Content-Type": "application/json"},
                )
                try:
                    with opener.open(request, timeout=8) as response:
                        return json.load(response)
                except urllib.error.HTTPError as error:
                    reason = error.read(1024).decode(errors="replace").replace(key, "[redacted]")
                    raise RuntimeError(f"Web {verb} returned {error.code}: {reason}") from None

            if web_expected:
                until(lambda: api("sessions", by="recent"), 10, accept_empty=True)
            elif web_off:
                if (home / ".khor/web.key").exists():
                    raise RuntimeError("the disabled Web interface created a key")
                with socket.socket() as probe:
                    if probe.connect_ex(("127.0.0.1", port)) == 0:
                        raise RuntimeError("the disabled Web interface opened its port")

            def sample(phase, expected_hosts=None):
                processes = collect(scratch, keeper.pid, node)
                if expect_keeper and not any(p["role"] == "keeper" and p["executable"] == "khor-keeper"
                                             for p in processes):
                    raise RuntimeError("embedded keeper disappeared during sampling")
                emit(rows, dict(phase=phase, elapsed_s=round(time.monotonic()-elapsed_from, 3),
                                processes=processes))
                if not any(p["role"] == "node" for p in processes):
                    raise RuntimeError("node PID disappeared")
                if expected_hosts is not None:
                    hosts = sum(p["role"] == "session_host" for p in processes)
                    if hosts != expected_hosts:
                        raise RuntimeError(f"{phase}: found {hosts} session hosts, expected {expected_hosts}")
                if sum(p["pss_kib"] for p in processes) > 512 * 1024:
                    raise RuntimeError("test process PSS exceeded the 512 MiB stop threshold")

            def observe(phase, duration, workload=None, expected_hosts=None):
                end = time.monotonic() + duration
                deadline = time.monotonic()
                while time.monotonic() < end:
                    sample(phase, expected_hosts)
                    if workload:
                        workload()
                    deadline += interval
                    time.sleep(max(0, min(end, deadline) - time.monotonic()))

            def open_session():
                session = cli("open", "-d", "--title", "runtime-baseline")
                if not re.fullmatch(r"shell/[a-zA-Z0-9._-]+", session):
                    raise RuntimeError("unexpected detached session identity")
                sessions.append(session)
                return session

            def begin_attachment(session):
                return dict(id=session, lease=api("attachment_begin", id=session, kind="terminal"))

            def attach(lease):
                miss = api("term_open", cols=100, rows=30, **lease)
                if miss is not None:
                    raise RuntimeError(f"could not attach an isolated terminal: {miss}")
                api("term_attach", **lease)
                api("term_ready", **lease)

            def close_sessions(receipts=None):
                for number_closed, session in enumerate(sessions, start=1):
                    cli("close", session)
                    if receipts is not None:
                        emit(receipts, dict(closed=number_closed,
                                            elapsed_s=round(time.monotonic() - elapsed_from, 3)))
                sessions.clear()

            observe("warmup", warmup)
            observe("idle", seconds)
            if idle_only:
                return

            if pty_capacity:
                def live_pty(session):
                    record = home / ".khor/sessions" / session.replace("/", "-") / "host.json"
                    info = json.loads(record.read_text())
                    host, child = info["host_pid"], info["child_pid"]
                    if not host or not child:
                        return None
                    link = os.readlink(f"/proc/{child}/fd/0")
                    if not link.startswith("/dev/pts/"):
                        raise RuntimeError("terminal child is not attached to a PTY")
                    return host, child

                def hosts_drained():
                    processes = collect(scratch, keeper.pid, node)
                    if not any(p["role"] == "session_host" for p in processes):
                        return True

                with (output / "capacity.jsonl").open("w") as creation:
                    for count in (1, 10, 50):
                        while len(sessions) < count:
                            started = time.monotonic()
                            session = open_session()
                            lease = begin_attachment(session)
                            attach(lease)
                            host, child = until(lambda: live_pty(session), 10)
                            emit(creation, dict(count=len(sessions), host_pid=host, child_pid=child,
                                                created_ms=round((time.monotonic() - started) * 1000, 3)))
                            api("term_leave", **lease)
                            sample("pty_creation", len(sessions))
                        observe(f"idle_pty_{count}", seconds, expected_hosts=count)
                with (output / "closure.jsonl").open("w") as closure:
                    close_sessions(closure)
                until(hosts_drained, 20)
                observe("recovery", seconds, expected_hosts=0)
                return

            observe("machine_details", seconds, lambda: api("load", machine="", top=200))
            for _ in range(4):
                open_session()

            if restart_node:
                def listed_sessions():
                    listed = api("sessions", by="recent")
                    return listed if set(sessions) <= {row["id"] for row in listed} else None

                devices = api("devices")
                if len(devices) != 1 or not devices[0]["me"] or devices[0]["name"] != env["KHOR_NAME"]:
                    raise RuntimeError(f"unexpected devices in the isolated node: {devices}")
                until(listed_sessions, 8)
                if json.loads(endpoint.read_text()).get("face_session_edits"):
                    api("rename_session", id=sessions[0], title="runtime-edit-confirmed")
                    api("pin_session", id=sessions[0], on=True)

                    def confirmed_edit():
                        for row in api("sessions", by="recent"):
                            if row["id"] == sessions[0]:
                                if row["title"] == "runtime-edit-confirmed" and row["pinned"]:
                                    return row
                        return None

                    until(confirmed_edit, 8)
                else:
                    confirmed_edit = None

                def identities():
                    records = []
                    for session in sessions:
                        record = home / ".khor/sessions" / session.replace("/", "-") / "host.json"
                        info = json.loads(record.read_text())
                        host, child = info["host_pid"], info["child_pid"]
                        executable = Path(os.readlink(f"/proc/{host}/exe"))
                        if scratch not in executable.parents or executable.name != "khor-session-host":
                            raise RuntimeError("session is not owned by the staged session host")
                        if not Path(f"/proc/{child}").exists():
                            raise RuntimeError("terminal child disappeared")
                        terminal = json.loads(cli("terminal", "read", session))
                        records.append((session, host, child, terminal["output"]["generation"]))
                    return records

                before = identities()
                old_node = node
                # Both the PID namespace and the image path are our isolated fixture.
                os.kill(old_node, signal.SIGKILL)
                node = until(lambda: ready(old_node), 30)
                until(listed_sessions, 10)
                if confirmed_edit:
                    until(confirmed_edit, 8)
                after = identities()
                if before != after:
                    raise RuntimeError("a durable terminal identity changed after node restart")
                (output / "restart.json").write_text(
                    json.dumps(dict(old_node=old_node, new_node=node, terminals=after), indent=2) + "\n"
                )

                command = json.loads(cli("exec", "--on", env["KHOR_NAME"], "--request", uuid.uuid4().hex,
                                         "--command", "printf node-worker", "--cwd", str(home)))
                task = command["task"]["id"]

                def completed_command():
                    reply = json.loads(cli("execution", "read", "--on", env["KHOR_NAME"], task))
                    if reply["task"]["phase"] not in ("starting", "running"):
                        return reply
                    return None

                receipt = until(completed_command, 15)
                if (receipt["task"]["phase"] != "completed" or receipt["task"]["exit"] != 0
                        or base64.b64decode(receipt["stdout"]["bytes"]) != b"node-worker"):
                    raise RuntimeError(f"the restarted resident could not run a command task: {receipt}")

            leases = [begin_attachment(session) for session in sessions]
            for lease in leases:
                attach(lease)

            def echo(lease):
                since = api("term_stream", since=0, **lease)["seq"]
                nonce = uuid.uuid4().hex
                start = time.monotonic()
                api("term_key", keys="printf '%s%s\\n' KhorProbe " + nonce + "\r", **lease)
                target = ("KhorProbe" + nonce).encode()
                tail = b""
                deadline = start + 5
                while time.monotonic() < deadline:
                    reply = api("term_stream", since=since, **lease)
                    since = reply["seq"]
                    tail += base64.b64decode(reply["bytes"])
                    if target in tail:
                        return round(1000 * (time.monotonic() - start), 3)
                    tail = tail[-len(target):]
                    time.sleep(0.01)
                raise RuntimeError("terminal echo did not arrive")

            with (output / "echo.jsonl").open("w") as echoes:
                with concurrent.futures.ThreadPoolExecutor(max_workers=5) as clients:
                    def traffic():
                        listing = clients.submit(api, "sessions", by="recent")
                        emit(echoes, list(clients.map(echo, leases)))
                        listing.result()

                    observe("four_terminals", seconds, traffic)
            for lease in leases:
                api("term_leave", **lease)
            close_sessions()
            observe("recovery", seconds)
        finally:
            try:
                cli("quit")
            finally:
                try:
                    keeper.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    keeper.terminate()
                    keeper.wait(timeout=10)


def until(probe, seconds, accept_empty=False):
    end = time.monotonic() + seconds
    last = None
    while time.monotonic() < end:
        try:
            value = probe()
            if value is not None or accept_empty:
                return value
        except (OSError, ValueError) as error:
            last = error
        time.sleep(0.1)
    raise RuntimeError("readiness timed out") from last


def emit(file, value):
    file.write(json.dumps(value, separators=(",", ":")) + "\n")
    file.flush()


def digest(path):
    result = hashlib.sha256()
    with path.open("rb") as file:
        for block in iter(lambda: file.read(1024 * 1024), b""):
            result.update(block)
    return result.hexdigest()


def collect(scratch, keeper, node):
    rows = []
    clock_ticks = os.sysconf("SC_CLK_TCK")
    for proc in Path("/proc").iterdir():
        if not proc.name.isdigit():
            continue
        pid = int(proc.name)
        try:
            status = fields(proc / "status")
            if pid not in (keeper, node) and not status["Name"].startswith("khor"):
                continue
            executable = Path(os.readlink(proc / "exe"))
            if scratch not in executable.parents:
                continue
            argv = (proc / "cmdline").read_bytes().split(b"\0")
            if pid == keeper:
                role = "keeper"
            elif pid == node:
                role = "node"
            elif any(arg in (b"_host", b"_ghost") for arg in argv[1:]):
                role = "session_host"
            else:
                role = "helper"
            memory = fields(proc / "smaps_rollup")
            stat = (proc / "stat").read_text().rsplit(")", 1)[1].split()
            rows.append(dict(pid=pid, role=role, executable=executable.name,
                             pss_kib=number(memory, "Pss"),
                             pss_anon_kib=number(memory, "Pss_Anon") if "Pss_Anon" in memory else None,
                             pss_file_kib=number(memory, "Pss_File") if "Pss_File" in memory else None,
                             rss_kib=number(memory, "Rss"), swap_kib=number(memory, "Swap"),
                             private_kib=number(memory, "Private_Dirty")+number(memory, "Private_Clean"),
                             cpu_s=(int(stat[11])+int(stat[12])) / clock_ticks,
                             reaped_children_cpu_s=(int(stat[13])+int(stat[14])) / clock_ticks,
                             threads=number(status, "Threads"), fds=len(list((proc / "fd").iterdir()))))
        except (FileNotFoundError, ProcessLookupError, PermissionError):
            continue
    return rows


def fields(path):
    return dict((key, value.strip()) for key, value in
                (line.split(":", 1) for line in path.read_text().splitlines() if ":" in line))


def number(fields_by_name, name):
    return int(fields_by_name.get(name, "0").split()[0])


def stop(signum, _frame):
    raise SystemExit(128 + signum)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--sidecar", type=Path)
    parser.add_argument("--node-server", type=Path, help="stage the node server beside the CLI")
    parser.add_argument("--expect-node-server", action="store_true",
                        help="require khor-server to own the ready endpoint")
    parser.add_argument("--expect-keeper", action="store_true",
                        help="require the registered embedded khor-keeper and its split resident")
    parser.add_argument("--restart-node", action="store_true",
                        help="crash the isolated machine node and resume live terminals")
    parser.add_argument("--jemalloc", type=Path, help="profile the staged CLI with this libjemalloc")
    parser.add_argument("--warmup", type=float, default=600)
    parser.add_argument("--seconds", type=float, default=1800)
    parser.add_argument("--interval", type=float, default=5)
    parser.add_argument("--network", choices=("loopback", "default-relays"), default="loopback",
                        help="use a loopback relay address or exercise default relay retries offline")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--idle-only", action="store_true")
    mode.add_argument("--occupied-web-port", action="store_true")
    mode.add_argument("--web-off", action="store_true",
                      help="measure idle resources with the resident's Web listener disabled")
    mode.add_argument("--pty-capacity", action="store_true",
                      help="measure the time to open a PTY and memory with 1, 10, and 50 detached PTYs")
    args = parser.parse_args()
    idle_only = args.idle_only or args.occupied_web_port or args.web_off
    if args.restart_node and (idle_only or args.pty_capacity):
        parser.error("--restart-node requires the default terminal and Web workload")
    if args.warmup < 0 or args.seconds <= 0 or args.interval <= 0:
        parser.error("sampling durations must be positive and warmup must be nonnegative")
    isolated = (platform.system() == "Linux" and os.getpid() == 1
                and {name for _, name in socket.if_nameindex()} == {"lo"}
                and Path("/proc/self").resolve().name == "1")
    if not isolated:
        parser.error("run as PID 1 in a Linux PID namespace with private proc and loopback only")
    signal.signal(signal.SIGTERM, stop)
    args.output = args.output.resolve()
    if args.jemalloc and "," in str(args.output):
        parser.error("jemalloc profile paths cannot contain commas")
    args.output.mkdir(mode=0o700)
    with tempfile.TemporaryDirectory(prefix="khor-runtime-baseline-") as directory:
        scratch = Path(directory)
        program = Path(shutil.copy2(args.cli.resolve(strict=True), scratch / "khor"))
        if args.sidecar:
            shutil.copy2(args.sidecar, scratch / args.sidecar.name)
        if args.node_server:
            shutil.copy2(args.node_server, scratch / "khor-server")
        home = scratch / "home"
        (home / ".khor").mkdir(parents=True)
        if args.network == "loopback":
            # Old and new nodes require an entry for legacy only_mine to take effect.
            (home / ".khor/relays.json").write_text(json.dumps({
                "relays": [{"url": "http://127.0.0.1:1"}], "only_mine": True,
            }))
        with socket.socket() as reserved:
            reserved.bind(("0.0.0.0", 0))
            port = reserved.getsockname()[1]
            if args.occupied_web_port:
                reserved.listen()
            else:
                reserved.close()
            env = dict(HOME=str(home), KHOR_HOME=str(home),
                       KHOR_RUNTIME_DIR=str(scratch / "runtime"), KHOR_WEB_PORT=str(port),
                       KHOR_NAME="runtime-baseline", KHOR_NO_MDNS="1", KHOR_SHELL="/bin/sh",
                       SHELL="/bin/sh", PATH=os.defpath, LC_ALL="C")
            if args.web_off:
                env["KHOR_WEB_MODE"] = "off"
            if args.jemalloc:
                env["LD_PRELOAD"] = str(args.jemalloc.resolve(strict=True))
                env["MALLOC_CONF"] = (
                    f"abort_conf:true,prof:true,lg_prof_sample:19,lg_prof_interval:28,"
                    f"prof_prefix:{args.output / 'heap'}"
                )
            run(program, home, port, args.output, env, args.warmup, args.seconds,
                args.interval, idle_only, args.occupied_web_port,
                "khor-server" if args.node_server or args.expect_node_server or args.expect_keeper else None,
                args.restart_node, args.web_off, args.network, args.pty_capacity, args.expect_keeper)


if __name__ == "__main__":
    main()
