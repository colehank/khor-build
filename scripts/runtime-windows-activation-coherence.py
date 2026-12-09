"""Observe the real keeper when only the selected private CLI has changed.

This diagnostic does not qualify MSI activation or failed-boot rollback.
It runs after the unchanged complete native installation journey.
"""
import importlib.util
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import time
import traceback

package = Path(os.environ["SOURCE_PACKAGE"]).resolve()
parent = Path(os.environ["UPGRADE_PRIVATE"]).resolve()
inputs = parent / "activation-inputs"
case = parent / "activation-case"
report = Path(os.environ["REPORT_DIR"]).resolve() / "activation-coherence"
case.mkdir(mode=0o700)
report.mkdir()
os.environ.update(UPGRADE_PRIVATE=str(case), REPORT_DIR=str(report))
spec = importlib.util.spec_from_file_location("windows_activation_fixture", package / "runtime-windows-live-fixture.py")
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
fixture = module.Fixture(Path(sys.argv[1]).resolve())
result = dict(exit=1, wholeGoalComplete=False, diagnosticOnly=True,
              automaticNativeMsiActivationQualified=False, automaticFailedBootRollbackQualified=False)


def metadata(program):
    values = {}
    for verb in ("_release_info", "_runtime_info"):
        value = subprocess.run([str(program), verb], cwd=fixture.home, env=fixture.env,
                               stdin=subprocess.DEVNULL, capture_output=True, timeout=15)
        # Metadata never includes a HOME endpoint, cookie, or entry URL.
        values[verb] = dict(exit=value.returncode, stdoutSHA256=module.hashlib.sha256(value.stdout).hexdigest(),
                            stderrSHA256=module.hashlib.sha256(value.stderr).hexdigest())
        if value.returncode == 0:
            values[verb]["actual"] = json.loads(value.stdout)
    return values


def observe():
    endpoint = json.loads((fixture.store / "endpoint.json").read_text())
    if endpoint.get("ipc_cookie"):
        fixture.secrets.add(endpoint["ipc_cookie"])
    row = fixture.identity(endpoint["pid"], physical=False)
    reachable = False
    if row is not None:
        path = Path(row["image"]).resolve()
        assert fixture.root.resolve() in path.parents, "Foreign endpoint process"
        if row["pid"] not in fixture.owned:
            physical = fixture.identity(row["pid"])
            assert physical and physical["sha256"] in fixture.config["permittedResidentSHA256"]
            fixture.adopt(physical)
        try:
            with socket.create_connection(("127.0.0.1", endpoint["ipc_port"]), timeout=0.25):
                reachable = True
        except OSError:
            pass
    return dict(resident=row, ipcReachable=reachable,
                keeper=fixture.identity(fixture.keepers[-1][1]["pid"], physical=False))


