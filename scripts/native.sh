#!/bin/bash
set -euo pipefail
source /Users/z13/khor-builder/env.sh
python3 -c 'import hashlib,sys; assert sys.version_info >= (3,11) and hasattr(hashlib,"file_digest"), "Builder needs Python 3.11 or newer"'
export GIT_CONFIG_GLOBAL=/dev/null
export CARGO_TERM_COLOR=never
export CARGO_HTTP_MULTIPLEXING=false
unset RUST_MIN_STACK TOKIO_WORKER_THREADS
if [[ ! "$SOURCE_SHA" =~ ^[0-9a-f]{40}$ ]]; then
  echo 'source_sha must be a full lowercase Git commit SHA' >&2
  exit 2
fi
source_dir=/Users/z13/khor-builder/work/khor
source_repo="$SOURCE_PACKAGE/source.git"
test "$(git --git-dir="$source_repo" rev-parse HEAD)" = "$SOURCE_SHA"
if [[ ! -d "$source_dir/.git" ]]; then
  git init "$source_dir"
  git -C "$source_dir" remote add origin https://github.com/colehank/khor.git
fi
if [[ -n "$(git -C "$source_dir" status --porcelain --untracked-files=no)" ]]; then
  echo 'Tracked source edits exist; preserving them and refusing checkout' >&2
  exit 2
