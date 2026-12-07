#!/usr/bin/env python3
"""Install a signed Linux release and use its Web terminal without external network access."""

import argparse
import base64
from contextlib import contextmanager
import hashlib
import http.cookiejar
import json
import os
from pathlib import Path
import platform
import re
import shutil
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request


ISOLATED_ADDRESS = "192.168.77.1"


def digest(path):
    hasher = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            hasher.update(block)
    return hasher.hexdigest()


def wait_for(callback, description, seconds=25):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        result = callback()
        if result is not None:
            return result
        time.sleep(0.1)
    raise RuntimeError(f"timed out waiting for {description}")


class Browser:
    def __init__(self, origin, key):
        self.origin = origin
        self.opener = urllib.request.build_opener(
            urllib.request.ProxyHandler({}),
            urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()),
        )
        status, self.page = self.request("/?" + urllib.parse.urlencode({"k": key}))
        assert status == 200, "Web rejected the entry link"

    def request(self, path, arguments=None):
        data = None if arguments is None else json.dumps(arguments).encode()
        request = urllib.request.Request(
            self.origin + path, data,
            {"Content-Type": "application/json", "Origin": self.origin},
        )
        try:
            with self.opener.open(request, timeout=10) as response:
                return response.status, response.read()
        except urllib.error.HTTPError as error:
            return error.code, error.read()

    def api(self, operation, **arguments):
        status, body = self.request("/api/" + operation, arguments)
        if status != 200:
            raise RuntimeError(f"{operation} failed with HTTP {status}: {body[:240]!r}")
        return json.loads(body)

    @contextmanager
    def attach(self, session):
        view = {"id": session, "lease": self.api("attachment_begin", id=session, kind="terminal")}
        try:
            self.api("term_open", cols=100, rows=30, **view)
            self.api("term_attach", **view)
            self.api("term_ready", **view)
            yield view
        finally:
            self.api("term_leave", **view)

    def echo(self, view, suffix):
        before = self.api("term_stream", since=0, **view)["seq"]
        self.api("term_key", keys=f"printf '%s%s\\n' HeadlessReady {suffix}\r", **view)

        def echoed():
            frame = self.api("term_stream", since=before, **view)
            assert not frame["gone"]
            if b"HeadlessReady" + suffix.encode() in base64.b64decode(frame["bytes"]):
                return True
            return None

        wait_for(echoed, "terminal echo")


