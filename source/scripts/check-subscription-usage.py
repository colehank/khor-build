"""Two isolated GUI bridges, real pairing, different Codex usage on each side."""
import argparse
import contextlib
import datetime
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request


@contextlib.contextmanager
def bridge(binary, home, output):
    day = datetime.datetime.now(datetime.timezone.utc)
    stamp = day.isoformat().replace("+00:00", "Z")
    folder = home / ".codex/sessions" / day.strftime("%Y/%m/%d")
    folder.mkdir(parents=True, exist_ok=True)
    tokens = {"input_tokens": 13, "cached_input_tokens": 1,
              "output_tokens": output, "total_tokens": 13 + output}
    rows = [
        {"type": "turn_context", "payload": {"model": "codex-" + home.name}},
        {"type": "event_msg", "payload": {"type": "token_count",
         "info": {"last_token_usage": tokens, "total_token_usage": tokens}}},
    ]
    # This is the same disposable transcript after restarting the source.
    # Keep one file even if the run crosses UTC midnight.
    history = next((home / ".codex/sessions").rglob("rollout-isolated.jsonl"), folder / "rollout-isolated.jsonl")
    history.write_text("".join(
        json.dumps(dict(row, timestamp=stamp)) + "\n" for row in rows))
    (home / ".khor").mkdir(exist_ok=True)
    (home / ".khor/relays.json").write_text(
        '{"relays":[{"url":"http://127.0.0.1:9"}],"only_mine":true}')
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    env = {k: os.environ[k] for k in ("PATH", "SystemRoot", "WINDIR") if k in os.environ}
    env.update(HOME=str(home), USERPROFILE=str(home), TMPDIR=str(home),
               KHOR_HOME=str(home), KHOR_VENDOR_HOME=str(home), KHOR_NAME=home.name,
               KHOR_NO_MDNS="1", KHOR_RUNTIME_DIR=str(home / "runtime"), BRIDGE_PORT=str(port))
    proc = subprocess.Popen([binary], env=env, cwd=home, stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL)
    client = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    def call(command, **kwargs):
        with client.open(f"http://127.0.0.1:{port}/{command}",
                         json.dumps(kwargs).encode(), timeout=60) as r:
            return json.load(r)

    try:
        deadline = time.monotonic() + 45
        while True:
            if proc.poll() is not None or time.monotonic() >= deadline:
                raise RuntimeError("Isolated bridge did not become ready")
            if (home / ".khor/endpoint.json").is_file():
                try:
                    devices = call("devices")
                    break
                except urllib.error.HTTPError:
                    raise
                except urllib.error.URLError:
                    pass  # The previous endpoint file may predate this process.
            time.sleep(.1)
        yield call, next(d["id"] for d in devices if d["me"]), port
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=8)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()


def check(binary, root, gui=None):
    with bridge(binary, root / "viewer", 7) as (viewer, local, port):
        with bridge(binary, root / "source", 4242) as (source, peer, _):
            viewer("pair", ticket=source("invite")["token"])
            for call in (source, viewer):
                outcome, = call("sync_now")
                assert outcome["ok"], "Setup must establish both cached directions"
            aggregate = viewer("usage")
            assert sum(m["tokens"]["output"] for m in aggregate["models"]) == 4249
            here = viewer("usage", home=local)
            there = viewer("usage", home=peer)
            original = source("usage", home=peer)
            assert there.get("home") == peer, "Scoped GUI request returned a network aggregate"
            assert here["home"] == local and here["age_ms"] == 0
            assert there["usage"] == original["usage"] and there["age_ms"] >= 0
            for report, count, name in [(here, 7, "viewer"), (there, 4242, "source")]:
                model, = report["usage"]["models"]
                assert model["category"] == "codex" and model["model"] == "codex-" + name
                assert model["tokens"]["output"] == count
            if os.name == "posix":
                import fcntl
                # Only this test's temporary trust gate. A cached remote read
                # must not need a second constructor during local contention.
                gate = root / "viewer/.khor/trust-mutation/gate"
                with gate.open("r+b") as held:
                    fcntl.flock(held, fcntl.LOCK_EX)
                    try:
                        contended = viewer("usage", home=peer)
                    except urllib.error.HTTPError as e:
                        detail = e.read()
                        raise AssertionError("Scoped quota failed during contention, busy="
                                             + str(b"busy" in detail.lower())) from e
                    assert contended["usage"] == there["usage"]
                    print("PASS scoped quota under isolated trust-gate contention")
            for invalid in ["", "../usage/" + peer, "f"*64, False]:
                try:
                    viewer("usage", home=invalid)
                except urllib.error.HTTPError as e:
                    assert e.code == 400
                else:
                    raise AssertionError("Invalid or unknown machine accepted")
            if gui:
                subprocess.run(["node", gui, str(port), local, peer],
                               cwd=Path(__file__).resolve().parents[1] / "apps/gui",
                               timeout=150, check=True)
        assert viewer("usage", home=peer)["usage"] == there["usage"]
        with bridge(binary, root / "source", 12345) as (restarted, restored, _):
            assert restored == peer
            current = restarted("usage", home=peer)["usage"]
            assert current["models"][0]["tokens"]["output"] == 12345
            # A restarted peer contacts a resident still holding the old
            # outgoing wire. Check the first reverse sync itself, even when
            # the next automatic round would eventually repair the cache.
            started = time.monotonic()
            for side, call in [("source", restarted), ("viewer", viewer)]:
                before = time.monotonic()
                outcome, = call("sync_now")
                print("Restart sync", side, "ok", outcome["ok"],
                      "ms", round(1000 * (time.monotonic() - before)), flush=True)
                assert outcome["ok"], f"First {side} sync after restart failed"
            while True:
                refreshed = viewer("usage", home=peer)
                elapsed = time.monotonic() - started
                if refreshed["usage"] == current:
                    print("PASS automatic recovery in", round(elapsed, 2), "s")
                    break
                assert refreshed["usage"] == there["usage"], "Lost last good reading while offline"
                if elapsed >= 45:
                    raise AssertionError("Source returned but the peer cache never refreshed")
                time.sleep(.5)
            assert viewer("usage", home=local)["usage"] == here["usage"]
        print("PASS paired GUI subscription detail: local 7, remote 4242, aggregate 4249, offline cache, reconnected 12345")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bridge", type=Path)
    probe = "scripts/check-subscription-usage.mjs"
    parser.add_argument("--gui", nargs="?", const=probe, choices=[probe])
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="subscription-usage-") as tmp:
        check(args.bridge.resolve(strict=True), Path(tmp), args.gui)