fi
git -C "$source_dir" -c protocol.file.allow=always fetch --depth=1 --update-shallow "$source_repo" "$SOURCE_SHA"
git -C "$source_dir" checkout --detach "$SOURCE_SHA"
test "$(git -C "$source_dir" rev-parse HEAD)" = "$SOURCE_SHA"
cd "$source_dir"
export KHOR_BUILD_SOURCE="$SOURCE_SHA"
mkdir -p "$REPORT_DIR" /Users/z13/khor-builder/cache/agent
python3 -B - "$REPORT_DIR/runtime-input-tests.json" <<'PREFLIGHT'
from pathlib import Path
import hashlib,json,sys
paths=['apps/gui/core/tests/resident_pair.rs','apps/gui/core/tests/network_owner.rs','apps/gui/core/tests/account_owner.rs','apps/gui/core/tests/account_registration.rs','apps/gui/core/tests/account_cancel.rs','crates/node/src/face_network_tests.rs','crates/node/src/face_accounts_tests.rs','apps/gui/core/tests/trust_owner.rs','crates/node/src/face_trust.rs','crates/node/src/face_trust_tests.rs','apps/gui/scripts/check-mobile-static.mjs','apps/gui/core/tests/journal_owner.rs','apps/gui/core/tests/journal_resident.rs','crates/node/src/face_reads_journal_tests.rs','crates/node/src/face_reads.rs','crates/node/src/journal.rs','crates/node/src/ipc.rs','crates/cli/tests/add_ssh.rs','scripts/check-ssh-install.py','apps/gui/core/tests/journal_report_owner.rs','crates/node/src/face_journal_report.rs','crates/node/src/face_journal_report_tests.rs','crates/commands/src/lib.rs','apps/gui/core/src/api.rs']
paths += ['apps/gui/core/tests/usage_agents_owner.rs', 'apps/gui/core/tests/usage_agents_resident.rs', 'crates/node/src/face_reads_usage_agents_tests.rs', 'apps/gui/core/tests/face_choices_owner.rs', 'apps/gui/core/tests/face_choices_resident.rs', 'crates/node/src/face_reads_face_choices_tests.rs', 'apps/gui/core/src/lib.rs', 'apps/gui/src-tauri/src/lib.rs', 'crates/node/src/link.rs']
paths += ['crates/web/src/response_body.rs','crates/web/src/response_body_tests.rs','crates/web/src/http_transport.rs','crates/web/src/lib.rs','crates/web/tests/large_document_memory.rs']
paths += ['apps/gui/core/tests/quota_owner.rs', 'apps/gui/core/tests/subscription_owner.rs', 'apps/gui/core/tests/recognition_owner.rs', 'apps/gui/core/tests/command_tables.rs', 'apps/gui/core/tests/doctor_owner.rs', 'apps/gui/core/tests/doctor_frames.rs', 'apps/gui/core/tests/accounts_cli.rs', 'apps/gui/core/tests/accounts_cli_resident.rs', 'crates/node/src/face_accounts.rs', 'crates/node/src/face_accounts_cli_tests.rs', 'crates/node/src/face_doctor.rs', 'crates/node/src/doctor.rs', 'crates/node/src/doctor_execution.rs', 'crates/node/src/doctor_owner_tests.rs', 'crates/node/src/code.rs']
paths += ['apps/gui/core/tests/machine_log_owner.rs', 'apps/gui/core/tests/machine_log_resident.rs', 'crates/node/src/face_machine_log.rs', 'crates/node/src/face_machine_log_tests.rs', 'crates/node/src/face_machine_log/wire.rs', 'crates/node/src/local_metadata.rs', 'crates/node/src/local_metadata_tests.rs', 'apps/gui/core/tests/resident_metadata.rs', 'crates/node/src/client.rs']
paths += ['crates/node/src/lib.rs', 'crates/node/src/khor_agent_runtime.rs', 'crates/node/src/link/file_save.rs', 'crates/node/src/storage_io.rs', 'apps/gui/core/tests/resident_file_save.rs']
paths += ['apps/gui/core/tests/basic_control_owner.rs', 'apps/gui/core/tests/open_term_owner.rs', 'crates/node/src/face_control.rs', 'crates/node/src/post.rs']
missing=[p for p in paths if not Path(p).is_file()]
Path(sys.argv[1]).write_text(json.dumps({'missing':missing,'sha256':{p:hashlib.sha256(Path(p).read_bytes()).hexdigest() for p in paths if p not in missing}},indent=2)+'\n')
assert not missing,('Required runtime test sources absent',missing)
PREFLIGHT
export KHOR_AGENT_BUNDLE=/Users/z13/khor-builder/cache/agent/khor-agent-native
export KHOR_TEST_AGENT_BIN="$KHOR_AGENT_BUNDLE"
export KHOR_TEST_MCP_EXECUTABLE="$CARGO_TARGET_DIR/debug/khor"
export KHOR_RUNTIME_DIR="$RUNNER_TEMP/runtime-images-$GITHUB_RUN_ID"
printf '%s\n' "$SOURCE_SHA" > "$REPORT_DIR/source-sha.txt"
run_tests() {
  local name=$1
  shift
  cargo test --locked "$@" -- --test-threads=1 2>&1 | tee "$REPORT_DIR/$name.log"
  grep -Eq '^test result: ok\. [1-9][0-9]* passed;' "$REPORT_DIR/$name.log"
}
sync_swift_mirror() {
  local prepared="$SOURCE_PACKAGE/swift-rs.git"
  local cached=/Users/z13/khor-builder/cache/git-mirrors/swift-rs.git
  local config=/Users/z13/.gitconfig
  test "$(git --git-dir="$prepared" rev-parse --is-bare-repository)" = true
  mkdir -p "$(dirname "$cached")"
  if [[ -d "$cached" ]]; then
    git -c protocol.file.allow=always --git-dir="$cached" fetch --force --prune "$prepared" '+refs/*:refs/*'
  else
    git -c protocol.file.allow=always clone --mirror "$prepared" "$cached"
  fi
  git --git-dir="$cached" symbolic-ref HEAD "$(git --git-dir="$prepared" symbolic-ref HEAD)"
  test "$(git --git-dir="$cached" rev-parse HEAD)" = "$(cat "$SOURCE_PACKAGE/swift-rs-sha.txt")"
  if [[ -L "$config" || ( -e "$config" && ( ! -f "$config" || ! -O "$config" ) ) ]]; then
    echo 'Preserving an unexpected global Git configuration' >&2
    exit 2
  fi
  git config --file "$config" "url.file://$cached.insteadOf" https://github.com/Brendonovich/swift-rs
  env -u GIT_CONFIG_GLOBAL -u GIT_CONFIG_COUNT -u GIT_CONFIG_KEY_0 -u GIT_CONFIG_VALUE_0 GIT_ALLOW_PROTOCOL=file \
    git -c credential.helper= ls-remote https://github.com/Brendonovich/swift-rs HEAD > "$REPORT_DIR/swift-global-mirror.txt"
  grep -q "$(cat "$SOURCE_PACKAGE/swift-rs-sha.txt")" "$REPORT_DIR/swift-global-mirror.txt"
  cp "$SOURCE_PACKAGE/swift-rs-sha.txt" "$REPORT_DIR/swift-rs-sha.txt"
}
case "${CHECK:-full}" in
  borrow)
    rustfmt --edition 2024 --emit stdout apps/gui/core/src/web.rs > "$REPORT_DIR/formatted-web.rs"
    rustfmt --edition 2024 --emit stdout apps/gui/src-tauri/src/phone_page.rs > "$REPORT_DIR/formatted-phone_page.rs"
    rustfmt --edition 2024 --config skip_children=true --emit stdout apps/gui/src-tauri/src/lib.rs > "$REPORT_DIR/formatted-lib.rs"
    run_tests borrowed-loopback -p khor-gui-core --lib web::loopback_tests
    webkit_fixture=apps/gui/core/tests/fixtures/webkit_loopback.swift
    if [[ ! -f "$webkit_fixture" ]]; then
      webkit_fixture="$SOURCE_PACKAGE/webkit-loopback.swift"
    fi
    xcrun swiftc -swift-version 5 "$webkit_fixture" -o "$REPORT_DIR/webkit-probe"
    export KHOR_WEBKIT_PROBE="$REPORT_DIR/webkit-probe"
    cargo test --locked -p khor-gui-core --lib web::loopback_tests::native_webkit_reaches_the_borrowed_loopback_origin -- --ignored --test-threads=1 2>&1 | tee "$REPORT_DIR/borrowed-native-webkit.log"
    grep -Eq '^test result: ok\. 1 passed;' "$REPORT_DIR/borrowed-native-webkit.log"
    npm ci --prefix apps/gui
    npm run build --prefix apps/gui
    cargo check --locked -p khor-gui --lib
    sync_swift_mirror
    rustup target add aarch64-apple-ios
    export GIT_CONFIG_COUNT=1
    export GIT_CONFIG_KEY_0="url.file://$SOURCE_PACKAGE/swift-rs.git.insteadOf"
    export GIT_CONFIG_VALUE_0=https://github.com/Brendonovich/swift-rs
    cargo check --locked -p khor-gui --lib --target aarch64-apple-ios
    exit 0
    ;;
  session-startup)
    python3 "$SOURCE_PACKAGE/session-startup.py"
    exit 0
    ;;
  dependencies)
    sync_swift_mirror
    exit 0
    ;;
  release-preflight|ios-release-preflight)
    if [[ "$CHECK" = ios-release-preflight ]]; then
      export KHOR_PREFLIGHT_PHASE=ios
    fi
    test "$(git --git-dir="$SOURCE_PACKAGE/swift-rs.git" rev-parse --is-bare-repository)" = true
    sync_swift_mirror
    export GIT_CONFIG_COUNT=1
    export GIT_CONFIG_KEY_0="url.file://$SOURCE_PACKAGE/swift-rs.git.insteadOf"
    export GIT_CONFIG_VALUE_0=https://github.com/Brendonovich/swift-rs
    python3 "$SOURCE_PACKAGE/release-preflight.py"
    exit 0
    ;;
  cli-update-lab)
    npm ci --prefix apps/agent
    node apps/agent/build.mjs aarch64-apple-darwin "$KHOR_AGENT_BUNDLE"
    npm ci --prefix apps/gui
    python3 "$SOURCE_PACKAGE/cli-update-lab.py"
    exit 0
    ;;
  update-lab|update-lab-interrupt)
    if [[ "$CHECK" = update-lab-interrupt ]]; then
      export KHOR_UPDATE_LAB_CASE=interrupt
    fi
    npm ci --prefix apps/agent
    node apps/agent/build.mjs aarch64-apple-darwin "$KHOR_AGENT_BUNDLE"
    npm ci --prefix apps/gui
    npm run build --prefix apps/gui
    cargo test --locked -p khor-gui --lib updater_package::tests -- --test-threads=1 2>&1 | tee "$REPORT_DIR/updater-initialization.log"
    python3 "$SOURCE_PACKAGE/update-lab.py"
    exit 0
    ;;
  files)
    test "$(git --git-dir="$SOURCE_PACKAGE/swift-rs.git" rev-parse --is-bare-repository)" = true
    cp "$SOURCE_PACKAGE/swift-rs-sha.txt" "$REPORT_DIR/swift-rs-sha.txt"
    run_tests original-file-handoff -p khor-gui-core --lib file_handoff::tests
    npm ci --prefix apps/gui
    npm run build --prefix apps/gui
    cargo check --locked -p khor-gui --lib
    rustup target add aarch64-apple-ios
    export GIT_CONFIG_COUNT=1
    export GIT_CONFIG_KEY_0="url.file://$SOURCE_PACKAGE/swift-rs.git.insteadOf"
    export GIT_CONFIG_VALUE_0=https://github.com/Brendonovich/swift-rs
    cargo check --locked -p khor-gui --lib --target aarch64-apple-ios
    exit 0
    ;;
  ssh-evidence)
    python3 - "$CARGO_TARGET_DIR/tmp" "$REPORT_DIR" <<'PYSSH'
import json, shutil, sys
from pathlib import Path
root, report = map(Path, sys.argv[1:])
cases = sorted(root.glob("add-ssh-*"), key=lambda p: p.stat().st_mtime, reverse=True)
assert cases, "No retained SSH fixture"
case = cases[0]
for name in ["origin.log", "sponsor.log"]:
    path = case / name
    if path.is_file():
        shutil.copyfile(path, report / ("ssh-" + name))