def verify(args, scratch):
    home = scratch / "home"
    home.mkdir()
    archive = scratch / args.archive.name
    manifest = json.loads(args.manifest.read_text())
    identity = manifest["identity"]
    release = identity["tag"]
    with socket.socket() as reserved:
        reserved.bind(("127.0.0.1", 0))
        port = reserved.getsockname()[1]
    env = {
        "HOME": str(home), "PATH": os.defpath, "LC_ALL": "C",
        "KHOR_RUNTIME_DIR": str(scratch / "runtime"), "KHOR_NAME": "headless-install-lab",
        "KHOR_SHELL": "/bin/sh", "KHOR_NO_MDNS": "1",
        "KHOR_WEB_MODE": "lan", "KHOR_WEB_PORT": str(port),
    }
    launcher = home / ".local/bin/khor"

    def install(signature, log_name):
        shutil.copyfile(args.archive, archive)
        with (args.output / log_name).open("wb") as log:
            return subprocess.run(
                ["/bin/sh", str(args.installer)],
                env={**env, "KHOR_NO_SERVE": "1", "KHOR_VERSION": release,
                     "KHOR_ASSET_FILE": str(archive), "KHOR_ASSET_SHA256": args.archive_sha256,
                     "KHOR_RELEASE_FILE": str(args.manifest),
                     "KHOR_RELEASE_SIGNATURE_FILE": str(signature)},
                cwd=home, stdin=subprocess.DEVNULL, stdout=log, stderr=log, timeout=120,
            ).returncode

    bad_signature = scratch / "invalid.sig"
    bad_signature.write_text("invalid fixture signature\n")
    assert install(bad_signature, "bad-signature.log") != 0
    assert not launcher.exists(), "rejected release selected a launcher"
    assert install(args.signature, "install.log") == 0, "signed install failed"
    assert launcher.is_file() and not launcher.is_symlink()

    def cli(*command):
        return subprocess.check_output(
            [str(launcher), *command], env=env, cwd=home, text=True, timeout=25,
        ).strip()

    build = json.loads(cli("_release_info"))["build"]
    assert build["source"] == identity["source"]
    assert build["release"] == {**identity, "tag": manifest.get("built_from", release)}
    assert cli("root") == str(home)
    store = home / ".khor"
    (store / "relays.json").write_text('{"relays":[],"only_mine":true}\n')

    with (args.output / "resident.log").open("wb") as log:
        keeper = subprocess.Popen([str(launcher), "serve"], env=env, cwd=home,
                                  stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        try:
            return web_check(args, home, store, keeper, cli, port)
        finally:
            if keeper.poll() is None:
                keeper.terminate()
                try:
                    keeper.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    keeper.kill()
                    keeper.wait()


def web_check(args, home, store, keeper, cli, port):
    def ready():
        assert keeper.poll() is None, "installed keeper exited before readiness"
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.25):
                return json.loads((store / "endpoint.json").read_text())
        except (OSError, json.JSONDecodeError):
            return None

    endpoint = wait_for(ready, "installed Web listener", 70)
    node_image = Path(os.readlink(f"/proc/{endpoint['pid']}/exe"))
    assert home.parent in node_image.parents, "Web listener is outside the test installation"
    node_name = node_image.name
    if args.expect_node_server:
        assert node_name == "khor-server", f"unexpected node executable {node_name}"

    link = next(
        (part for part in cli("web").split() if part.startswith("http://") and "?k=" in part),
        None,
    )
    assert link is not None, "installed CLI did not issue an entry link"
    url = urllib.parse.urlsplit(link)
    assert url.port == port and url.hostname in (ISOLATED_ADDRESS, "127.0.0.1")
    origin = f"http://{url.netloc}"
    key = urllib.parse.parse_qs(url.query)["k"][0]
    anonymous = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    try:
        anonymous.open(origin, timeout=10).close()
    except urllib.error.HTTPError as error:
        assert error.code in (401, 403)
    else:
        raise AssertionError("Web accepted a browser with no credential")

    browser = Browser(origin, key)
    entry = re.search(rb'src="(/assets/index-[^"]+\.js)"', browser.page)
    assert entry, "installed Web did not serve its embedded frontend"
    status, js = browser.request(entry[1].decode())
    assert status == 200 and js
    session = browser.api("open_shell", machine="", cwd=str(home),
                          command="", title="Installed shell", token="signed-headless-install-1234")
    host_file = store / "sessions" / session.replace("/", "-") / "host.json"
    before = host_file.read_bytes()
    host = json.loads(before)
    host_image = Path(os.readlink(f"/proc/{host['host_pid']}/exe"))
    assert home.parent in host_image.parents, "session host is outside the test installation"
    host_name = host_image.name
    if args.expect_node_server:
        assert host_name == "khor-session-host", f"unexpected host executable {host_name}"
    with browser.attach(session) as view:
        browser.echo(view, "First")
    fresh = Browser(origin, key)
    with fresh.attach(session) as view:
        fresh.echo(view, "Reconnected")
    assert host_file.read_bytes() == before, "reconnect replaced the session host"
    assert fresh.api("close_session", id=session) is None
    return {"node_executable": node_name, "session_host_executable": host_name,
            "embedded_frontend": entry[1].decode(), "entry_host": url.hostname,
            "shell_created_through_web": True,
            "same_host_after_reconnect": True}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", type=Path, required=True)
    parser.add_argument("--manifest", type=Path, required=True)
    parser.add_argument("--signature", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--expect-node-server", action="store_true")
    args = parser.parse_args()
    isolated = (platform.system() == "Linux" and os.getpid() == 1
                and {name for _, name in socket.if_nameindex()} == {"lo"}
                and Path("/proc/self").resolve().name == "1")
    if not isolated:
        parser.error("run in an isolated PID and network namespace with loopback enabled")
    # The old CLI ranks a private IPv4 address before IPv6 loopback. Put
    # that address on the private loopback without giving the fixture an uplink.
    subprocess.run(["ip", "address", "add", ISOLATED_ADDRESS + "/32", "dev", "lo"],
                   check=True, timeout=5)
    for name in ("archive", "manifest", "signature", "output"):
        setattr(args, name, getattr(args, name).resolve())
    args.installer = Path(__file__).resolve().with_name("install.sh")
    manifest = json.loads(args.manifest.read_text())
    asset, = (item for item in manifest["artifacts"] if item["file"] == args.archive.name)
    args.archive_sha256 = digest(args.archive)
    assert args.archive_sha256 == asset["sha256"] and args.archive.stat().st_size == asset["bytes"]
    args.output.mkdir()
    with tempfile.TemporaryDirectory(prefix="installed-", dir=args.output) as directory:
        result = verify(args, Path(directory))
    result.update(release=manifest["identity"], archive_sha256=args.archive_sha256,
                  invalid_signature_rejected=True, network_interfaces=["lo"])
    (args.output / "result.json").write_text(json.dumps(result, indent=2) + "\n")


if __name__ == "__main__":
    main()
