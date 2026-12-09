"""Bind an owned foreground entry, keeper and resident without starting or stopping them."""
import ctypes
from ctypes import wintypes
from pathlib import Path


def observe(fixture, node):
    assert node["pid"] not in fixture.protected
    assert fixture.owned[node["pid"]]["birth"] == node["birth"], "Resident was not already owned"
    assert Path(node["image"]).resolve(strict=True).is_relative_to(fixture.root.resolve(strict=True))
    assert node["sha256"] in fixture.config["permittedResidentSHA256"], "Resident image is not pinned"
    fixture.same(node)
    parents = fixture.process_parents()
    keeper_pid = parents[node["pid"]]
    assert keeper_pid not in fixture.protected, "Resident parent is a protected process"
    matches = [(index, launcher, saved) for index, (launcher, saved) in enumerate(fixture.keepers)
               if keeper_pid == saved["pid"] or parents.get(keeper_pid) == launcher.pid]
    assert len(matches) == 1, "Resident keeper must have one exact owned entry"
    index, launcher, saved = matches[0]
    entry = fixture.owned[launcher.pid]
    assert entry["pid"] not in fixture.protected
    times = [ctypes.c_uint64() for _ in range(4)]
    assert fixture.kernel.GetProcessTimes(wintypes.HANDLE(int(launcher._handle)),
                                         *(ctypes.byref(value) for value in times))
    assert times[0].value == entry["birth"], "Foreground entry handle does not match its birth"
    entry_state = fixture.identity(launcher.pid, physical=False)
    if entry_state is None:
        assert launcher.poll() is not None, "Foreground entry disappeared without an exit"
    else:
        assert entry_state["birth"] == entry["birth"], "Foreground entry PID reused"

    keeper = fixture.identity(keeper_pid)
    assert keeper is not None
    path = Path(keeper["image"]).resolve(strict=True)
    assert path.name.lower() == "khor.exe", "Resident parent is not a CLI image"
    assert keeper["sha256"] in {fixture.config["oldCliSHA256"], fixture.config["currentCliSHA256"]}, \
        "Resident parent image differs from both frozen CLI roles"
    detached = keeper_pid != launcher.pid
    if detached:
        root = fixture.root.resolve(strict=True)
        runtime = (fixture.root / "runtime").resolve(strict=True)
        assert runtime.is_relative_to(root) and path.is_relative_to(runtime), \
            "Detached keeper is outside this fixture's private runtime"
        assert parents.get(keeper_pid) == launcher.pid, "Detached keeper has a foreign entry"
    else:
        assert path == fixture.program.resolve(strict=True), "Legacy keeper is not the owned entry image"
    if keeper_pid == saved["pid"]:
        assert keeper["birth"] == saved["birth"], "Saved keeper PID reused"
    receipt = fixture.store / "serve.pid"
    assert int(receipt.read_text().strip()) == keeper_pid, "Keeper receipt differs from the resident's actual parent"
    # Recheck both identities and the actual parent relationship after physical
    # file hashing. No receipt or image path alone authorizes adoption.
    fixture.same(node)
    fixture.same(keeper)
    after = fixture.process_parents()
    assert after.get(node["pid"]) == keeper_pid
    if detached:
        assert after.get(keeper_pid) == launcher.pid
    fixture.adopt(keeper)
    # The first element remains the original Popen for foreground reaping;
    # the second is the independently proved lifetime owner used by all
    # existing stop, continuity and automatic-recovery assertions.
    fixture.keepers[index] = (launcher, keeper)
    clients = []
    for process, _ in fixture.keepers:
        original = fixture.owned[process.pid]
        actual = fixture.identity(process.pid, physical=False)
        assert actual is None or actual["birth"] == original["birth"]
        clients.append(dict(original=original, current=actual, exit=process.poll()))
    value = dict(foregroundEntry=entry, foregroundEntryState=entry_state,
                 foregroundEntryExit=launcher.poll(), keeper=keeper, resident=node,
                 detachedPrivateKeeper=detached, recordedKeeperPid=keeper_pid,
                 observedRoleProcessIds=sorted({entry["pid"], keeper_pid, node["pid"]}),
                 allForegroundEntries=clients, foregroundClientsRemainInOwnedCleanupAndResourceAccounting=True,
                 keeperAndResidentRemainInOwnedCleanup=True, noProcessStartedOrStoppedByObservation=True)
    fixture.record("resident_process_roles_proved", **value)
    return value