summary = {"fixture": str(case), "endpoints": {}}
for node in ["origin", "sponsor"]:
    path = case / node / ".khor/endpoint.json"
    if path.is_file():
        value = json.loads(path.read_text())
        summary["endpoints"][node] = {k: value.get(k) for k in ["pid", "addrs", "app"]}
(report / "ssh-fixture-summary.json").write_text(json.dumps(summary, indent=2) + "\n")
PYSSH
    exit 0
    ;;
  ssh)
    npm ci --prefix apps/agent
    (cd apps/agent && node build.mjs aarch64-apple-darwin "$KHOR_AGENT_BUNDLE")
    test -x "$KHOR_AGENT_BUNDLE"
    npm ci --prefix apps/gui
    npm run build --prefix apps/gui
    python3 scripts/check-ssh-install.py --output "$REPORT_DIR/ssh-native"
    exit 0
    ;;
  startup)
    python3 - "$CARGO_TARGET_DIR/debug/khor" "$REPORT_DIR" <<'PYSTARTUP'
import json, os, shutil, signal, subprocess, sys, tempfile, time
from pathlib import Path
program, report = sys.argv[1], Path(sys.argv[2])
with tempfile.TemporaryDirectory(prefix="khor-startup-profile-") as home:
    timings = []
    for index in range(3):
        candidate = Path(home) / f"cold-candidate-{index}"
        shutil.copyfile(program, candidate)
        candidate.chmod(0o700)
        before_spawn = time.monotonic()
        cold = subprocess.Popen([str(candidate), "_runtime_info"], env={}, start_new_session=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        spawned = time.monotonic()
        try:
            cold_out, cold_err = cold.communicate(timeout=20)
        finally:
            if cold.poll() is None:
                cold.kill()
                cold.wait()
        timings.append({"spawn_seconds": spawned - before_spawn, "execution_seconds": time.monotonic() - spawned, "returncode": cold.returncode, "stdout_bytes": len(cold_out), "stderr": cold_err.decode()})
        candidate.unlink()
    (report / "cold-candidate-timing.json").write_text(json.dumps(timings, indent=2) + "\n")
    copied = Path(home) / "khor-copy"
    shutil.copyfile(program, copied)
    copied.chmod(0o700)
    started = time.monotonic()
    probe = subprocess.Popen([str(copied), "_runtime_info"], env={}, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    try:
        time.sleep(0.5)
        if probe.poll() is None:
            subprocess.run(["/usr/bin/sample", str(probe.pid), "2", "-file", str(report / "copied-probe-sample.txt")], timeout=10, check=False)
        out, err = probe.communicate(timeout=20)
    finally:
        if probe.poll() is None:
            probe.kill()
            probe.wait()
    (report / "copied-probe.json").write_text(json.dumps({"seconds": time.monotonic() - started, "returncode": probe.returncode, "stdout": out.decode(), "stderr": err.decode()}, indent=2) + "\n")
    env = dict(os.environ, KHOR_HOME=home, KHOR_NAME="startup-profile", KHOR_WEB_PORT="0", KHOR_RUNTIME_DIR=str(Path(home) / "runtime"))
    env.pop("KHOR_SESSION", None)
    process = subprocess.Popen([program, "serve"], env=env, start_new_session=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    try:
        time.sleep(5)
        if process.poll() is None:
            subprocess.run(["/usr/bin/sample", str(process.pid), "2", "-file", str(report / "startup-sample.txt")], timeout=10, check=False)
    finally:
        if process.poll() is None:
            os.killpg(process.pid, signal.SIGTERM)
        try:
            out, err = process.communicate(timeout=10)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            out, err = process.communicate(timeout=10)
        (report / "startup-stdout.txt").write_bytes(out)
        (report / "startup-stderr.txt").write_bytes(err)
print("Startup profiling completed; this diagnostic does not replace keeper acceptance.")
PYSTARTUP
    exit 0
    ;;
  approval|close|pair)
    test -x "$KHOR_AGENT_BUNDLE"
    # Targeted checks do not replace full provenance, frontend or release gates.
    cargo test --locked -p khor-node --lib --no-run --message-format=json > "$REPORT_DIR/targeted-artifacts.json"
    python3 - "$CHECK" "$REPORT_DIR" <<'PYTEST'
import json, runpy, sys
from pathlib import Path
sys.path.insert(0, str(Path.cwd() / "scripts"))
supervisor = runpy.run_path("scripts/run-node-acceptance.py")
check, report = sys.argv[1], Path(sys.argv[2])
name = {
    "approval": "khor_agent::conversations::tests::approval_answers_reach_only_the_conversation_that_owns_the_run",
    "close": "khor_agent::runtime_close_tests::running_token_retry_is_idempotent_and_its_record_writer_blocks_close",
    "pair": "link::pairing::tests::unfinished_bootstrap_is_progress_and_never_a_false_completion",
}[check]
binary, _ = supervisor["select_binary"](report / "targeted-artifacts.json", Path.cwd())
arguments = [name, "--exact", "--nocapture", "--test-threads=1"] + (["--ignored"] if check == "close" else [])
result, raw = supervisor["run"](binary, arguments, report / f"{check}.log", Path.cwd())
supervisor["require_test_success"](raw, name, set())
(report / f"{check}-result.json").write_text(json.dumps(result, indent=2) + "\n")
print(raw)
PYTEST
    exit 0
    ;;
  contracts)
    test -x "$KHOR_AGENT_BUNDLE"
    run_tests acp-setup -p khor-node --lib acp_management::tests
    run_tests acp-process -p khor-node --lib acp_process::tests
    run_tests runtime-image -p khor-cli --test runtime_image
    run_tests agent-hook-retirement -p khor-cli --test run
    run_tests agent-recognition -p khor-node --lib recognition::tests
    run_tests agent-native-status -p khor-node --lib adaptor::claude::
    run_tests agent-native-unread -p khor-node --lib native_claude_state_supersedes_retired_hook_reports
    run_tests agent-terminal-seat -p khor-node --lib a_khor_terminal_wears_the_agent_inside_it
    run_tests agent-native-identity -p khor-node --lib a_native_status_file_identifies_the_vendor
    run_tests agent-roster -p khor-node --lib what_is_on_the_list_is_the_users_choice
    run_tests conversations -p khor-node --lib khor_agent::conversations::tests
    run_tests conversation-commands -p khor-gui-core --lib console::tests::slash_receipts
    run_tests pairing-progress -p khor-node --lib unfinished_bootstrap_is_progress
    exit 0
    ;;
  keeper)
    test -x "$KHOR_AGENT_BUNDLE"
    python3 - "$CARGO_TARGET_DIR/debug/khor" "$REPORT_DIR" <<'PYPROFILE'
import json, subprocess, sys, time
from pathlib import Path
program, report = sys.argv[1], Path(sys.argv[2])
started = time.monotonic()
with subprocess.Popen([program, "_runtime_check", program], stdout=subprocess.PIPE, stderr=subprocess.PIPE) as process:
    try:
        time.sleep(1)
        if process.poll() is None:
            subprocess.run(["/usr/bin/sample", str(process.pid), "2", "-file", str(report / "activation-sample.txt")], timeout=10, check=False)
        out, err = process.communicate(timeout=120)
    except BaseException:
        process.kill()
        process.wait()
        raise
