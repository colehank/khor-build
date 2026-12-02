"""Check one APK, then exercise its actual process on a dedicated Android emulator."""
import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import subprocess
import time
import zipfile


PACKAGE = "io.github.colehank.khor"
FORBIDDEN = {"khor", "khor-server", "khor-keeper", "khor-session-host", "libkhor_server.so",
             "libkhor_keeper.so", "libkhor_session_host.so", "acp-stub"}


def write(path, data):
    path.write_text(json.dumps(data, indent=2) + "\n")


def digest(path):
    result = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1024 * 1024), b""):
            result.update(block)
    return result.hexdigest()


def package_check(apk, report):
    with zipfile.ZipFile(apk) as bundle:
        entries = bundle.namelist()
        assert "AndroidManifest.xml" in entries and "classes.dex" in entries
        lib_dirs = {PurePosixPath(name).parts[1] for name in entries if name.startswith("lib/") and name.endswith(".so")}
        assert lib_dirs == {"x86_64"}, lib_dirs
        assert "lib/x86_64/libkhor_gui.so" in entries, [name for name in entries if name.endswith(".so")]
        assert not {PurePosixPath(name).name for name in entries} & FORBIDDEN
        verifier_class = b"Lorg/rustls/platformverifier/CertificateVerifier;"
        assert any(verifier_class in bundle.read(name) for name in entries
                   if re.fullmatch(r"classes[0-9]*\.dex", name)), "Android platform verifier class is missing"
    tools = sorted(Path(os.environ["ANDROID_HOME"], "build-tools").glob("35*/aapt"))
    assert tools and tools[-1].is_file()
    manifest = subprocess.check_output([tools[-1], "dump", "badging", apk], text=True, timeout=30)
    xml = subprocess.check_output([tools[-1], "dump", "xmltree", apk, "AndroidManifest.xml"],
                                  text=True, timeout=30)
    (report / "merged-manifest.txt").write_text(xml)
    assert re.search(r'android:name[^\n]*"cloud\.khor\.files\.KhorFileProvider"', xml)
    assert re.search(r'android:authorities[^\n]*"' + re.escape(PACKAGE + ".khor.files") + '"', xml)
    activity = re.search("^launchable-activity: name='([^']+)'", manifest, re.MULTILINE)
    assert f"package: name='{PACKAGE}'" in manifest and activity
    assert re.fullmatch(r"[a-zA-Z][a-zA-Z0-9_.]+", activity[1])
    write(report / "apk.json", {"sha256": digest(apk), "bytes": apk.stat().st_size,
                                "nativeLibraries": sorted(name for name in entries if name.endswith(".so")),
                                "package": PACKAGE, "activity": activity[1], "abi": sorted(lib_dirs),
                                "desktopExecutables": [], "fileProviderClass": "cloud.khor.files.KhorFileProvider",
                                "platformVerifierClass": "org.rustls.platformverifier.CertificateVerifier"})


def wait(description, check, seconds):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        try:
            if value := check():
                return value
        except (subprocess.SubprocessError, ValueError):
            pass
        time.sleep(2)
    raise RuntimeError("timed out waiting for " + description)