try:
    pin = json.loads((inputs / "manifest.json").read_text())
    for name, value in pin["files"].items():
        path = inputs / "current" / name
        assert path.is_file() and not path.is_symlink()
        assert path.stat().st_size == value["bytes"] and module.digest(path) == value["sha256"]
    old = inputs / "previous-cli.exe"
    assert module.digest(old) == fixture.config["oldCliSHA256"]
    watched = case / "watched"
    shutil.copytree(inputs / "current", watched)
    fixture.program = inputs / "current/khor.exe"
    selected = watched / "khor.exe"
    fixture.env["KHOR_RUNTIME_INSTALL_SOURCE"] = str(selected)
    roles = {name: metadata(path) for name, path in {
        "runningCurrentCli": fixture.program, "selectedCurrentCli": selected,
        "previousCli": old, "selectedNode": watched / "khor-server.exe",
        "selectedHost": watched / "khor-session-host.exe"}.items()}
    assert roles["runningCurrentCli"]["_release_info"]["actual"]["build"]["source"] == fixture.config["packageBuildSource"]
    assert roles["previousCli"]["_release_info"]["actual"]["build"]["source"] == fixture.config["baselineSource"]
    fixture.store.mkdir(mode=0o700, exist_ok=True)
    (fixture.store / "relays.json").write_text('{"relays":[],"only_mine":true}\n', encoding="utf-8")
    keeper = fixture.launch("activation-coherence")
    resident = fixture.resident(fixture.config["currentServerSHA256"], dedicated=True)
    fixture.client = fixture.browser()
    pair = fixture.open_pair("before-incomplete-selection")
    chat = fixture.chat(fixture.client, pair["dialog"])
    ask = fixture.pending(fixture.client, chat, "before-incomplete-selection")
    original = observe()
    assert original["resident"]["pid"] == resident["pid"] and original["ipcReachable"]
    fixture.record("coherent_current_selection_live", roles=roles, original=original,
                   pair=pair, pendingAsk=ask, selectedPath=str(selected),
                   installSourceContextUsesNormalProductionEnvironment=True)
    staged = watched / "khor-next.exe"
    with old.open("rb") as source, staged.open("xb") as target:
        shutil.copyfileobj(source, target, 1024 * 1024)
        target.flush()
        os.fsync(target.fileno())
    started = time.monotonic()
    os.replace(staged, selected)
    assert module.digest(selected) == fixture.config["oldCliSHA256"]
    assert module.digest(watched / "khor-server.exe") == fixture.config["currentServerSHA256"]
    assert module.digest(watched / "khor-session-host.exe") == fixture.config["currentHostSHA256"]
    fixture.record("only_selected_cli_replaced_with_real_previous_bytes", cliSHA256=module.digest(selected),
                   companionsRemainOriginalCurrent=True, noMsiOrTestNodeRestart=True)
    observations = []
    preserved = True
    while time.monotonic() - started < 12:
        try:
            sample = observe()
        except (FileNotFoundError, ValueError, KeyError):
            sample = dict(resident=None, ipcReachable=False,
                          keeper=fixture.identity(fixture.keepers[-1][1]["pid"], physical=False))
        sample["secondsAfterReplace"] = time.monotonic() - started
        observations.append(sample)
        same = (sample["resident"] == original["resident"] and sample["keeper"] == original["keeper"])
        preserved = preserved and same and sample["ipcReachable"]
        # Read-only endpoint/native identity observations cannot launch a node.
        time.sleep(0.2)
    hosts = {key: [fixture.same(row) for row in pair[key]] for key in ("terminalHost", "dialogHost")}
    fixture.record("incomplete_selection_observation_complete", observations=observations,
                   originalNodeAndKeeperAndReadinessPreserved=preserved, originalHostsAndChildren=hosts,
                   noCliOrMsiOrTestProcessLaunchDuringObservation=True)
    result.update(original=original, observations=observations, originalHostsAndChildren=hosts,
                  originalNodeAndKeeperAndReadinessPreserved=preserved,
                  watchedPreviousCli=metadata(selected), mixedBuildSourcesSubmitted=True)
    if preserved:
        assert fixture.host_info(pair["terminal"]) == pair["terminalHost"]
        assert fixture.host_info(pair["dialog"]) == pair["dialogHost"]
        assert fixture.generation(pair["terminal"]) == pair["generation"]
        with fixture.client.attach(pair["terminal"]) as view:
            fixture.echo(fixture.client, view, "AfterRejectedIncompleteSelection")
        result["onceOnlyPendingApproval"] = fixture.finish(fixture.client, chat, ask)
    assert preserved, "Incomplete selected bundle replaced or interrupted the original ready node"
    result["exit"] = 0
except BaseException as error:
    result.update(errorType=type(error).__name__, stack=traceback.format_tb(error.__traceback__))
finally:
    # Stop the owned keeper first, preventing a respawn during cleanup.
    cleanup_errors = []
    for _, row in fixture.keepers:
        try:
            fixture.stop(row)
        except BaseException as error:
            cleanup_errors.append(dict(phase="stop_keeper", errorType=type(error).__name__))
    try:
        observe()
    except (FileNotFoundError, ValueError, KeyError):
        pass
    except BaseException as error:
        cleanup_errors.append(dict(phase="adopt_private_endpoint", errorType=type(error).__name__))
    fixture.program = None
    try:
        fixture.close()
    except BaseException as error:
        cleanup_errors.append(dict(phase="close_owned_fixture", errorType=type(error).__name__))
    result["ownedCleanupPassed"] = not cleanup_errors
    if cleanup_errors:
        result.update(exit=1, cleanupErrors=cleanup_errors)
    (report / "selection-result.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
sys.exit(result["exit"])