result = {"seconds": time.monotonic() - started, "returncode": process.returncode, "stdout": out.decode(), "stderr": err.decode()}
(report / "activation-timing.json").write_text(json.dumps(result, indent=2) + "\n")
print(json.dumps(result))
PYPROFILE
    run_tests keeper -p khor-cli --test serve_keeper
    exit 0
    ;;
  full) ;;
  *) echo 'Unknown validation scope' >&2; exit 2 ;;
esac
python3 -m unittest discover -s scripts/tests -p test_native_provenance.py --verbose 2>&1 | tee "$REPORT_DIR/native-provenance-controls.log"
npm ci --prefix apps/agent
(cd apps/agent && node build.mjs aarch64-apple-darwin "$KHOR_AGENT_BUNDLE")
export KHOR_TEST_AGENT_BIN="$KHOR_AGENT_BUNDLE"
run_tests runtime-update-domain -p khor-runtime -p khor-update
run_tests sync-byte-and-version-contracts -p khor-sync --lib transfer::
run_tests sync-document-integration -p khor-sync --test transfer --test transfer_lookup --test doc_outbound --test doc_receive --test doc_apply --test doc_resume
run_tests acp-setup -p khor-node --lib acp_management::tests
run_tests acp-process -p khor-node --lib acp_process::tests
cargo test --locked -p khor-runtime actual_standalone_agent -- --ignored --nocapture --test-threads=1 2>&1 | tee "$REPORT_DIR/actual-agent-runtime.log"
run_tests semantic-media -p khor-node --lib adaptor::media::tests
run_tests semantic-claude -p khor-node --lib adaptor::claude::tests
run_tests semantic-codex -p khor-node --lib adaptor::codex::tests
run_tests setting-receipts -p khor-node --lib gui_host::setting_receipt_tests
run_tests full-khor-history -p khor-node --lib khor_agent::history::tests
run_tests redacted-summary -p khor-node --lib khor_agent::updates::tests
run_tests native-file-handoff -p khor-gui-core --lib file_handoff::
run_tests native-history-export -p khor-gui-core --lib history_export::
run_tests desktop-device-edits -p khor-node --test ipc device_edit
run_tests resident-device-api -p khor-gui-core --test device_edits
run_tests desktop-connections -p khor-gui-core --test connections
run_tests desktop-sync -p khor-gui-core --test resident_sync
# Existing Pair wire stays unchanged; same8 qualified Linux routing controls.
cargo test --locked -p khor-gui-core --test resident_pair -- --show-output --test-threads=1 2>&1 | tee "$REPORT_DIR/desktop-pair-owner.log"
grep -Eq '^test result: ok\. 8 passed; 0 failed; 0 ignored;' "$REPORT_DIR/desktop-pair-owner.log"
grep -Fq 'PAIR_OWNER actual_initialization_gate=true authenticated_pair_frame=true client_initialization_bypassed=true' "$REPORT_DIR/desktop-pair-owner.log"
grep -Fq 'PAIR_REPLY actual_authenticated_pair_frame=true returned_resident_name=true accepted_once=true' "$REPORT_DIR/desktop-pair-owner.log"
grep -Fq 'PAIR_LOST_DELIVERY actual_authenticated_pair_frame=true accepted_once=true reply_lost=true' "$REPORT_DIR/desktop-pair-owner.log"
grep -Fq 'PAIR_LOST_REPLY actual_pair_frame=true accepted_once=true no_second_identity=true' "$REPORT_DIR/desktop-pair-owner.log"
grep -Fq 'PAIR_API supplied_arc=true original_pause_before_ticket=true no_alternate_root=true' "$REPORT_DIR/desktop-pair-owner.log"
grep -Fq 'PAIR_LEGACY no_resident=true original_ticket_validation=true original_identity_path=true' "$REPORT_DIR/desktop-pair-owner.log"
# Same21 constructor/owner/privacy controls as qualified Linux. Recovery
# words remain on the explicit native command; no HTTP arm is introduced.
cargo test --locked -p khor-gui-core --test trust_owner -- --show-output --test-threads=1 2>&1 | tee "$REPORT_DIR/desktop-trust-owner.log"
grep -Eq '^test result: ok\. 21 passed; 0 failed; 0 ignored;' "$REPORT_DIR/desktop-trust-owner.log"
grep -Fq 'TRUST_CLI_PAIR actual_stdin_ticket=true accepted_once=true pending_hint_kept=true no_client_identity=true' "$REPORT_DIR/desktop-trust-owner.log"
grep -Fq 'TRUST_WORDS actual_typed_confirmation=true no_client_identity=true private_view_only=true' "$REPORT_DIR/desktop-trust-owner.log"
grep -Fq 'TRUST_PRIVACY web_recovery_words_refused=true no_identity=true' "$REPORT_DIR/desktop-trust-owner.log"
# Darwin executes the four portable real Node contracts. The actual FIFO
# contract remains Linux-specific and is never reported as a native pass.
cargo test --locked -p khor-node --lib face_trust::tests:: -- --show-output --test-threads=1 2>&1 | tee "$REPORT_DIR/resident-trust-events.log"
grep -Eq '^test result: ok\. 4 passed; 0 failed; 0 ignored;' "$REPORT_DIR/resident-trust-events.log"
grep -Fq 'TRUST_WIRE credentials_roundtrip=true debug_redacted=true bounded_named_reply=true' "$REPORT_DIR/resident-trust-events.log"
grep -Fq 'TRUST_INVITE actual_mint_instant=true hashed_token_path=true paused_before_owner_and_ticket=true' "$REPORT_DIR/resident-trust-events.log"
grep -Fq 'TRUST_WORDS_EFFECT actual_confirmation=true original_words_match=true only_unshown_cleared=true key_unchanged=true readers_woken=true' "$REPORT_DIR/resident-trust-events.log"
grep -Fq 'TRUST_LEAVE actual_tombstone_persisted_before_sync=true authenticated_sync_wait=true cancelled_caller_keeps_owner=true final_table_persisted=true own_workspace_and_keys_kept=true' "$REPORT_DIR/resident-trust-events.log"
# Exact stable journal owner, real resident TCP and portable physical controls.
# Linux FIFO and postaccept-fence tests remain separately recorded Linux tests.
cargo test --locked -p khor-gui-core --test journal_owner -- --show-output --test-threads=1 2>&1 | tee "$REPORT_DIR/desktop-journal-owner.log"
grep -Eq '^test result: ok\. 9 passed; 0 failed; 0 ignored;' "$REPORT_DIR/desktop-journal-owner.log"
grep -Fq 'JOURNAL_OWNER authenticated_once=true original_arguments=true no_client_identity=true original_json_shape=true' "$REPORT_DIR/desktop-journal-owner.log"
grep -Fq 'JOURNAL_LOST authenticated_once=true no_client_identity=true' "$REPORT_DIR/desktop-journal-owner.log"
grep -Fq 'JOURNAL_ARC actual_files=true original_filter_and_shape=true supplied_owner=true' "$REPORT_DIR/desktop-journal-owner.log"
grep -Fq 'JOURNAL_LEGACY original_files=true unsupported_operation_not_sent=true' "$REPORT_DIR/desktop-journal-owner.log"
grep -Fq 'JOURNAL_STANDALONE actual_files=true torn_tail_skipped=true original_filter_and_shape=true' "$REPORT_DIR/desktop-journal-owner.log"
grep -Fq 'JOURNAL_LARGE explicit_read_compatibility=true actual_files=true authenticated_once=true' "$REPORT_DIR/desktop-journal-owner.log"
cargo test --locked -p khor-gui-core --test journal_resident -- --show-output --test-threads=1 2>&1 | tee "$REPORT_DIR/desktop-journal-resident.log"
grep -Eq '^test result: ok\. 5 passed; 0 failed; 0 ignored;' "$REPORT_DIR/desktop-journal-resident.log"
grep -Fq 'JOURNAL_REAL_TCP actual_capability7=true actual_os_constructor_fence=true actual_api_rows=true original_fields_and_filter=true same_owner_and_identity=true' "$REPORT_DIR/desktop-journal-resident.log"
grep -Fq 'JOURNAL_REAL_AUTH actual_tcp_wrong_cookie_refused=true actual_api_after_refusal=true same_owner=true' "$REPORT_DIR/desktop-journal-resident.log"
grep -Fq 'JOURNAL_REAL_LARGE actual_resident_frame_overflow=true original_frame_limit=true explicit_local_read_fallback=true all_original_rows=true same_owner_and_identity=true' "$REPORT_DIR/desktop-journal-resident.log"
test "$(grep -Fc 'JOURNAL_RESIDENT_CLEANUP actual_serve_joined=true actual_tcp_closed=true' "$REPORT_DIR/desktop-journal-resident.log")" = 5
grep -Fq 'JOURNAL_REPORT_REAL_TCP actual_capability=true actual_os_constructor_fence=true actual_api_file=true original_all_machine_rows_and_path=true same_owner_and_identity=true' "$REPORT_DIR/desktop-journal-resident.log"
grep -Fq 'JOURNAL_REPORT_REAL_AUTH actual_tcp_bad_cookie_refused=true no_file_before_good_request=true actual_api_export_after_refusal=true same_owner_and_identity=true' "$REPORT_DIR/desktop-journal-resident.log"
test "$(grep -Fc 'JOURNAL_REAL_FENCE actual_os_lock_acquired=true constructor_refused=true' "$REPORT_DIR/desktop-journal-resident.log")" = 3
cargo test --locked -p khor-gui-core --test journal_report_owner -- --show-output --test-threads=1 2>&1 | tee "$REPORT_DIR/desktop-journal-report-owner.log"
grep -Eq '^test result: ok\. 15 passed; 0 failed; 0 ignored;' "$REPORT_DIR/desktop-journal-report-owner.log"
grep -Fq 'JOURNAL_REPORT_OWNER authenticated_once=true original_minutes=true original_json_path=true no_client_identity_or_report=true' "$REPORT_DIR/desktop-journal-report-owner.log"
grep -Fq 'JOURNAL_REPORT_LOST authenticated_once=true owner_file_written=true no_replay_or_client_identity=true' "$REPORT_DIR/desktop-journal-report-owner.log"
grep -Fq 'JOURNAL_REPORT_CLI authenticated_once=true original_minutes_and_saved_hint=true no_client_identity_or_report=true' "$REPORT_DIR/desktop-journal-report-owner.log"
grep -Fq 'JOURNAL_REPORT_CLI_LOST authenticated_once=true actual_owner_file=true no_replay_or_birth=true' "$REPORT_DIR/desktop-journal-report-owner.log"
test "$(grep -Fc 'JOURNAL_REPORT_CLI_LEGACY actual_file=true original_saved_and_birth_hints=true unsupported_operation_not_sent=true' "$REPORT_DIR/desktop-journal-report-owner.log")" = 2
cargo test --locked -p khor-node --lib face_journal_report::tests:: -- --show-output --test-threads=1 2>&1 | tee "$REPORT_DIR/resident-journal-report-events.log"
grep -Eq '^test result: ok\. 4 passed; 0 failed; 0 ignored;' "$REPORT_DIR/resident-journal-report-events.log"
grep -Fq 'JOURNAL_REPORT_WIRE actual_round_trip=true original_frame_limit=true bounded_encoder=true' "$REPORT_DIR/resident-journal-report-events.log"
grep -Fq 'JOURNAL_REPORT_GATE actual_os_fence=true actual_report_written=true original_owner_and_identity=true' "$REPORT_DIR/resident-journal-report-events.log"
grep -Fq 'JOURNAL_REPORT_EXPIRED original_deadline=true no_physical_admission=true no_report_written=true' "$REPORT_DIR/resident-journal-report-events.log"
grep -Fq 'JOURNAL_REPORT_CANCEL eight_actual_waiters=true ninth_busy=true queued_cancel_restores_seats=true other_owner_exports=true no_late_report_or_identity_change=true' "$REPORT_DIR/resident-journal-report-events.log"
run_tests original-journal-business -p khor-node --lib journal::tests::
cargo test --locked -p khor-node --lib face_reads::journal_owner_tests:: -- --show-output --test-threads=1 2>&1 | tee "$REPORT_DIR/resident-journal-events.log"
grep -Eq '^test result: ok\. 3 passed; 0 failed; 0 ignored;' "$REPORT_DIR/resident-journal-events.log"
grep -Fq 'JOURNAL_WIRE actual_round_trip=true original_frame_limit=true bounded_encoder=true' "$REPORT_DIR/resident-journal-events.log"
grep -Fq 'JOURNAL_GATE actual_os_fence=true original_files_and_format=true supplied_owner=true' "$REPORT_DIR/resident-journal-events.log"
grep -Fq 'JOURNAL_EXPIRED original_deadline=true no_physical_admission=true no_queued_request=true' "$REPORT_DIR/resident-journal-events.log"
# Same qualified Linux owner boundaries, plus Darwin's portable physical
# controls. The Linux-only blocked-registry worker remains separately recorded.
cargo test --locked -p khor-gui-core --test usage_agents_owner -- --show-output --test-threads=1 2>&1 | tee "$REPORT_DIR/desktop-usage-agents-owner.log"
grep -Eq '^test result: ok\. 12 passed; 0 failed; 0 ignored;' "$REPORT_DIR/desktop-usage-agents-owner.log"
cargo test --locked -p khor-gui-core --test usage_agents_resident -- --show-output --test-threads=1 2>&1 | tee "$REPORT_DIR/desktop-usage-agents-resident.log"
grep -Eq '^test result: ok\. 2 passed; 0 failed; 0 ignored;' "$REPORT_DIR/desktop-usage-agents-resident.log"
grep -Fq 'USAGE_AGENTS_REAL_TCP actual_capability10=true actual_os_constructor_fence=true actual_api_full_history_models_and_agents=true same_owner_and_identity=true' "$REPORT_DIR/desktop-usage-agents-resident.log"
grep -Fq 'USAGE_AGENTS_REAL_AUTH both_actual_tcp_bad_cookies_refused=true actual_api_after_refusal=true same_owner=true' "$REPORT_DIR/desktop-usage-agents-resident.log"
test "$(grep -Fc 'USAGE_AGENTS_RESIDENT_CLEANUP actual_serve_joined=true actual_tcp_closed=true' "$REPORT_DIR/desktop-usage-agents-resident.log")" = 2
cargo test --locked -p khor-node --lib face_reads::usage_agents_owner_tests:: -- --show-output --test-threads=1 2>&1 | tee "$REPORT_DIR/resident-usage-agents-events.log"
grep -Eq '^test result: ok\. 5 passed; 0 failed; 0 ignored;' "$REPORT_DIR/resident-usage-agents-events.log"
grep -Fq 'USAGE_AGENTS_WIRE actual_round_trip=true original_all_fields=true original_frame_limit=true bounded_encoder=true old_hops_bytes=true' "$REPORT_DIR/resident-usage-agents-events.log"
grep -Fq 'USAGE_AGENTS_GATE actual_os_constructor_fence=true real_two_historical_days=true real_named_and_unnamed_models=true original_defaults_and_override=true supplied_owner=true' "$REPORT_DIR/resident-usage-agents-events.log"
grep -Fq 'USAGE_AGENTS_EXPIRED original_absolute_deadline=true no_physical_admission=true no_queued_request=true' "$REPORT_DIR/resident-usage-agents-events.log"
grep -Fq 'USAGE_AGENTS_COMPAT_WAIT public_standalone=true actual_locked_registry=true beyond_resident_five_seconds=true original_rows_after_release=true physical_seats_restored=true' "$REPORT_DIR/resident-usage-agents-events.log"
grep -Fq 'USAGE_AGENTS_CANCEL eight_actual_waiters=true ninth_busy=true cancelled_queue_restored=true actual_other_owner_read=true no_physical_seat_leaked=true' "$REPORT_DIR/resident-usage-agents-events.log"
run_tests original-usage-business -p khor-node --test usage
grep -Eq '^test result: ok\. 4 passed; 0 failed; 0 ignored;' "$REPORT_DIR/original-usage-business.log"
cargo test --locked -p khor-gui-core --test face_choices_owner -- --show-output --test-threads=1 2>&1 | tee "$REPORT_DIR/desktop-face-choices-owner.log"
grep -Eq '^test result: ok\. 11 passed; 0 failed; 0 ignored;' "$REPORT_DIR/desktop-face-choices-owner.log"
cargo test --locked -p khor-gui-core --test face_choices_resident -- --show-output --test-threads=1 2>&1 | tee "$REPORT_DIR/desktop-face-choices-resident.log"
grep -Eq '^test result: ok\. 2 passed; 0 failed; 0 ignored;' "$REPORT_DIR/desktop-face-choices-resident.log"
grep -Fq 'FACE_CHOICES_REAL_TCP actual_capability10=true actual_os_constructor_fence=true complete_actual_nondefault_previews=true actual_empty_and_explicit_target=true same_owner_and_identity=true' "$REPORT_DIR/desktop-face-choices-resident.log"
grep -Fq 'FACE_CHOICES_REAL_AUTH actual_tcp_bad_cookie_refused=true original_owner_keeps_answering=true' "$REPORT_DIR/desktop-face-choices-resident.log"
test "$(grep -Fc 'FACE_CHOICES_RESIDENT_CLEANUP actual_serve_joined=true actual_tcp_closed=true' "$REPORT_DIR/desktop-face-choices-resident.log")" = 2
cargo test --locked -p khor-node --lib face_reads::face_choices_owner_tests:: -- --show-output --test-threads=1 2>&1 | tee "$REPORT_DIR/resident-face-choices-events.log"
grep -Eq '^test result: ok\. 3 passed; 0 failed; 0 ignored;' "$REPORT_DIR/resident-face-choices-events.log"
grep -Fq 'FACE_CHOICES_WIRE actual_nondefault_face=true original_all_fields=true original_empty_and_unknown_target=true original_frame_limit=true bounded_encoder=true' "$REPORT_DIR/resident-face-choices-events.log"
grep -Fq 'FACE_CHOICES_DEADLINE actual_public_resident_query=true real_four_seats_held=true absolute_deadline=true queued_caller_not_detached=true waiting_and_physical_seats_restored=true' "$REPORT_DIR/resident-face-choices-events.log"
grep -Fq 'FACE_CHOICES_REQUEST_LIMIT original_frame_limit=true oversized_request_no_identity=true' "$REPORT_DIR/resident-face-choices-events.log"
run_tests original-trust-business -p khor-node --lib trust::tests::
run_tests original-leave-business -p khor-node --lib tests::leaving_
run_tests desktop-places -p khor-gui-core --test places
run_tests desktop-import-owner -p khor-gui-core --test import_owner
run_tests desktop-legacy-import-owner -p khor-gui-core --test legacy_import_owner
run_tests desktop-write-reply-loss -p khor-node --test ipc a_lost_
run_tests local-ipc-wire-compatibility -p khor-node --lib ipc::client_tests::
# Current runtime-architecture candidates: execute the new JSON control,
# the whole existing Web suites and device-version/trust regressions.
run_tests file-text-json-compat -p khor-gui-core --lib api::file_text_json_tests::
grep -Eq '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$REPORT_DIR/file-text-json-compat.log"
run_tests inventory-device-version -p khor-node --lib doc_transfer_state::
run_tests inventory-trust -p khor-node --lib trust::
# Latest owner paths on this exact snapshot. Linux-only CLI/process tests
# stay in the Linux qualification; never count their zero-test Mac targets.
run_tests desktop-command-tables -p khor-gui-core --test command_tables
run_tests desktop-recognition-owner -p khor-gui-core --test recognition_owner
run_tests desktop-quota-owner -p khor-gui-core --test quota_owner
run_tests desktop-subscription-owner -p khor-gui-core --test subscription_owner
run_tests desktop-doctor-owner -p khor-gui-core --test doctor_owner
grep -Eq '^test result: ok\. 14 passed; 0 failed; 0 ignored;' "$REPORT_DIR/desktop-doctor-owner.log"
cargo test --locked -p khor-gui-core --test doctor_frames -- --show-output --test-threads=1 2>&1 | tee "$REPORT_DIR/doctor-future-layout.log"
grep -Eq '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$REPORT_DIR/doctor-future-layout.log"
grep -Fq 'DOCTOR_FUTURE_FRAMES ' "$REPORT_DIR/doctor-future-layout.log"
cargo test --locked -p khor-node --lib doctor:: -- --show-output --test-threads=1 2>&1 | tee "$REPORT_DIR/resident-doctor-events.log"
grep -Eq '^test result: ok\. [1-9][0-9]* passed; 0 failed; 0 ignored;' "$REPORT_DIR/resident-doctor-events.log"
grep -Fq 'DOCTOR_WIRE original_fields_and_four_states=true named_bounded_frame=true original_hops_bytes=true thirty_second_handoff_budget=true' "$REPORT_DIR/resident-doctor-events.log"
grep -Fq 'DOCTOR_RESIDENT actual_authenticated_handoff=true nonhosting_nine_rows=true constructor_fence=true withdrawn_port_direct_facts=true same_endpoint=true normal_close=true' "$REPORT_DIR/resident-doctor-events.log"
# Current published metadata wrappers and complete log-owner product source.
# The Linux-only published/FIFO targets above are identity inputs, not Mac
# execution claims. Keep default stacks and run all portable log controls.
run_tests desktop-machine-log-owner -p khor-gui-core --test machine_log_owner
grep -Eq '^test result: ok\. 22 passed; 0 failed; 0 ignored;' "$REPORT_DIR/desktop-machine-log-owner.log"
run_tests desktop-account-owner -p khor-gui-core --test account_owner
grep -Eq '^test result: ok\. 7 passed; 0 failed; 0 ignored;' "$REPORT_DIR/desktop-account-owner.log"
run_tests desktop-account-cancel -p khor-gui-core --test account_cancel
grep -Eq '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$REPORT_DIR/desktop-account-cancel.log"
cargo test --locked -p khor-node --lib face_accounts::tests:: -- --show-output --test-threads=1 2>&1 | tee "$REPORT_DIR/resident-account-events.log"
grep -Eq '^test result: ok\. 3 passed; 0 failed; 0 ignored;' "$REPORT_DIR/resident-account-events.log"
grep -Eq '^test face_accounts::tests::cancelled_legacy_account_root_admission_never_registers_after_release \.\.\. ok$' "$REPORT_DIR/resident-account-events.log"
grep -Fq 'ACCOUNT_ADMISSION_CANCEL actual_root_permit=true first_poll_pending=true no_late_registration=true foreign_owner_thread=true' "$REPORT_DIR/resident-account-events.log"
# Network preferences share the same existing owner; actual disk and download
# cancellation/conflict checks run in the selected node test binary on Darwin.
node --input-type=module -e 'import { checkMobileSources } from "./apps/gui/scripts/check-mobile-static.mjs"; const errors=checkMobileSources("apps/gui");console.log(JSON.stringify({errors,count:errors.length}));if(errors.length)process.exit(1);' >"$REPORT_DIR/network-mobile-static.json"
run_tests desktop-network-owner -p khor-gui-core --test network_owner
grep -Eq '^test result: ok\. 7 passed; 0 failed; 0 ignored;' "$REPORT_DIR/desktop-network-owner.log"
cargo test --locked -p khor-node --lib face_network::tests:: -- --show-output --test-threads=1 2>&1 | tee "$REPORT_DIR/resident-network-events.log"
grep -Eq '^test result: ok\. 6 passed; 0 failed; 0 ignored;' "$REPORT_DIR/resident-network-events.log"
grep -Fq 'NETWORK_IMPORT actual_commit=true intervening_choice_preserved=true fresh_revision=true active_plan_unchanged=true' "$REPORT_DIR/resident-network-events.log"
grep -Fq 'NETWORK_FETCH_CANCEL actual_await=true ninth_waiter_busy=true no_late_write=true seats_restored=true' "$REPORT_DIR/resident-network-events.log"
grep -Fq 'NETWORK_UNCONFIRMED actual_persisted_write=true reply_observation_failed=true readers_woken=true' "$REPORT_DIR/resident-network-events.log"
run_tests network-configuration -p khor-node --lib network_configuration::tests::
grep -Eq '^test result: ok\. 3 passed; 0 failed; 0 ignored;' "$REPORT_DIR/network-configuration.log"
npm ci --prefix apps/gui
npm run build --prefix apps/gui
# khor-web embeds the real frontend; its build script requires this dist.
run_tests web-shared-runtime -p khor-web --lib
grep -Eq '^test result: ok\. 32 passed; 0 failed; 0 ignored;' "$REPORT_DIR/web-shared-runtime.log"
grep -Fq 'response_body::tests::captured_file_chunks_preserve_legacy_bytes_length_and_escaping ... ok' "$REPORT_DIR/web-shared-runtime.log"
grep -Fq 'response_body::tests::cancelled_body_keeps_its_seat_in_an_outstanding_frame_and_its_clone ... ok' "$REPORT_DIR/web-shared-runtime.log"
grep -Fq 'response_body::tests::last_frame_holds_the_seat_after_the_body_reports_eof ... ok' "$REPORT_DIR/web-shared-runtime.log"
grep -Fq 'response_body::tests::cancelling_before_the_first_frame_returns_the_seat ... ok' "$REPORT_DIR/web-shared-runtime.log"
grep -Fq 'response_body::tests::serialization_failure_cannot_return_a_partial_http_reply ... ok' "$REPORT_DIR/web-shared-runtime.log"
run_tests web-http-face -p khor-web --test face
cargo test --locked -p khor-gui --lib update -- --test-threads=1 2>&1 | tee "$REPORT_DIR/desktop-update-contracts.log"
if [[ -f apps/gui/src-tauri/src/app_companions.rs ]]; then
  cargo test --locked -p khor-gui --lib app_companions -- --test-threads=1 2>&1 | tee "$REPORT_DIR/desktop-component-contracts.log"
