"""Portable logic checks only. Never invokes a Windows API or proves S5."""
from contextlib import contextmanager
import importlib.util
from pathlib import Path
import sys
sys.dont_write_bytecode = True
file = Path(__file__).parent / "installed-gui" / "glisse-win32-proof.py"
spec = importlib.util.spec_from_file_location("native_proof", file)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class OwnedRelations:
    def __init__(self, parents, starts, dead=()):
        self.parents, self.starts, self.dead, self.queried = parents, starts, dead, []

    def parent(self, handle, pid):
        return self.parents[pid]

    def started(self, handle):
        return self.starts[handle]

    def alive(self, handle):
        return handle not in self.dead

    @contextmanager
    def handle(self, pid):
        self.queried.append(pid)
        yield pid


direct = OwnedRelations({42: 7}, {42: 200})
assert module.Win32.descendant(direct, 42, 42, 7, 100)
assert direct.queried == [], "do not query any unrelated process to prove a direct child"
chain = OwnedRelations({42: 41, 41: 7}, {42: 200, 41: 150})
assert module.Win32.descendant(chain, 42, 42, 7, 100) and chain.queried == [41]
reused = OwnedRelations({42: 41, 41: 7}, {42: 200, 41: 300})
assert not module.Win32.descendant(reused, 42, 42, 7, 100)
dead = OwnedRelations({42: 41, 41: 7}, {42: 200, 41: 150}, dead=(41,))
assert not module.Win32.descendant(dead, 42, 42, 7, 100)
unrelated = OwnedRelations({42: 40, 40: 0}, {42: 200, 40: 50})
assert not module.Win32.descendant(unrelated, 42, 42, 7, 100)
assert unrelated.queried == [40], "only the necessary ancestry relation is queried"
cycle = OwnedRelations({42: 41, 41: 42}, {42: 200, 41: 150})
assert not module.Win32.descendant(cycle, 42, 42, 7, 100)
try:
    module.Win32.failed(5)
except module.ProofError as error:
    assert error.kind == "permission" and error.status == -2147024891
else:
    raise AssertionError("real API denial must not become a proof")
print("PASS bounded ancestry, PID reuse/death rejection and numeric denial protocol; no Windows APIs invoked")