class Emulator:
    def __init__(self, serial, report):
        if not re.fullmatch(r"emulator-[0-9]{4}", serial):
            raise ValueError("validation requires the dedicated emulator")
        self.adb = ["adb", "-s", serial]
        self.serial = serial
        self.report = report
        self.started = time.monotonic()
        self.logs = set()
        self.query_root = None
        self.query_cookie = None
        self.query_stage = "not_started"

    def run(self, *args, timeout=30, input=None):
        return subprocess.check_output([*self.adb, *args], text=True, timeout=timeout,
                                       stderr=subprocess.PIPE, input=input).strip()

    def event(self, name, **fields):
        with (self.report / "events.jsonl").open("a") as log:
            log.write(json.dumps({"event": name, "elapsed": round(time.monotonic() - self.started, 3),
                                  **fields}) + "\n")

    def pid(self):
        pids = self.run("shell", "pidof", PACKAGE).split()
        assert len(pids) == 1 and pids[0].isdigit()
        return int(pids[0])

    def endpoint(self):
        lines = self.run("shell", "run-as", PACKAGE, "find", ".", "-maxdepth", "7",
                         "-type", "f", "-name", "endpoint.json").splitlines()
        paths = [name for name in lines if name.endswith("/.khor/endpoint.json")]
        if not paths:
            return None
        if len(paths) != 1 or not re.fullmatch(r"\./(?:[a-zA-Z0-9_.-]+/)*\.khor/endpoint\.json", paths[0]):
            raise RuntimeError("unexpected mobile endpoint paths in the debug sandbox")
        assert paths[0] == "./files/.khor/endpoint.json", paths[0]
        endpoint = json.loads(self.run("shell", "run-as", PACKAGE, "cat", paths[0]))
        pid = self.pid()
        if endpoint["pid"] != pid:
            return None
        assert endpoint["app"] is True
        assert re.fullmatch("[0-9a-f]{64}", endpoint["id"])
        assert endpoint["ipc_port"] > 0
        assert not endpoint.get("doctor_hosts", False)
        assert endpoint.get("web") in (None, {"state": "disabled"})
        stat = self.run("shell", "run-as", PACKAGE, "cat", f"/proc/{pid}/stat").rsplit(")", 1)[1].split()
        assert stat[0] != "Z"
        return {"pid": pid, "startTicks": stat[19], "identity": endpoint["id"],
                "sandboxEndpoint": paths[0], "ipcPublished": True, "desktopHosting": False,
                "web": endpoint.get("web")}

    def running_activity(self):
        records = self.run("shell", "dumpsys", "activity", "activities").splitlines()
        return next((line.strip()[:240] for line in records if "topResumedActivity=" in line), "")

    def prepare_query(self):
        contract = json.loads((self.report / "node-client-binary.json").read_text())
        binary = Path(contract["path"])
        assert digest(binary) == contract["sha256"]
        remote = self.run("shell", "mktemp", "-d", "/data/local/tmp/khor-node-client.XXXXXXXX")
        assert re.fullmatch(r"/data/local/tmp/khor-node-client\.[A-Za-z0-9]+", remote)
        self.query_root = remote
        self.run("push", str(binary), remote + "/query", timeout=120)
        self.run("shell", "chmod", "700", remote, remote + "/query")
        assert self.run("shell", "sha256sum", remote + "/query").split()[0] == contract["sha256"]
        self.run("shell", "mkdir", "-p", remote + "/root/.khor", remote + "/home", remote + "/runtime")
        self.event("node_client_ready", sha256=contract["sha256"])

    def query(self, expected):
        def safe(value):
            if isinstance(value, bytes):
                value = value.decode("utf-8", "replace")
            text = str(value or "")
            if self.query_cookie:
                text = text.replace(self.query_cookie, "<redacted>")
            return re.sub(r'("ipc_cookie"\s*:\s*")[^"]*(")', r'\1<redacted>\2', text)[:12000]
        row = {"elapsed": round(time.monotonic() - self.started, 3), "expectedPid": expected["pid"]}
        try:
            value = self.query_once(expected)
            row.update(stage=self.query_stage, result="answered" if value else "endpoint_changed")
            return value
        except Exception as error:
            row.update(stage=self.query_stage, errorType=type(error).__name__,
                       error=safe(error), stdout=safe(getattr(error, "output", None)),
                       stderr=safe(getattr(error, "stderr", None)))
            raise
        finally:
            with (self.report / "native-query-attempts.jsonl").open("a") as output:
                output.write(json.dumps(row) + "\n")

    def query_once(self, expected):
        assert self.query_root
        self.query_stage = "verify_published_app_endpoint"
        if self.endpoint() != expected:
            return None
        # A cookie copy stays only in this disposable shell-owned directory.
        # The unmodified client reads it and calls the actual Android app's IPC.
        self.query_stage = "copy_private_endpoint_into_disposable_shell_root"
        owner = self.run("shell", "run-as", PACKAGE, "cat", expected["sandboxEndpoint"])
        record = json.loads(owner)
        self.query_cookie = record.get("ipc_cookie")
        assert record["pid"] == expected["pid"] and record["id"] == expected["identity"]
        self.run("shell", "cat > " + self.query_root + "/root/.khor/endpoint.json", input=owner)
        self.run("shell", "chmod", "600", self.query_root + "/root/.khor/endpoint.json")
        self.query_stage = "run_actual_native_node_client"
        output = self.run("shell", "env", "HOME=" + self.query_root + "/home",
                          "KHOR_RUNTIME_DIR=" + self.query_root + "/runtime",
                          self.query_root + "/query", self.query_root + "/root", timeout=12)
        self.query_stage = "decode_native_reply"
        view = json.loads(output)
        assert isinstance(view["home_connected"], bool) and isinstance(view["peers"], list)
        assert self.endpoint() == expected
        files = self.run("shell", "find", self.query_root + "/root", "-type", "f").splitlines()
        assert files == [self.query_root + "/root/.khor/endpoint.json"], files
        return {"homeConnected": view["home_connected"], "peers": len(view["peers"]),
                "sameAppPidAndBirth": True, "standaloneFallback": False}

    def journal(self):
        return self.run("shell", "run-as", PACKAGE, "cat", "files/.khor/journal/here.jsonl")

    def journal_mark(self):
        return self.journal()

    def node_event(self, mark, event):
        def read():
            current = self.journal()
            assert current.startswith(mark), "the measured app journal was replaced"
            for line in current[len(mark):].splitlines():
                try:
                    value = json.loads(line)
                except ValueError:
                    continue
                if value.get("e") == event:
                    return value
            return None
        value = wait("the native node's " + event + " journal entry", read, 90)
        self.event("node_" + event, journal=value)

    def close_query(self):
        if self.query_root:
            self.run("shell", "rm", "-rf", self.query_root)

    def launch(self, activity):
        return self.run("shell", "am", "start", "-W", "-n", f"{PACKAGE}/{activity}")

    def filtered_logs(self, pid):
        rows = self.run("logcat", "-d", "--pid", str(pid), "-v", "threadtime").splitlines()
        keep = re.compile(r"khor (?:front|app|resume)|FATAL EXCEPTION|Rust panic", re.IGNORECASE)
        self.logs.update(row for row in rows if keep.search(row))
        (self.report / "khor-logcat.txt").write_text("\n".join(sorted(self.logs)) + "\n")

    def failure_diagnostics(self, pid):
        def redact(text):
            if self.query_cookie:
                text = text.replace(self.query_cookie, "<redacted>")
            return re.sub(r'("ipc_cookie"\s*:\s*")[^"]*(")', r'\1<redacted>\2', text)
        # This is a newly installed synthetic fixture. Preserve the actual
        # server's panic/protocol errors, which the UI-only filter omits.
        for name, operation in [
            ("app-pid-logcat.txt", lambda: self.run("logcat", "-b", "all", "-d", "--pid", str(pid), "-v", "threadtime")),
            ("app-journal.jsonl", self.journal),
            ("app-activity.txt", self.running_activity),
        ]:
            try:
                content = operation()
            except (subprocess.SubprocessError, AssertionError) as error:
                content = f"diagnostic failed: {type(error).__name__}: {error}"
            (self.report / name).write_text(redact(content) + "\n")


