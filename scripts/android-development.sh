#!/usr/bin/env bash
set -Eeuo pipefail
umask 077
phase=$1
root=$RUNNER_TEMP
evidence=$root/android-evidence
product=$root/android-product
control=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$evidence"
export JAVA_HOME="$JAVA_HOME_17_X64"
export PATH="$JAVA_HOME/bin:$ANDROID_HOME/platform-tools:$PATH"
export NDK_HOME="$ANDROID_NDK_HOME"
export ANDROID_USER_HOME="$root/android-home"
export ANDROID_AVD_HOME="$ANDROID_USER_HOME/avd"
export GRADLE_USER_HOME="$root/android-gradle"
mkdir -p "$ANDROID_AVD_HOME" "$GRADLE_USER_HOME"

if [[ $phase == build ]]; then
    package=$root/source-package
    cp "$package/source.json" "$evidence/source.json"
    git clone --quiet --no-hardlinks "$package/source.git" "$product"
    python3 - "$product" "$evidence/source.json" <<'PYTHON'
import json
import os
from pathlib import Path
import subprocess
import sys

product = Path(sys.argv[1])
source = json.loads(Path(sys.argv[2]).read_text())
def git(*args):
    return subprocess.check_output(["git", "-C", product, *args], text=True).strip()
assert source["snapshot_commit"] == os.environ["EXPECTED_SNAPSHOT"]
assert not source["dirty"]
assert git("rev-parse", "HEAD") == source["build_commit"]
assert git("rev-parse", "HEAD^{tree}") == source["tree"]
assert not git("status", "--porcelain")
PYTHON
    export CARGO_TARGET_DIR="$root/android-target"
    export KHOR_BUILD_SOURCE
    KHOR_BUILD_SOURCE=$(jq -r '.build_commit' "$evidence/source.json")
    rustc --version >"$evidence/rustc.txt"
    java -version >"$evidence/java.txt" 2>&1
    cat "$NDK_HOME/source.properties" >"$evidence/ndk.properties"
    df -h "$root" >"$evidence/build-disk-before.txt"
    cd "$product/apps/gui"
    timeout 20m npm ci 2>&1 | tee "$evidence/npm.log"
    timeout 4m npm run tauri -- android init --ci --skip-targets-install 2>&1 | tee "$evidence/android-init.log"
    timeout 210m npm run tauri -- android build --debug --target x86_64 --apk --ci 2>&1 | tee "$evidence/android-build.log"
    git -C "$product" diff --exit-code -- Cargo.lock apps/gui/package-lock.json
    mapfile -t apks < <(find "$product/apps/gui/src-tauri/gen/android/app/build/outputs/apk" -type f -name '*debug.apk')
    [[ ${#apks[@]} == 1 ]]
    printf '%s\n' "${apks[0]}" >"$root/khor-debug-apk.path"
    python3 "$control/check-android-runtime.py" package "${apks[0]}" "$evidence"
    cd "$product"
    linker="$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/x86_64-linux-android24-clang"
    [[ -x $linker ]]
    export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER="$linker"
    export CC_x86_64_linux_android="$linker"
    export CXX_x86_64_linux_android="${linker%clang}clang++"
    export AR_x86_64_linux_android="$(dirname "$linker")/llvm-ar"
    [[ -x $AR_x86_64_linux_android ]]
    export CARGO_BUILD_JOBS=1
    timeout 15m cargo test --locked -p khor-runtime --lib file_lock::tests \
        --target x86_64-linux-android --no-run --message-format=json \
        >"$evidence/file-lock-build.jsonl" 2>"$evidence/file-lock-build.log"
    timeout 45m cargo test --locked -p khor-net --lib identity::tests \
        --target x86_64-linux-android --no-run --message-format=json \
        >"$evidence/identity-build.jsonl" 2>"$evidence/identity-build.log"
    timeout 45m cargo build --locked -p khor-node --example simulator_resident \
        --target x86_64-linux-android --message-format=json \
        >"$evidence/node-client-build.jsonl" 2>"$evidence/node-client-build.log"
    python3 - "$evidence" <<'PYTHON'
import hashlib
import json
from pathlib import Path
import sys
report = Path(sys.argv[1])
for label, target, kind in [("file-lock", "khor_runtime", "lib"),
                            ("identity", "khor_net", "lib"),
                            ("node-client", "simulator_resident", "example")]:
    artifacts = [json.loads(line) for line in (report / (label + "-build.jsonl")).read_text().splitlines()]
    tests = [a for a in artifacts if a.get("reason") == "compiler-artifact"
             and a.get("target", {}).get("name") == target
             and a["target"]["kind"] == [kind] and a.get("executable")
             and (label == "node-client" or a.get("profile", {}).get("test"))]
    assert len(tests) == 1, tests
    binary = Path(tests[0]["executable"])
    assert binary.is_file()
    with binary.open("rb") as f:
        digest = hashlib.file_digest(f, "sha256").hexdigest()
    (report / (label + "-binary.json")).write_text(json.dumps({"path": str(binary),
        "sha256": digest, "bytes": binary.stat().st_size}, indent=2) + "\n")
PYTHON
    git diff --exit-code -- Cargo.lock
    python3 - "$root/android-test-package" "$evidence" "${apks[0]}" <<'PYTHON'
import hashlib
import json
from pathlib import Path
import shutil
import sys

package, report, apk = map(Path, sys.argv[1:])
package.mkdir(mode=0o700)
files = {"khor-debug.apk": apk}
for label in ("file-lock", "identity", "node-client"):
    contract = json.loads((report / (label + "-binary.json")).read_text())
    files[label] = Path(contract["path"])
manifest = {"source": json.loads((report / "source.json").read_text()), "files": {}}
for name, original in files.items():
    frozen = package / name
    shutil.copy2(original, frozen)
    with original.open("rb") as stream:
        before = hashlib.file_digest(stream, "sha256").hexdigest()
    with frozen.open("rb") as stream:
        after = hashlib.file_digest(stream, "sha256").hexdigest()
    assert before == after
    manifest["files"][name] = {"sha256": after, "bytes": frozen.stat().st_size}
(package / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
PYTHON
    df -h "$root" >"$evidence/build-disk-after.txt"
    exit
fi

[[ $phase == emulator ]]
image='system-images;android-35;google_apis;x86_64'
sdkmanager=$(find "$ANDROID_HOME/cmdline-tools" -path '*/bin/sdkmanager' -type f | sort -V | tail -n 1)
[[ -x $sdkmanager ]]
timeout 25m "$sdkmanager" --install emulator "$image" 2>&1 | tee "$evidence/sdk-install.log"
emulator="$ANDROID_HOME/emulator/emulator"
[[ -c /dev/kvm ]]
if [[ ! -r /dev/kvm || ! -w /dev/kvm ]]; then
    sudo setfacl -m "u:$(id -un):rw" /dev/kvm
fi
"$emulator" -accel-check >"$evidence/emulator-accel.log" 2>&1
printf 'no\n' | timeout 5m "$(dirname "$sdkmanager")/avdmanager" create avd -n khor-runtime -k "$image"
adb start-server
[[ $(adb devices | awk 'NR>1 && NF {print $1}') == '' ]]
serial=emulator-5554
"$emulator" -avd khor-runtime -port 5554 -no-window -no-audio -no-boot-anim -no-snapshot -gpu swiftshader_indirect -memory 3072 -cores 2 >"$evidence/emulator.log" 2>&1 &
emulator_pid=$!
cleanup() {
    local rc=$?
    trap - EXIT
    timeout 8s adb -s "$serial" emu kill >/dev/null 2>&1 || true
    if kill -0 "$emulator_pid" 2>/dev/null; then
        kill "$emulator_pid" 2>/dev/null || true
    fi
    wait "$emulator_pid" 2>/dev/null || true
    exit "$rc"
}
trap cleanup EXIT
apk=$(cat "$root/khor-debug-apk.path")
python3 "$control/check-android-runtime.py" installed "$apk" "$evidence" --serial "$serial"