fi
# Build normal artifacts first, then isolate only the actual test processes.
cargo test --locked -j 1 -p khor-gui-core --test basic_control_owner --test open_term_owner --no-run --message-format=json >"$REPORT_DIR/terminal-owner-artifacts.json"
python3 -B - "$REPORT_DIR" <<'TERMINALOWNER'
from pathlib import Path
import hashlib,json,os,re,shutil,subprocess,sys,tempfile,time
report=Path(sys.argv[1]);source=Path.cwd()
messages=[json.loads(line)for line in(report/'terminal-owner-artifacts.json').read_text().splitlines()if line.startswith('{')]
assert[x['success']for x in messages if x.get('reason')=='build-finished']==[True]
private=Path(tempfile.mkdtemp(prefix='khor-terminal-owner-native-',dir=os.environ['RUNNER_TEMP']))
for name in ['home','tmp','runtime']:(private/name).mkdir(mode=0o700)
env={k:v for k,v in os.environ.items()if k not in ['GH_TOKEN','GITHUB_TOKEN','SSH_AUTH_SOCK','RUST_MIN_STACK','TOKIO_WORKER_THREADS','KHOR_BASIC_ARC_CHILD_ROOT','KHOR_FILE_SAVE_RESIDENT_CHILD','KHOR_FILE_SAVE_RESIDENT_PROBE']and not k.startswith(('TAURI_SIGNING_','APPLE_','IOS_CERTIFICATE','MAC_CERTIFICATE'))}
env.update(HOME=str(private/'home'),KHOR_HOME=str(private/'home/.khor'),TMPDIR=str(private/'tmp'),KHOR_RUNTIME_DIR=str(private/'runtime'))
def digest(p):
 with p.open('rb')as f:return hashlib.file_digest(f,'sha256').hexdigest()
