"""Exercise detached terminals from a staged or standalone CLI in an isolated home."""

import argparse
from contextlib import contextmanager, nullcontext
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import socket
import subprocess
import sys
import tempfile
import time


def stage(directory, cli, sidecar, node_server=None):
    directory.mkdir()
    program = directory / cli.name
    shutil.copy2(cli, program)
    for helper in (sidecar, node_server):
        if helper is not None:
            target = directory / helper.name
            if target.exists():
                raise ValueError(f"Programs have the same installation name: {helper.name}")
            shutil.copy2(helper, target)
    return program


def process_image(pid):
    if os.name == "nt":
        exe = subprocess.check_output(["powershell.exe", "-NoProfile", "-Command",
                                       f"(Get-Process -Id {int(pid)}).Path"], text=True).strip()
    elif sys.platform == "darwin":
        exe = subprocess.check_output(["ps", "-ww", "-p", str(pid), "-o", "comm="],
                                      text=True).strip()
    else:
        exe = os.readlink(f"/proc/{pid}/exe")
    return Path(exe).resolve(strict=True)


def unix_process_receipt(pid):
    if sys.platform.startswith("linux"):
        started = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[19]
    else:
        started = subprocess.check_output(["ps", "-p", str(pid), "-o", "lstart="], text=True).strip()
    if not started:
        raise RuntimeError(f"No start time for process {pid}")
    return {"pid": pid, "start": started, "image": str(process_image(pid))}


def digest(program):
    hasher = hashlib.sha256()
    with program.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            hasher.update(block)
    return hasher.digest()


