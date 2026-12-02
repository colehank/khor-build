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
                                "desktopExecutables": [], "fileProviderClass": "cloud.khor.files.KhorFileProvider"})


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

    def run(self, *args, timeout=30):
        return subprocess.check_output([*self.adb, *args], text=True, timeout=timeout,
                                       stderr=subprocess.PIPE).strip()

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

    def launch(self, activity):
        return self.run("shell", "am", "start", "-W", "-n", f"{PACKAGE}/{activity}")

    def filtered_logs(self, pid):
        rows = self.run("logcat", "-d", "--pid", str(pid), "-v", "threadtime").splitlines()
        keep = re.compile(r"khor (?:front|app|resume)|FATAL EXCEPTION|Rust panic", re.IGNORECASE)
        self.logs.update(row for row in rows if keep.search(row))
        (self.report / "khor-logcat.txt").write_text("\n".join(sorted(self.logs)) + "\n")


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
    emu.run("shell", "input", "keyevent", "82")
    assert "Success" in emu.run("install", apk, timeout=120)
    assert emu.run("shell", "pm", "path", PACKAGE).startswith("package:")
    emu.event("installed", sha256=package["sha256"])
    launch = emu.launch(package["activity"])
    (report / "launch.txt").write_text(launch + "\n")
    try:
        before = wait("the app's native resident endpoint", emu.endpoint, 120)
        emu.event("first_launch", resident=before)
        wait("Khor activity in front", lambda: PACKAGE + "/" in emu.running_activity(), 35)
        emu.run("shell", "input", "keyevent", "KEYCODE_HOME")
        away = wait("another foreground activity",
                    lambda: (top if (top := emu.running_activity()) and PACKAGE + "/" not in top else None), 35)
        assert emu.endpoint() == before
        emu.event("background", topActivity=away, resident=before)
        emu.filtered_logs(before["pid"])
        assert "Status: ok" in emu.launch(package["activity"])
        wait("the app foregrounding again",
             lambda: PACKAGE + "/" in emu.running_activity(), 35)
        assert emu.endpoint() == before
        emu.filtered_logs(before["pid"])
        emu.event("foreground", resident=before)
        emu.run("shell", "am", "force-stop", PACKAGE)
        assert "Status: ok" in emu.launch(package["activity"])
        after = wait("the replacement app process and the same identity",
                     lambda: (r if (r := emu.endpoint()) and r["startTicks"] != before["startTicks"] else None), 120)
        assert after["identity"] == before["identity"]
        emu.filtered_logs(after["pid"])
        front = sorted(row for row in emu.logs if "khor front:" in row)
        write(report / "installed.json", {"emulator": serial, "apk": package["sha256"],
                                          "initial": before, "relaunched": after,
                                          "foregroundBackgroundVerified": True,
                                          "nodeLifecycleMessages": front})
    except Exception:
        try:
            emu.filtered_logs(emu.pid())
        except (subprocess.SubprocessError, AssertionError):
            pass
        raise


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