results=[]
for name,label,count in [('basic_control_owner','desktop-basic-control-owner',13),('open_term_owner','desktop-legacy-terminal-owner',5)]:
 rows=[v for v in messages if v.get('reason')=='compiler-artifact'and v.get('executable')and v['target']['name']==name and v['target']['kind']==['test']and v['profile']['test']and v['profile']['opt_level']=='0'and Path(v['manifest_path']).resolve()==source/'apps/gui/core/Cargo.toml']
 assert len(rows)==1
 exe=Path(rows[0]['executable']);assert exe.is_file()and not exe.is_symlink();before=digest(exe)
 command=[str(exe),'--show-output','--test-threads=1'];started=time.monotonic()
 with(report/(label+'.log')).open('w')as log:p=subprocess.run(command,env=env,stdout=log,stderr=subprocess.STDOUT,timeout=600)
 elapsed=time.monotonic()-started;body=(report/(label+'.log')).read_text();print(body,flush=True)
 assert p.returncode==0 and digest(exe)==before
 assert re.findall(r'^test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;',body,re.M)==[(str(count),'0','0')]
 results.append({'target':name,'selectedCargoRow':rows[0],'actualCommand':command,'actualExit':p.returncode,'actualPassed':count,'elapsedSeconds':elapsed,'actualExecutableSHA256BeforeAndAfter':before})