@contextmanager
def keeper(scratch, home, initial, environment, *, expect_node_server=False, expect_keeper=False, transitions=None):
    # The deployment's stable launcher path is the one watched by the keeper.
    entry = scratch / "selected"
    entry.mkdir()
    pointer = entry / initial.name
    pointer.symlink_to(initial)
    # Legacy launchers look next to the watched link for their host.
    for helper in initial.parent.iterdir():
        if helper != initial:
            os.link(helper, entry / helper.name)
    node = None

    def await_resident(binary, use_node_server, use_light_keeper):
        nonlocal node
        receipt = home / ".khor/endpoint.json"
        expected = None if use_node_server else digest(binary)
        node_store = scratch / "runtime-node-servers"
        deadline = time.monotonic() + 75
        while time.monotonic() < deadline:
            if supervisor.poll() is not None:
                raise RuntimeError(f"keeper exited with status {supervisor.returncode}")
            try:
                endpoint = json.loads(receipt.read_text())
                pid, port = endpoint["pid"], endpoint["ipc_port"]
                if pid != node:
                    with socket.create_connection(("127.0.0.1", port), timeout=0.25):
                        pass
                    image = process_image(pid)
                    if use_node_server:
                        matches = image.name == "khor-server" and image.parent.parent == node_store
                    else:
                        matches = digest(image) == expected
                    if matches:
                        if use_light_keeper:
                            registered = int((home / ".khor/serve.pid").read_text())
                            keeper_image = process_image(supervisor.pid)
                            if (registered != supervisor.pid
                                    or keeper_image.name != "khor-keeper"
                                    or keeper_image.parent.parent != scratch / "runtime-keepers"):
                                raise RuntimeError(f"expected the embedded khor-keeper, found {keeper_image}")
                        if transitions is not None:
                            transitions.append({"selection": str(binary), "resident": unix_process_receipt(pid),
                                                "keeper": unix_process_receipt(supervisor.pid)})
                        node = pid
                        return
            except (OSError, ValueError, subprocess.CalledProcessError):
                pass
            time.sleep(0.25)
        raise RuntimeError(f"keeper did not start {binary.parent.name}")

    def switch(binary, *, use_node_server=False, use_light_keeper=False):
        select(binary)
        await_resident(binary, use_node_server, use_light_keeper)

    def select(binary):
        pending = entry / "next"
        pending.symlink_to(binary)
        pending.replace(pointer)

    def reject_invalid_candidate():
        invalid = entry / "invalid-candidate"
        markers = [binary.with_name(binary.name + ".rejected") for binary in (pointer, invalid)]
        invalid.write_text('#!/bin/sh\n: > "$0.rejected"\nexit 42\n', encoding="utf-8")
        invalid.chmod(0o700)
        select(invalid)
        try:
            deadline = time.monotonic() + 20
            while time.monotonic() < deadline and not any(marker.exists() for marker in markers):
                if supervisor.poll() is not None:
                    raise RuntimeError("keeper exited while preparing an invalid candidate")
                time.sleep(0.2)
            if not any(marker.is_file() for marker in markers):
                raise RuntimeError("keeper did not inspect the invalid candidate")
            # Leave the invalid candidate selected across another watch interval.
            time.sleep(2.5)
            endpoint = json.loads((home / ".khor/endpoint.json").read_text())
            assert endpoint["pid"] == node
            assert supervisor.poll() is None
            with socket.create_connection(("127.0.0.1", endpoint["ipc_port"]), timeout=2):
                pass
            print("The keeper inspected and rejected the invalid candidate while the same node served.")
        finally:
            select(initial)

    with socket.socket() as reserved, tempfile.TemporaryFile() as log:
        reserved.bind(("0.0.0.0", 0))
        reserved.listen()
        env = dict(environment, KHOR_INSTALL_SOURCE=str(pointer),
                   KHOR_WEB_PORT=str(reserved.getsockname()[1]))
        supervisor = subprocess.Popen([str(initial), "serve"], cwd=scratch, env=env,
                                      stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        try:
            await_resident(initial, expect_node_server, expect_keeper)
            if expect_keeper:
                reject_invalid_candidate()
            yield switch
        except Exception:
            log.seek(0)
            sys.stderr.write(log.read().decode(errors="replace")[-8000:])
            raise
        finally:
            if supervisor.poll() is None:
                supervisor.terminate()
                supervisor.wait(timeout=20)


def check(cli, sidecar, acp, previous_cli=None, previous_sidecar=None, supervised=False,
          node_server=None, expect_node_server=False, *, previous_inline_host=False, expect_keeper=False,
          transition_receipt=None):
    cleanup = {"ignore_cleanup_errors": True} if os.name == "nt" else {}
    with tempfile.TemporaryDirectory(prefix="khor-session-host-", **cleanup) as tmp:
        scratch = Path(tmp).resolve()
        program = stage(scratch / "bin", cli, sidecar, node_server)
        previous = stage(scratch / "previous", previous_cli, previous_sidecar) if previous_cli else None
        home = scratch / "home"
        (home / ".khor").mkdir(parents=True)
        (home / ".khor/relays.json").write_text('{"relays":[],"only_mine":true}', encoding="utf-8")
        runtime = scratch / "runtime"
        if os.name != "nt":
            runtime.mkdir(mode=0o700)
            (runtime / "owner").write_bytes(b"khor-runtime-v1\n")
            if not (supervised or expect_node_server):
                with (runtime / "fixture-legacy-cache").open("wb") as fixture:
                    fixture.truncate(4 * 1024**3)
        environment = dict(os.environ, HOME=str(home), USERPROFILE=str(home),
                           KHOR_HOME=str(home), KHOR_RUNTIME_DIR=str(runtime),
                           KHOR_NO_MDNS="1", KHOR_NAME="session-host-check")
        for key in ("KHOR_RUNTIME_INSTALL_SOURCE", "KHOR_INSTALL_SOURCE", "KHOR_SHIELD_FROM",
                    "KHOR_SESSION", "KHOR_SHELL_LOGIN", "ENV", "ZDOTDIR"):
            environment.pop(key, None)
        environment["KHOR_SHELL"] = (str(Path(os.environ["SystemRoot"]) / "System32/cmd.exe")
                                     if os.name == "nt" else "/bin/sh")
        sessions = []
        transitions = [] if transition_receipt is not None else None

        def session_receipts(selected):
            observed = {}
            for session in selected:
                pid, child_pid, _, _ = host(session)
                observed[session] = {"host": unix_process_receipt(pid), "child": unix_process_receipt(child_pid)}
            return observed

        def invoke(*args, binary=program, check=True):
            result = subprocess.run([str(binary), *args], cwd=scratch, env=environment,
                                    capture_output=True, text=True, timeout=90)
            if check and result.returncode:
                raise RuntimeError(f"{args[0]} via {binary.parent.name} failed: {result.stderr}")
            return result.stdout.strip()

        def create(binary, kind, title):
            args = ("-d", "--title", title)
            if kind == "tui":
                # Older GUI hosts joined argv and parsed it again as shell words.
                executable = shlex.quote(str(fixture)) if binary == previous else str(fixture)
                args = ("--gui", "--title", title, "--", executable, "--unique-session")
            session = invoke("open", *args, binary=binary)
            if not re.fullmatch(rf"{kind}/[A-Za-z0-9._-]+", session):
                raise ValueError(f"Unexpected detached session ID: {session}")
            sessions.append((binary, session))
            return session

        def host(session):
            record = home / ".khor/sessions" / session.replace("/", "-") / "host.json"
            info = json.loads(record.read_text())
            pid, child_pid = info["host_pid"], info["child_pid"]
            child_image = process_image(child_pid) if previous else None
            return pid, child_pid, process_image(pid), child_image

        def hosts_for(directory, name, selected):
            catalog = json.loads((directory / "index.json").read_text())
            generations = catalog["roles"]["session-host"]
            assert len(generations) == 1, generations
            assert len(list(directory.glob("*/manifest.json"))) == 1
            cached = (directory / generations[0] / name).resolve(strict=True)
            if sys.platform == "darwin":
                subprocess.run(["codesign", "--verify", "--strict", str(cached)], check=True)
            active = {session: host(session) for session in selected}
            assert len({info[0] for info in active.values()}) == len(selected), active
            assert {info[2] for info in active.values()} == {cached}, active
            return active

        def previous_hosts(selected):
            if not previous_inline_host:
                return hosts_for(scratch / "runtime-sessions", "khor-server" + suffix, selected)
            active = {session: host(session) for session in selected}
            assert len({info[0] for info in active.values()}) == len(selected), active
            expected = digest(previous)
            for image in {info[2] for info in active.values()}:
                assert digest(image) == expected, image
            return active

        def terminal_generation(binary, session):
            answer = json.loads(invoke("terminal", "read", session, binary=binary))
            assert answer["session"]["id"] == session
            generation = answer["output"]["generation"]
            assert re.fullmatch(r"[0-9a-f]{64}", generation), answer
            return generation

        try:
            resident = nullcontext()
            if supervised or expect_node_server:
                resident = keeper(scratch, home, previous or program, environment,
                                  expect_node_server=expect_node_server and previous is None,
                                  expect_keeper=expect_keeper and previous is None, transitions=transitions)
            with resident as switch:
                if acp is not None:
                    fixture = scratch / "ACP fixture" / acp.name
                    fixture.parent.mkdir()
                    shutil.copy2(acp, fixture)
                suffix = ".exe" if os.name == "nt" else ""
                if previous:
                    legacy = [create(previous, "shell", "previous shell"),
                              create(previous, "tui", "previous ACP")]
                    legacy_hosts = previous_hosts(legacy)
                    before = terminal_generation(previous, legacy[0])
                    if transitions is not None:
                        original_sessions = session_receipts(legacy)

                if switch and previous:
                    switch(program, use_node_server=expect_node_server, use_light_keeper=expect_keeper)
                current = [
                    create(program, "shell", "first shell"),
                    create(program, "shell", "second shell"),
                ]
                if acp is not None:
                    current.append(create(program, "tui", "current ACP"))
                current_store = scratch / "runtime-session-hosts"
                current_hosts = hosts_for(current_store, "khor-session-host" + suffix, current)
                image = current_hosts[current[0]][2]
                print(f"{len(current)} sessions share one {image.stat().st_size:,}-byte {image.name} image.")

                if previous:
                    assert previous_hosts(legacy) == legacy_hosts
                    assert terminal_generation(program, legacy[0]) == before
                    new_generation = terminal_generation(program, current[0])
                    if transitions is not None:
                        assert session_receipts(legacy) == original_sessions
                        added_sessions = session_receipts(current)

                    if switch:
                        switch(previous)
                    create(previous, "shell", "rollback shell")
                    create(previous, "tui", "rollback ACP")
                    assert previous_hosts(legacy) == legacy_hosts
                    assert hosts_for(current_store, "khor-session-host" + suffix, current) == current_hosts
                    assert terminal_generation(previous, legacy[0]) == before
                    assert terminal_generation(previous, current[0]) == new_generation
                    if transitions is not None:
                        assert session_receipts(legacy) == original_sessions
                        assert session_receipts(current) == added_sessions
                        assert len(transitions) == 3
                        assert len({(t["keeper"]["pid"], t["keeper"]["start"]) for t in transitions}) == 1
                        assert len({(t["resident"]["pid"], t["resident"]["start"]) for t in transitions}) == 3
                        report = {"transitions": transitions, "original_sessions": original_sessions,
                                  "added_sessions": added_sessions,
                                  "terminal_generations": {legacy[0]: before, current[0]: new_generation}}
                        transition_receipt.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
                    print("Both CLI generations can open new PTY and ACP sessions.")
                    print("Existing host and child PIDs, executable leases, and PTY generations survived both switches.")
        finally:
            for binary, session in sessions:
                invoke("close", session, binary=binary, check=False)
            invoke("quit", check=False)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("--sidecar", type=Path)
    parser.add_argument("--acp", type=Path)
    parser.add_argument("--node-server", type=Path, help="stage the dedicated resident with the CLI")
    parser.add_argument("--expect-node-server", action="store_true",
                        help="require a dedicated khor-server from the embedded or staged asset")
    parser.add_argument("--expect-keeper", action="store_true",
                        help="require the Linux CLI to exec its embedded khor-keeper")
    parser.add_argument("--previous-cli", type=Path)
    previous_host = parser.add_mutually_exclusive_group()
    previous_host.add_argument("--previous-sidecar", type=Path)
    previous_host.add_argument("--previous-inline-host", action="store_true",
                               help="the previous release ran session hosts in its CLI image")
    parser.add_argument("--supervised", action="store_true",
                        help="switch the watched installation while the Unix keeper is running")
    parser.add_argument("--transition-receipt", type=Path,
                        help="save supervisor, resident and session process identities across both supervised switches")
    args = parser.parse_args()
    if args.transition_receipt and not args.supervised:
        parser.error("--transition-receipt requires --supervised")
    if (args.previous_sidecar or args.previous_inline_host) and not args.previous_cli:
        parser.error("previous host options require --previous-cli")
    if args.supervised and (not args.previous_cli or os.name != "posix"):
        parser.error("--supervised requires --previous-cli on Unix")
    if args.previous_cli and not args.acp:
        parser.error("compatibility check requires --acp")
    expect_node_server = args.expect_node_server or args.expect_keeper or args.node_server is not None
    if args.expect_keeper and sys.platform != "linux":
        parser.error("checking the embedded keeper requires Linux")
    if expect_node_server and os.name != "posix":
        parser.error("checking the dedicated resident requires Unix")
    check(args.cli.resolve(strict=True), args.sidecar and args.sidecar.resolve(strict=True),
          args.acp and args.acp.resolve(strict=True),
          args.previous_cli and args.previous_cli.resolve(strict=True),
          args.previous_sidecar and args.previous_sidecar.resolve(strict=True), args.supervised,
          args.node_server and args.node_server.resolve(strict=True), expect_node_server,
          previous_inline_host=args.previous_inline_host, expect_keeper=args.expect_keeper,
          transition_receipt=args.transition_receipt)
