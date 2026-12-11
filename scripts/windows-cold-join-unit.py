"""Check both integration libraries, then run thirty-three actual Windows readiness, selection, catalog and foreground boundary tests."""
from pathlib import Path
import ctypes
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import time
import traceback
from windows_stage_common import git_map, identity
from windows_pe import prepare_common_controls

package = Path(os.environ["SOURCE_PACKAGE"])
private = Path(os.environ["RUNNER_TEMP"]) / "windows-cold-join-unit-private"
report = Path(os.environ["RUNNER_TEMP"]) / "windows-cold-join-unit-evidence"
private.mkdir(exist_ok=False)
report.mkdir(exist_ok=False)
source = private / "source"
environment = dict(os.environ)
original_home = Path.home()
for name in list(environment):
    if name.endswith("_TOKEN") or name.endswith("_API_KEY") or name.startswith("KHOR_") or name in (
            "RUST_MIN_STACK", "TOKIO_WORKER_THREADS", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"):
        environment.pop(name, None)
for name in ("home", "runtime", "tmp", "target"):
    (private / name).mkdir()
environment.update(HOME=str(private / "home"), USERPROFILE=str(private / "home"),
                   TMP=str(private / "tmp"), TEMP=str(private / "tmp"), TMPDIR=str(private / "tmp"),
                   KHOR_HOME=str(private / "home/store"), KHOR_RUNTIME_DIR=str(private / "runtime"),
                   CARGO_HOME=os.environ.get("CARGO_HOME", str(original_home / ".cargo")),
                   RUSTUP_HOME=os.environ.get("RUSTUP_HOME", str(original_home / ".rustup")),
                   CARGO_TARGET_DIR=str(private / "target"), CARGO_BUILD_JOBS="1", CARGO_INCREMENTAL="0",
                   CARGO_PROFILE_DEV_DEBUG="0", CARGO_PROFILE_TEST_DEBUG="0", PYTHONDONTWRITEBYTECODE="1")
result = dict(exit=1, unitOnly=True, noLocalProductExecution=True, wholeGoalComplete=False,
              actualSupervisorTransitionAndThirtySecondFallbackQualified=False,
              normalMsiActivationAndPersistentRollbackQualified=False, commands=[])
before = None


def save(name, value):
    (report / name).write_text(json.dumps(value, indent=2) + "\n", encoding="utf-8")


def sha(path):
    digest = hashlib.sha256()
    with Path(path).open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def birth(handle):
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.GetProcessTimes.argtypes = [ctypes.c_void_p] * 5
    kernel.GetProcessTimes.restype = ctypes.c_int
    fields = [ctypes.c_uint64() for _ in range(4)]
    assert kernel.GetProcessTimes(ctypes.c_void_p(int(handle)), *(ctypes.byref(v) for v in fields))
    return fields[0].value


def checked(args, name, seconds, cwd):
    began = time.monotonic()
    with (report / (name + ".stdout.log")).open("xb") as out, (report / (name + ".stderr.log")).open("xb") as err:
        startup = subprocess.STARTUPINFO()
        startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        startup.wShowWindow = subprocess.SW_HIDE
        proc = subprocess.Popen(args, cwd=cwd, env=environment, stdin=subprocess.DEVNULL,
                                stdout=out, stderr=err, creationflags=subprocess.CREATE_NEW_CONSOLE,
                                startupinfo=startup)
        started = birth(proc._handle)
        try:
            proc.wait(timeout=seconds)
        except BaseException:
            if proc.poll() is None and birth(proc._handle) == started:
                subprocess.run(["taskkill", "/PID", str(proc.pid), "/T", "/F"],
                               env=environment, capture_output=True, timeout=30)
            proc.wait(timeout=30)
            raise
        finally:
            result["commands"].append(dict(argv=args, pid=proc.pid, birth=started, exit=proc.poll(),
                                           seconds=time.monotonic() - began, timeoutSeconds=seconds,
                                           independentHiddenConsole=True))
            save("commands.json", result["commands"])
    assert proc.returncode == 0, dict(name=name, exit=proc.returncode)


def inventory():
    assert subprocess.check_output(["git", "-C", str(source), "rev-parse", "HEAD^{tree}"], env=environment, text=True).strip() == info["tree"]
    expected = git_map(source, info["build_commit"])
    assert len(expected) == 3587
    actual = {name: sha(source / name) for name in expected}
    assert actual == expected
    assert not subprocess.check_output(["git", "-C", str(source), "status", "--porcelain"], env=environment)
    return actual


try:
    assert os.name == "nt" and os.environ.get("GITHUB_ACTIONS") == "true"
    assert environment["CARGO_BUILD_JOBS"] == "1"
    assert shutil.disk_usage(private).free >= 15 * 1024**3
    class Memory(ctypes.Structure):
        _fields_ = [("length", ctypes.c_uint32), ("load", ctypes.c_uint32)] + [
            (name, ctypes.c_uint64) for name in ("totalPhysical", "availablePhysical", "totalPage",
                                               "availablePage", "totalVirtual", "availableVirtual", "availableExtended")]
    memory = Memory()
    memory.length = ctypes.sizeof(memory)
    assert ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(memory)) and memory.availablePhysical >= 2 * 1024**3
    result["admission"] = dict(diskFreeBytes=shutil.disk_usage(private).free, memoryAvailableBytes=memory.availablePhysical)
    info = json.loads((package / "source.json").read_text())
    assert info["base_commit"] == "f71f53dac274caaac0d76cc88567f0658bf4179e"
    assert info["tree"] == "8480ee962b92685c227353a59b4fc603e2c20a7a" and not info["dirty"]
    result["identity"] = identity(info)
    save("source.json", info)
    subprocess.run(["git", "--git-dir=" + str(package / "source.git"), "fsck", "--strict"],
                   env=environment, check=True, capture_output=True, timeout=60)
    subprocess.run(["git", "-c", "core.longpaths=true", "clone", "--config", "core.autocrlf=false",
                    "--config", "core.longpaths=true", "--no-hardlinks", str(package / "source.git"), str(source)],
                   env=environment, check=True, capture_output=True, timeout=60)
    subprocess.run(["git", "-C", str(source), "remote", "remove", "origin"], env=environment, check=True)
    before = inventory()
    save("source-before.json", before)
    command = ["cargo", "check", "--locked", "--release", "--target", "x86_64-pc-windows-msvc", "-j1",
               "-p", "khor-node", "-p", "khor-commands", "--lib", "--message-format=json"]
    checked(command, "check", 10800, source)
    rows = [json.loads(line) for line in (report / "check.stdout.log").read_text().splitlines()]
    assert rows[-1] == {"reason": "build-finished", "success": True}
    checked_libraries = {}
    for crate in ("node", "commands"):
        artifacts = [row for row in rows if row.get("reason") == "compiler-artifact"
                     and row.get("target", {}).get("name") == "khor_" + crate and not row.get("profile", {}).get("test")]
        assert len(artifacts) == 1
        artifact = artifacts[0]
        assert Path(artifact["manifest_path"]).resolve() == (source / "crates" / crate / "Cargo.toml").resolve()
        assert artifact["profile"]["opt_level"] == "3" and not artifact["profile"]["debug_assertions"]
        assert artifact["executable"] is None
        metadata = [Path(p) for p in artifact["filenames"] if p.endswith(".rmeta")]
        assert len(metadata) == 1 and metadata[0].is_file() and metadata[0].stat().st_size > 0
        assert metadata[0].resolve().is_relative_to((private / "target").resolve())
        checked_libraries[crate] = dict(artifact=artifact, metadataSHA256=sha(metadata[0]),
                                       metadataBytes=metadata[0].stat().st_size)
    assert set(checked_libraries) == {"node", "commands"}
    save("checked-libraries.json", checked_libraries)
    result["actualWindowsNodeAndCommandsLibraryTypecheckPassed"] = True
    save("typecheck-checkpoint.json", result)
    packages = {'khor-runtime': ['tests::resident_catalog_usage_collection_and_contracts_include_reserved_and_live_images', 'tests::unknown_resident_catalogs_are_reported_without_adoption_or_deletion', 'tests::resident_catalog_junction_is_reported_without_following_its_target', 'tests::resident_catalog_enumeration_is_bounded_and_retains_overflow_entries', 'tests::recovery_reservation_retains_an_identity_without_trusting_or_adopting_an_image', 'tests::an_idle_generation_missing_its_lease_does_not_block_known_live_contracts', 'tests::durable_reservation_preserves_the_pending_image_and_both_existing_selections', 'windows_foreground::tests::windows_foreground_stop_is_explicit_and_survives_client_handle_close', 'windows_foreground::tests::windows_foreground_stop_reaches_only_its_event_and_remains_signalled', 'windows_foreground::tests::windows_foreground_client_can_disappear_before_keeper_opens_event', 'windows_foreground::tests::windows_foreground_output_appends_after_partial_reads_and_closes_cleanly'], 'khor-node': ['keeper::selection::tests::another_supervisor_cannot_mutate_the_same_selection', 'keeper::selection::tests::corrupt_previous_is_retained_while_verified_current_remains_available', 'keeper::selection::tests::failed_state_replacement_keeps_previous_reservation', 'keeper::selection::tests::independent_node_catalogs_do_not_release_each_others_images', 'keeper::selection::tests::missing_previous_does_not_block_valid_current_or_adopt_a_missing_image', 'keeper::selection::tests::readiness_commit_retains_exactly_current_and_previous_reservations', 'keeper::selection::tests::reopening_rejects_unconfirmed_replacement_and_keeps_ready_images', 'keeper::selection::tests::unknown_selection_schema_is_retained_without_adoption', 'keeper::tests::readiness_fingerprint_does_not_select_an_absent_installation', 'keeper::tests::readiness_fingerprint_sees_a_replacement_with_identical_size_and_time', 'link::resident_readiness_tests::readiness_deadline_includes_a_listener_that_accepts_but_never_answers', 'link::resident_readiness_tests::readiness_does_not_treat_a_refused_cookie_as_service_readiness', 'link::resident_readiness_tests::readiness_rechecks_the_exact_publication_after_the_reply', 'link::resident_readiness_tests::readiness_refuses_another_pid_without_contacting_its_listener', 'link::resident_readiness_tests::readiness_requires_authenticated_reply_with_both_published_framings', 'keeper::selection::tests::contended_supervisor_is_busy_until_owner_drops', 'keeper::selection::tests::contended_supervisor_does_not_parse_or_rewrite_saved_state', 'keeper::selection::tests::invalid_supervisor_lock_is_not_reported_as_busy', 'keeper::tests::cancelled_contender_does_not_replace_the_owner_receipt', 'keeper::tests::unready_owner_times_out_without_replacing_its_receipt', 'keeper::selection::tests::only_the_committed_program_under_a_live_supervisor_is_confirmed', 'win_process::tests::a_readonly_observation_keeps_identity_but_never_calls_an_exited_process_live']}
    result["packages"] = {}
    for package_name, expected in packages.items():
        stem = package_name.replace("-", "_")
        command = ["cargo", "test", "--locked", "--release", "--target", "x86_64-pc-windows-msvc", "-j1",
                   "-p", package_name, "--lib", "--no-run", "--message-format=json"]
        checked(command, stem + "-build", 10800, source)
        rows = [json.loads(line) for line in (report / (stem + "-build.stdout.log")).read_text().splitlines()]
        assert rows[-1] == {"reason": "build-finished", "success": True}
        artifacts = [row for row in rows if row.get("reason") == "compiler-artifact" and row.get("executable")
                     and row.get("target", {}).get("name") == stem and row.get("profile", {}).get("test")]
        assert len(artifacts) == 1
        artifact = artifacts[0]
        crate = package_name.removeprefix("khor-")
        assert Path(artifact["manifest_path"]).resolve() == (source / "crates" / crate / "Cargo.toml").resolve()
        assert artifact["profile"]["opt_level"] == "3" and not artifact["profile"]["debug_assertions"]
        original = Path(artifact["executable"])
        compiled = report / ("compiled-" + package_name + "-tests.exe")
        shutil.copy2(original, compiled)
        compiled.chmod(0o500)
        program = report / (package_name + "-tests.exe")
        shutil.copy2(original, program)
        activation_dir = report / (stem + "-activation")
        activation_dir.mkdir()
        activation = prepare_common_controls(program, activation_dir)
        for file in activation_dir.iterdir():
            shutil.copyfile(file, report / (stem + "-" + file.name))
        program.chmod(0o500)
        frozen = dict(artifact=artifact, compiledSHA256=sha(compiled), originalSHA256=sha(original),
                      runnableSHA256=sha(program), activation=activation)
        assert frozen["compiledSHA256"] == frozen["originalSHA256"]
        save(stem + "-frozen.json", frozen)
        checked([str(program), "--list"], stem + "-inventory", 300, private)
        listed = re.findall(r"^([^ ]+): test$", (report / (stem + "-inventory.stdout.log")).read_text(), re.M)
        assert set(expected) <= set(listed)
        cases = []
        for index, name in enumerate(expected):
            label = stem + "-case-" + str(index)
            checked([str(program), name, "--exact", "--include-ignored", "--show-output", "--test-threads=1"], label, 300, private)
            output = (report / (label + ".stdout.log")).read_text()
            assert "test result: ok. 1 passed; 0 failed; 0 ignored;" in output
            cases.append(dict(name=name, label=label, passed=1, failed=0, ignored=0))
        assert sha(program) == frozen["runnableSHA256"] and sha(compiled) == frozen["compiledSHA256"]
        result["packages"][package_name] = dict(cases=cases, frozen=frozen)
        save("unit-result.json", result)
    assert len(packages["khor-runtime"]) == 11 and len(packages["khor-node"]) == 22
    result.update(exit=0, thirtyThreeNamedNativeBoundaryTestsPassed=True, expected=packages,
                  fullNodeAndRuntimeLibrariesActuallyCompiled=True, defaultThreadStacks=True)
except BaseException as error:
    result.update(error=repr(error), traceback=traceback.format_exc())
finally:
    if before is not None:
        try:
            after = inventory()
            save("source-after.json", after)
            result["allTracked3587SourceBytesBeforeAfterUnchanged"] = after == before
        except BaseException as error:
            result.update(exit=1, sourceAfterError=repr(error))
    save("unit-result.json", result)
    print(json.dumps({k:v for k,v in result.items() if k in ["exit", "thirtyThreeNamedNativeBoundaryTestsPassed", "wholeGoalComplete"]}), flush=True)
sys.exit(result["exit"])
