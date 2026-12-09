"""Verify two signed CLI selections with live PTY and ACP sessions."""
import base64
import ctypes
import platform
import time
import fcntl
import gzip
import json
import os
from pathlib import Path
import re
import runpy
import shlex
import shutil
import socket
import subprocess
import sys
import tempfile
import urllib.parse


initial, upgrade, agent, output = (Path(value).resolve() for value in sys.argv[1:])
probe_failed_boot = os.environ.get("KHOR_LAB_FAILED_BOOT") == "1"
fixture = Path(os.environ["KHOR_TRANSITION_SOURCE"]).resolve() / "scripts"
assert platform.system() == "Darwin"
asset_platform = "khor-macos-" + {"x86_64": "x86_64", "arm64": "arm64"}[platform.machine()]
assert os.environ["KHOR_LAB_FAILED_BOOT"] == "1"
private_secrets = set()
tracked_owners = {}
headless = runpy.run_path(str(fixture / "check-headless-install.py"))
Browser = headless["Browser"]
digest = headless["digest"]
wait_for = headless["wait_for"]
address = "127.0.0.1"
output.mkdir()


def identity(bundle):
    return json.loads((bundle / "khor-release.json").read_text())["identity"]


def proc_start(pid):
    value = subprocess.check_output(["/bin/ps", "-p", str(pid), "-o", "lstart=,stat="], text=True, timeout=3).strip()
    assert value and not value.split()[-1].startswith("Z")
    birth = " ".join(value.split()[:-1])
    assert pid not in tracked_owners or tracked_owners[pid] == birth, "Owned PID was reused"
    tracked_owners[pid] = birth
    return birth


libproc = ctypes.CDLL("/usr/lib/libproc.dylib", use_errno=True)
libproc.proc_pidpath.argtypes = [ctypes.c_int, ctypes.c_void_p, ctypes.c_uint32]
libproc.proc_pidpath.restype = ctypes.c_int


def proc_path(pid):
    buffer = ctypes.create_string_buffer(4096)
    assert libproc.proc_pidpath(pid, buffer, len(buffer)) > 0, (pid, ctypes.get_errno())
    result = Path(os.fsdecode(buffer.value))
    assert result.is_file(), result
    return result