allowed={'observed.json','observed-arc.json','arc-observed.json','arc-child-status.json','arc-child.stdout.log'};observations={}
for original in sorted((private/'tmp').rglob('*')):
 if not original.is_file()or original.is_symlink()or original.name not in allowed:continue
 relative=original.relative_to(private/'tmp');dest=report/'terminal-owner-observations'/relative;dest.parent.mkdir(parents=True,exist_ok=True);shutil.copy2(original,dest)
 assert digest(dest)==digest(original);observations[str(relative)]={'sha256':digest(dest),'bytes':dest.stat().st_size}
assert observations
(report/'terminal-owner-controls.json').write_text(json.dumps({'source':os.environ['SOURCE_SHA'],'actualSourceFunction':'original Core tests via Cargo-selected executables','results':results,'observations':observations,'defaultStackOverridesAbsent':True,'privateHome':str(private/'home'),'privateRuntime':str(private/'runtime'),'fixturePrivateKeysNotCollected':True,'scope':'Actual portable13 basic owner controls and5 legacy terminal/Arc controls. Original fixture child statuses/observations copied by exact whitelist; no actual App/mobile-device/package/long-soak qualification.'},indent=2)+'\n')
TERMINALOWNER
native_host=$(rustc -vV | sed -n 's/^host: //p')
test -n "$native_host"
cargo metadata --locked --format-version 1 --filter-platform "$native_host" > "$REPORT_DIR/node-metadata.json"
python3 scripts/native_provenance.py prepare --metadata "$REPORT_DIR/node-metadata.json" --target-dir "$CARGO_TARGET_DIR" --package khor-cli --name khor --kind bin --tool "$(rustup which cargo)" --tool "$(rustup which rustc)" --apply-refresh --output "$REPORT_DIR/cli-prepared.json"
cargo build --locked -p khor-cli --bin khor --message-format=json > "$REPORT_DIR/cli-artifacts.json"
python3 scripts/native_provenance.py verify --prepared "$REPORT_DIR/cli-prepared.json" --artifacts "$REPORT_DIR/cli-artifacts.json" --output "$REPORT_DIR/cli-provenance.json"
KHOR_TEST_CLI_BIN="$CARGO_TARGET_DIR/debug/khor" npm test --prefix apps/agent 2>&1 | tee "$REPORT_DIR/agent-runtime-and-cli.log"
python3 scripts/native_provenance.py prepare --metadata "$REPORT_DIR/node-metadata.json" --target-dir "$CARGO_TARGET_DIR" --package khor-node --name khor_node --kind lib --test --tool "$(rustup which cargo)" --tool "$(rustup which rustc)" --prior "$REPORT_DIR/cli-provenance.json" --apply-refresh --output "$REPORT_DIR/node-prepared.json"
cargo test --locked -p khor-node --lib --no-run --message-format=json > "$REPORT_DIR/node-artifacts.json"
python3 scripts/native_provenance.py verify --prepared "$REPORT_DIR/node-prepared.json" --artifacts "$REPORT_DIR/node-artifacts.json" --output "$REPORT_DIR/node-provenance.json"
python3 scripts/run-node-acceptance.py --suite runtime-close --artifacts "$REPORT_DIR/node-artifacts.json" --provenance "$REPORT_DIR/node-provenance.json" --worker-provenance "$REPORT_DIR/cli-provenance.json" --output "$REPORT_DIR/node-native-close"
run_tests runtime-image -p khor-cli --test runtime_image
run_tests agent-hook-retirement -p khor-cli --test run
run_tests agent-recognition -p khor-node --lib recognition::tests
run_tests agent-native-status -p khor-node --lib adaptor::claude::
run_tests agent-native-unread -p khor-node --lib native_claude_state_supersedes_retired_hook_reports
run_tests agent-terminal-seat -p khor-node --lib a_khor_terminal_wears_the_agent_inside_it
run_tests agent-native-identity -p khor-node --lib a_native_status_file_identifies_the_vendor
run_tests agent-roster -p khor-node --lib what_is_on_the_list_is_the_users_choice
run_tests conversations -p khor-node --lib khor_agent::conversations::tests
run_tests conversation-commands -p khor-gui-core --lib console::tests::slash_receipts
run_tests pi-usage -p khor-node --lib accounts::pi_usage
run_tests observer -p khor-node --lib observer_tests
run_tests transfer-owner -p khor-node --lib doc_transfer_state::io::tests
run_tests attachment-failure -p khor-node --lib connection_failure_does_not_claim_the_host_ended
run_tests handshake-recovery -p khor-node --lib interrupted_and_invalid_handshakes_have_different_recovery
run_tests explicit-refusal -p khor-node --lib a_cookie_refusal_keeps_the_hosts_reason
run_tests pairing-progress -p khor-node --lib unfinished_bootstrap_is_progress
run_tests gui-rejoin -p khor-gui-core --lib first_rejoin_is_safe_inside_a_runtime_worker
run_tests terminal-io -p khor-gui-core --lib term::io_tests::
run_tests terminal-current -p khor-gui-core --test terminal_current
run_tests account-registration -p khor-gui-core --test account_registration
run_tests keeper -p khor-cli --test serve_keeper
npm ci --prefix apps/gui
python3 scripts/check-ssh-install.py --output "$REPORT_DIR/ssh-native"
printf '%s\n' 'Khor native development checks passed.' >> "$GITHUB_STEP_SUMMARY"