def run_installed(apk, report, serial):
    package = json.loads((report / "apk.json").read_text())
    assert package["sha256"] == digest(apk)
    emu = Emulator(serial, report)
    wait("Android boot completion", lambda: emu.run("shell", "getprop", "sys.boot_completed") == "1", 600)
    emu.event("booted", sdk=emu.run("shell", "getprop", "ro.build.version.sdk"),
              abi=emu.run("shell", "getprop", "ro.product.cpu.abi"))
    # Run the actual Android implementation, including subprocess contention.
    contract = json.loads((report / "file-lock-binary.json").read_text())
    binary = Path(contract["path"])
    assert digest(binary) == contract["sha256"]
    remote = emu.run("shell", "mktemp", "-d", "/data/local/tmp/khor-file-lock.XXXXXXXX")
    assert re.fullmatch(r"/data/local/tmp/khor-file-lock\.[A-Za-z0-9]+", remote)
    try:
        emu.run("push", str(binary), remote + "/tests", timeout=120)
        emu.run("shell", "chmod", "700", remote, remote + "/tests")
        assert emu.run("shell", "sha256sum", remote + "/tests").split()[0] == contract["sha256"]
        output = emu.run("shell", "env", "TMPDIR=" + remote,
                         remote + "/tests", "file_lock::tests", "--test-threads=1", "--nocapture", timeout=120)
        (report / "file-lock-tests.log").write_text(output + "\n")
        assert "test result: ok. 4 passed; 0 failed; 0 ignored;" in output, output
        emu.event("file_lock_contract", sha256=contract["sha256"], passed=4,
                  subprocessContention=True, releaseAndSharedLocks=True)
    except subprocess.CalledProcessError as error:
        (report / "file-lock-tests.log").write_text(error.output + "\n")
        raise
    finally:
        emu.run("shell", "rm", "-rf", remote)
    # These execute the Android no-replace publication implementation, including
    # the original 16-process race and concurrent readers in four rounds. The
    # worker is excluded from the parent inventory and invoked by that test.
    contract = json.loads((report / "identity-binary.json").read_text())
    binary = Path(contract["path"])
    assert digest(binary) == contract["sha256"]
    remote = emu.run("shell", "mktemp", "-d", "/data/local/tmp/khor-identity.XXXXXXXX")
    assert re.fullmatch(r"/data/local/tmp/khor-identity\.[A-Za-z0-9]+", remote)
    try:
        emu.run("push", str(binary), remote + "/tests", timeout=120)
        emu.run("shell", "chmod", "700", remote, remote + "/tests")
        emu.run("shell", "mkdir", remote + "/home", remote + "/runtime")
        assert emu.run("shell", "sha256sum", remote + "/tests").split()[0] == contract["sha256"]
        output = emu.run("shell", "env", "TMPDIR=" + remote, "HOME=" + remote + "/home",
                         "KHOR_RUNTIME_DIR=" + remote + "/runtime", remote + "/tests",
                         "identity::tests", "--skip", "identity::tests::creation_child",
                         "--test-threads=1", "--nocapture", timeout=180)
        (report / "identity-tests.log").write_text(output + "\n")
        assert "test result: ok. 9 passed; 0 failed; 0 ignored;" in output, output
        emu.event("identity_contract", sha256=contract["sha256"], passed=9,
                  subprocessCreators=16, rounds=4, concurrentReaders=True,
                  privateCompletePublication=True, winnerNeverReplaced=True)
    except subprocess.CalledProcessError as error:
        (report / "identity-tests.log").write_text(error.output + "\n")
        raise
    finally:
        emu.run("shell", "rm", "-rf", remote)
    emu.run("shell", "input", "keyevent", "82")
    assert "Success" in emu.run("install", apk, timeout=120)
    assert emu.run("shell", "pm", "path", PACKAGE).startswith("package:")
    emu.event("installed", sha256=package["sha256"])
    launch = emu.launch(package["activity"])
    (report / "launch.txt").write_text(launch + "\n")
    try:
        emu.prepare_query()
        before = wait("the app's native resident endpoint", emu.endpoint, 120)
        emu.event("app_endpoint_published", resident=before)
        first_query = wait("the initial native IPC connections reply", lambda: emu.query(before), 45)
        emu.event("first_launch", resident=before, nativeConnections=first_query)
        wait("Khor activity in front", lambda: PACKAGE + "/" in emu.running_activity(), 35)
        mark = emu.journal_mark()
        emu.run("shell", "input", "keyevent", "KEYCODE_HOME")
        away = wait("another foreground activity",
                    lambda: (top if (top := emu.running_activity()) and PACKAGE + "/" not in top else None), 35)
        assert emu.endpoint() == before
        emu.node_event(mark, "rest")
        emu.event("background", topActivity=away, resident=before)
        emu.filtered_logs(before["pid"])
        mark = emu.journal_mark()
        assert "Status: ok" in emu.launch(package["activity"])
        wait("the app foregrounding again",
             lambda: PACKAGE + "/" in emu.running_activity(), 35)
        assert emu.endpoint() == before
        emu.node_event(mark, "front")
        resumed_query = wait("the resumed native IPC connections reply", lambda: emu.query(before), 45)
        emu.filtered_logs(before["pid"])
        emu.event("foreground", resident=before, nativeConnections=resumed_query)
        emu.run("shell", "am", "force-stop", PACKAGE)
        assert "Status: ok" in emu.launch(package["activity"])
        after = wait("the replacement app process and the same identity",
                     lambda: (r if (r := emu.endpoint()) and r["startTicks"] != before["startTicks"] else None), 120)
        assert after["identity"] == before["identity"]
        relaunched_query = wait("the relaunched native IPC connections reply", lambda: emu.query(after), 45)
        emu.event("relaunched", resident=after, nativeConnections=relaunched_query)
        emu.filtered_logs(after["pid"])
        front = sorted(row for row in emu.logs if "khor front:" in row)
        write(report / "installed.json", {"emulator": serial, "apk": package["sha256"],
                                          "initial": before, "relaunched": after,
                                          "foregroundBackgroundVerified": True,
                                          "nativeNodeRestFrontVerified": True,
                                          "nativeIpcQueries": [first_query, resumed_query, relaunched_query],
                                          "nodeLifecycleMessages": front})
    except Exception:
        try:
            pid = emu.pid()
            emu.filtered_logs(pid)
            emu.failure_diagnostics(pid)
        except (subprocess.SubprocessError, AssertionError):
            pass
        raise
    finally:
        emu.close_query()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("package", "installed"))
    parser.add_argument("apk", type=Path)
    parser.add_argument("report", type=Path)
    parser.add_argument("--serial")
    args = parser.parse_args()
    if args.mode == "package":
        package_check(args.apk, args.report)
    else:
        run_installed(args.apk, args.report, args.serial)