with tempfile.TemporaryDirectory(dir=output) as directory, socket.socket() as reserve:
    scratch = Path(directory)
    home = scratch / "home"
    home.mkdir()
    runtime = scratch / "runtime"
    temporary = scratch / "tmp"
    temporary.mkdir(mode=0o700)
    store = home / ".khor"
    reserve.bind(("127.0.0.1", 0))
    port = reserve.getsockname()[1]
    reserve.close()
    env = {
        "HOME": str(home), "PATH": os.defpath, "LC_ALL": "C", "KHOR_RUNTIME_DIR": str(runtime),
        "TMPDIR": str(temporary), "KHOR_BIND_IP": "127.0.0.1", "KHOR_HOME": str(home),
        "KHOR_NAME": "signed-live-lab", "KHOR_SHELL": "/bin/sh", "KHOR_NO_MDNS": "1",
        "KHOR_WEB_MODE": "lan", "KHOR_WEB_PORT": str(port),
    }
    program = home / ".local/bin/khor"

    def cli(*args):
        return subprocess.check_output(
            [str(program), *args], cwd=home, env=env, text=True, timeout=45,
        ).strip()

    def install(bundle, label, *, bootstrap=False):
        archive = bundle / (asset_platform + ".gz")
        manifest = bundle / "khor-release.json"
        expected = next(row for row in json.loads(manifest.read_text())["artifacts"]
                        if row["file"] == archive.name)["sha256"]
        preplaced = scratch / archive.name
        shutil.copyfile(archive, preplaced)
        assert digest(preplaced) == expected
        signature = bundle / "khor-release.json.sig"
        installer_env = {**env, "KHOR_NO_SERVE": "1", "KHOR_VERSION": identity(bundle)["tag"],
                         "KHOR_ASSET_FILE": str(preplaced), "KHOR_ASSET_SHA256": expected,
                         "KHOR_RELEASE_FILE": str(manifest), "KHOR_RELEASE_SIGNATURE_FILE": str(signature)}
        command = ["/bin/sh", str(fixture / "install.sh")]
        if bootstrap:
            # The script runs 'khor id' after activation. Call its signed
            # native entry directly while the test deliberately holds the store lock.
            binary = scratch / "verified-update"
            with gzip.open(preplaced, "rb") as data, binary.open("wb") as executable:
                shutil.copyfileobj(data, executable)
            binary.chmod(0o700)
            command = [str(binary), "_install_cli", str(program.parent), identity(bundle)["tag"],
                       str(manifest), str(signature), str(preplaced)]
        with (output / f"install-{label}.log").open("wb") as log:
            subprocess.run(
                command, env=installer_env,
                cwd=home, stdin=subprocess.DEVNULL, stdout=log, stderr=log, check=True, timeout=150,
            )
        print(f"installed signed release {identity(bundle)['tag']} ({label})", flush=True)

    def install_receipt():
        (receipt,) = runtime.glob("cli/*/" + asset_platform + "/update.json")
        return receipt, json.loads(receipt.read_text())

    def wait_resident(bundle, previous=None, *, rollback=False):
        expected = identity(bundle)

        def ready():
            assert keeper.poll() is None
            try:
                endpoint = json.loads((store / "endpoint.json").read_text())
                if endpoint.get("ipc_cookie"): private_secrets.add(endpoint["ipc_cookie"])
                pid = endpoint["pid"]
                if pid == previous:
                    return None
                socket.create_connection(("127.0.0.1", endpoint["ipc_port"]), timeout=0.25).close()
                _, update = install_receipt()
                if rollback:
                    if update["state"] != "rolled-back":
                        return None
                elif update["identity"] != expected or not update["service_ready"]:
                    return None
                resident = proc_path(pid)
                assert scratch in resident.parents
                build = json.loads(subprocess.check_output(
                    [str(resident), "_release_info"], env=env, cwd=home, text=True, timeout=12,
                ))["build"]
                if build["source"] != expected["source"]:
                    return None
                return pid, proc_start(pid), resident.name
            except (OSError, ValueError, subprocess.CalledProcessError):
                return None

        result = wait_for(ready, f"real resident {expected['tag']}", 85)
        print(f"real resident confirmed {expected['tag']} (PID {result[0]})", flush=True)
        return result

    def browser():
        link = next(part for part in cli("web").split() if part.startswith("http://") and "?k=" in part)
        url = urllib.parse.urlsplit(link)
        assert url.hostname in (address, "127.0.0.1") and url.port == port
        key = urllib.parse.parse_qs(url.query)["k"][0]
        private_secrets.add(key)
        return Browser(f"http://{url.netloc}", key)

    def host_info(session):
        path = store / "sessions" / session.replace("/", "-") / "host.json"
        record = json.loads(path.read_text())
        for name, value in record.items():
            if isinstance(value, str) and any(word in name.lower() for word in ("cookie", "secret", "token", "key")):
                private_secrets.add(value)
        host = record["host_pid"]
        host_image = proc_path(host)
        assert scratch in host_image.parents
        host_birth = proc_start(host)
        if session.startswith("tui/"):
            # The ACP close-ordering record names the host twice. Locate the
            # actual frozen provider below this owned host, with its own birth.
            rows = subprocess.check_output(["/bin/ps", "-axo", "pid=,ppid="], text=True, timeout=3)
            parents = {int(pid): int(parent) for pid, parent in (line.split() for line in rows.splitlines() if line.strip())}
            descendants = {host}
            while True:
                more = descendants | {pid for pid, parent in parents.items() if parent in descendants}
                if more == descendants:
                    break
                descendants = more
            providers = []
            for pid in descendants - {host}:
                image = proc_path(pid)
                if image.resolve() == agent.resolve():
                    providers.append((pid, proc_start(pid), str(image), digest(image)))
            assert len(providers) == 1, "One actual frozen ACP provider under the owned host required"
            child = providers[0]
            assert child[0] != host and child[3] == digest(agent)
            assert record["child_pid"] in (host, child[0])
        else:
            pid = record["child_pid"]
            image = proc_path(pid)
            assert pid != host
            assert int(subprocess.check_output(["/bin/ps", "-p", str(pid), "-o", "ppid="], text=True, timeout=3)) == host
            child = (pid, proc_start(pid), str(image), digest(image))
        assert proc_start(host) == host_birth
        return [(host, host_birth, str(host_image), digest(host_image)), child]

    def generation(session):
        return json.loads(cli("terminal", "read", session))["output"]["generation"]

    def wait_tick(client, view, minimum):
        def tick():
            frame = client.api("term_stream", since=0, **view)
            assert not frame["gone"]
            ticks = re.findall(rb"signed-tick:(\d+)", base64.b64decode(frame["bytes"]))
            latest = max((int(value) for value in ticks), default=-1)
            return latest if latest > minimum else None
        return wait_for(tick, "original PTY's background producer")

    def chat(client, session):
        view = {"id": session, "lease": client.api("attachment_begin", id=session, kind="chat")}
        opened = client.api("chat_open", **view)
        assert isinstance(opened, bool)
        state = client.api("chat_poll", since=0, **view)
        assert state["gone"] is False
        return view

    def wait_frame(client, view, cursor, kind, after=None):
        def poll():
            nonlocal cursor
            frame = client.api("chat_poll", since=cursor, **view)
            assert not frame["gone"]
            cursor = frame["next"]
            for entry in frame["frames"]:
                if entry["kind"] == kind and (after is None or after(entry)):
                    return entry, cursor
            return None
        return wait_for(poll, f"ACP {kind}", 25)

    def pending(client, view, label):
        cursor = client.api("chat_poll", since=0, **view)["next"]
        client.api("chat_say", text=f"signed selection {label}", token=f"release-turn-{label}-1234", **view)
        frame, _ = wait_frame(client, view, cursor, "elicit")
        return frame["ask"]

    def finish(client, view, ask):
        frame, cursor = wait_frame(client, view, 0, "elicit", lambda item: item["ask"] == ask)
        client.api("chat_respond", ask=frame["ask"], response={"action": "accept", "content": {"count": 2}},
                   **view)
        turn, _ = wait_frame(client, view, cursor, "turn")
        assert turn["stop"] == "EndTurn"

    def extra_sessions(client, label):
        terminal = client.api("open_shell", machine="", cwd=str(home), command="", title="Fresh " + label,
                              token="transition-fresh-shell-" + label)
        with client.attach(terminal) as view:
            client.echo(view, "Fresh" + label)
        command = scratch / ("fresh-" + label + "-provider")
        command.write_text("#!/bin/sh\nexec " + shlex.quote(str(agent)) + " --extended --unique-session\n")
        command.chmod(0o700)
        dialog = cli("open", "-d", "--gui", "--title", "Fresh ACP " + label, "--", str(command))
        result = dict(label=label, terminal=terminal, dialog=dialog, terminal_host=host_info(terminal),
                      generation=generation(terminal), dialog_host=host_info(dialog))
        if label == "candidate":
            assert Path(result["terminal_host"][0][2]).name == "khor-session-host"
            assert Path(result["dialog_host"][0][2]).name == "khor-session-host"
        result["approval"] = pending(client, chat(client, dialog), "fresh-" + label)
        return result

    def continue_extra(client, item, label):
        assert host_info(item["terminal"]) == item["terminal_host"]
        assert generation(item["terminal"]) == item["generation"]
        assert host_info(item["dialog"]) == item["dialog_host"]
        with client.attach(item["terminal"]) as view:
            client.echo(view, "FreshRetained" + label)
        finish(client, chat(client, item["dialog"]), item["approval"])
        item["approval"] = None

    def close_extra(client, item):
        client.api("close_session", id=item["dialog"])
        client.api("close_session", id=item["terminal"])

    install(initial, "initial")
    (store / "relays.json").write_text('{"relays":[{"url":"http://127.0.0.1:1"}],"only_mine":true}\n')
    with (output / "resident.log").open("wb") as log:
        keeper = subprocess.Popen([str(program), "serve"], env=env, cwd=home,
                                  stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        try:
            start = proc_start(keeper.pid)
            old = wait_resident(initial)
            web = browser()
            shell = web.api("open_shell", machine="", cwd=str(home), command="", title="Signed PTY",
                            token="signed-transition-shell-1234")
            with web.attach(shell) as view:
                web.echo(view, "Before")
                web.api("term_key", **view, keys="(i=0; while [ \"$i\" -lt 240 ]; do printf 'signed-tick:%s\\n' \"$i\"; i=$((i+1)); sleep 1; done) &\r")
                ticks = [wait_tick(web, view, -1)]
            old_generation = generation(shell)
            old_host = host_info(shell)
            provider = scratch / "acp-provider"
            provider.write_text("#!/bin/sh\nexec " + shlex.quote(str(agent)) + " --extended --unique-session\n")
            provider.chmod(0o700)
            acp = cli("open", "-d", "--gui", "--title", "Signed ACP", "--", str(provider))
            assert acp.startswith("tui/"), acp
            old_acp = host_info(acp)
            conversation = chat(web, acp)
            approval = pending(web, conversation, "upgrade")
            print("PTY active and ACP prompt waiting before signed upgrade", flush=True)

            install(upgrade, "upgrade")
            new = wait_resident(upgrade, old[0])
            assert proc_start(keeper.pid) == start
            assert host_info(shell) == old_host and generation(shell) == old_generation
            assert host_info(acp) == old_acp
            web = browser()
            with web.attach(shell) as view:
                web.echo(view, "Upgraded")
                ticks.append(wait_tick(web, view, ticks[-1]))
            conversation = chat(web, acp)
            finish(web, conversation, approval)
            approval = pending(web, conversation, "return")
            candidate_extra = extra_sessions(web, "candidate")
            print("Original ACP replied after upgrade; next prompt waiting before signed downgrade", flush=True)

            install(initial, "return")
            returned = wait_resident(initial, new[0])
            assert proc_start(keeper.pid) == start
            assert host_info(shell) == old_host and generation(shell) == old_generation
            assert host_info(acp) == old_acp
            web = browser()
            with web.attach(shell) as view:
                web.echo(view, "Returned")
                ticks.append(wait_tick(web, view, ticks[-1]))
            conversation = chat(web, acp)
            finish(web, conversation, approval)
            continue_extra(web, candidate_extra, "Returned")
            returned_extra = extra_sessions(web, "returned")
            continue_extra(web, returned_extra, "FreshReturned")
            close_extra(web, returned_extra)
            result = {
                "initial": identity(initial), "upgrade": identity(upgrade),
                "residents": [old, new, returned], "same_keeper": True, "same_pty_host": True,
                "same_pty_generation": True, "same_acp_host": True, "recovered_approvals": 2,
                "pty_ticks_at_each_selection": ticks,
            }
            if probe_failed_boot:
                approval = pending(web, conversation, "failed-boot")
                candidate_extra["approval"] = pending(web, chat(web, candidate_extra["dialog"]), "candidate-failed-boot")
                before, _ = install_receipt()
                previous = (before.parent / "current").resolve(strict=True)
                with (store / "trust-mutation/gate").open("rb") as gate:
                    fcntl.flock(gate, fcntl.LOCK_EX)
                    install(upgrade, "blocked-start", bootstrap=True)

                    def rolled_back():
                        receipt, record = install_receipt()
                        assert record["identity"] == identity(upgrade), record["identity"]
                        if record["state"] == "rolled-back":
                            assert (receipt.parent / "current").resolve(strict=True) == previous
                            return record["state"]
                        assert not record["service_ready"], "blocked resident became ready"
                        return None

                    receipt_state = wait_for(rolled_back, "automatic rollback of signed activation", 55)
                recovered = wait_resident(initial, returned[0], rollback=True)
                assert proc_start(keeper.pid) == start
                assert host_info(shell) == old_host and generation(shell) == old_generation
                assert host_info(acp) == old_acp
                web = browser()
                with web.attach(shell) as view:
                    web.echo(view, "AutomaticRollback")
                    ticks.append(wait_tick(web, view, ticks[-1]))
                conversation = chat(web, acp)
                finish(web, conversation, approval)
                continue_extra(web, candidate_extra, "AutomaticRollback")
                result.update(automatic_rollback=True, failed_upgrade=identity(upgrade),
                              signed_boot_receipt=receipt_state,
                              resident_after_automatic_rollback=recovered, recovered_approvals=3)
            result.update(actualPreviousOfficialReleaseAndFixtureTrustedCandidate=True, formalSignedCandidateQualified=False,
                          freshCandidateHostSurvivesOldCollectorAndRollback=True, candidateFreshSessions=candidate_extra,
                          rollbackVersionCreatesNewPtyAndAcp=True)
            close_extra(web, candidate_extra)
            web.api("chat_leave", **conversation)
            web.api("close_session", id=acp)
            web.api("close_session", id=shell)
            (output / "result.json").write_text(json.dumps(result, indent=2) + "\n")
        finally:
            (output / "private-redactions.json").write_text(json.dumps(sorted(private_secrets)))
            if program.is_file():
                try:
                    stopped = subprocess.run([str(program), "quit"], env=env, cwd=home,
                        capture_output=True, text=True, timeout=30)
                    (output / "owned-quit.log").write_text(stopped.stdout + stopped.stderr)
                except subprocess.TimeoutExpired:
                    (output / "owned-quit.log").write_text("Owned fixture quit exceeded 30 seconds\n")
            if keeper.poll() is None:
                keeper.terminate()
                try:
                    keeper.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    keeper.kill()
                    keeper.wait()
            for row in subprocess.check_output(["/bin/ps", "-axo", "pid=,command="], text=True).splitlines():
                fields = row.strip().split(None, 1)
                if len(fields) == 2 and fields[1].startswith(str(scratch) + "/"):
                    try:
                        proc_start(int(fields[0]))
                    except (AssertionError, subprocess.SubprocessError):
                        pass
            def same_owned(pid, birth):
                value = subprocess.run(["/bin/ps", "-p", str(pid), "-o", "lstart=,stat="],
                    text=True, capture_output=True, timeout=3).stdout.strip().split()
                return bool(value and not value[-1].startswith("Z") and " ".join(value[:-1]) == birth)
            for pid, birth in tracked_owners.items():
                if same_owned(pid, birth):
                    try: os.kill(pid, 15)
                    except ProcessLookupError: pass
            deadline = time.monotonic() + 10
            while any(same_owned(pid, birth) for pid, birth in tracked_owners.items()) and time.monotonic() < deadline:
                time.sleep(.1)
            for pid, birth in tracked_owners.items():
                if same_owned(pid, birth):
                    try: os.kill(pid, 9)
                    except ProcessLookupError: pass
            deadline = time.monotonic() + 10
            while any(same_owned(pid, birth) for pid, birth in tracked_owners.items()) and time.monotonic() < deadline:
                time.sleep(.1)
            remaining = [pid for pid, birth in tracked_owners.items() if same_owned(pid, birth)]
            (output / "owned-cleanup.json").write_text(json.dumps(dict(remaining=remaining, onlyPidBirthChecked=True)))
            assert not remaining, remaining
