"""Exercise the netlab runner in a scratch checkout, without a network or Cargo."""

import os
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "netlab.sh"


class NetlabRunnerTest(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory(prefix="khor-netlab-runner-")
        self.addCleanup(self.scratch.cleanup)
        self.root = Path(self.scratch.name)
        (self.root / "scripts").mkdir()
        shutil.copy2(SCRIPT, self.root / "scripts/netlab.sh")
        self.bin = self.root / "tools/bin"
        self.bin.mkdir(parents=True)
        for name, body in {
            "uname": "echo Linux",
            "nft": "exit 0",
            "tc": "exit 0",
            "cargo": '''
printf '%s\\n' "$*" >> "$NETLAB_CALLS"
printf '%s\\n' "${CARGO_TARGET_DIR:-}" "${TMPDIR:-}" > "$NETLAB_PATHS"
case " $* " in
    *' --no-run '*)
        if [ "$NETLAB_FIXTURE" = compile-fail ]; then
            echo 'error: fixture compile failure' >&2
            exit 37
        fi
        echo '    Finished test profile'
        exit 0 ;;
esac
case "$NETLAB_FIXTURE" in
    test-fail)
        echo '[netlab-result] fixture | red | failed'
        echo 'test fixture ... FAILED'
        echo 'test result: FAILED. 0 passed; 1 failed'
        exit 42 ;;
    empty)
        echo 'test result: ok. 0 passed; 0 failed; 8 filtered out'
        exit 0 ;;
    no-report)
        echo 'test fixture ... ok'
        echo 'test result: ok. 1 passed; 0 failed'
        exit 0 ;;
    pass)
        echo '[netlab-result] fixture | green | connected'
        echo 'test fixture ... ok'
        echo 'test result: ok. 1 passed; 0 failed'
        exit 0 ;;
esac
exit 99
''',
        }.items():
            path = self.bin / name
            path.write_text("#!/bin/sh\nset -eu\n" + body + "\n")
            path.chmod(0o755)

    def run_fixture(self, fixture, *filters, workspace=None):
        workspace_env = (
            {"NETLAB_ROOT": str(workspace), "NETLAB_RUN_DIR": "", "CARGO_TARGET_DIR": ""}
            if workspace else {"NETLAB_RUN_DIR": str(self.root / "logs")}
        )
        result = subprocess.run(
            ["sh", str(self.root / "scripts/netlab.sh"), *filters],
            env={
                **os.environ,
                "PATH": f"{self.bin}:{os.environ['PATH']}",
                "NETLAB_TOOLS": str(self.bin.parent),
                **workspace_env,
                "NETLAB_PATHS": str(self.root / "cargo-paths"),
                "NETLAB_CALLS": str(self.root / "calls"),
                "NETLAB_FIXTURE": fixture,
            },
            text=True,
            capture_output=True,
            timeout=10,
        )
        self.output = result.stdout + result.stderr
        calls = self.root / "calls"
        self.calls = calls.read_text().splitlines() if calls.exists() else []
        return result.returncode

    def test_compile_failure_stops_before_scenarios(self):
        self.assertEqual(self.run_fixture("compile-fail"), 37, self.output)
        self.assertEqual(len(self.calls), 1)
        self.assertIn("fixture compile failure", self.output)

    def test_scenario_failure_retains_exit_code_and_report(self):
        self.assertEqual(self.run_fixture("test-fail"), 42, self.output)
        self.assertIn("fixture | red", self.output)
        self.assertIn("test result: FAILED", self.output)

    def test_empty_filter_is_not_a_passing_run(self):
        self.assertNotEqual(self.run_fixture("empty", "misspelled-filter"), 0, self.output)
        self.assertIn("no scenario results", self.output)

    def test_missing_scenario_report_is_not_a_passing_run(self):
        self.assertNotEqual(self.run_fixture("no-report"), 0, self.output)

    def test_success_preserves_filters_and_full_logs(self):
        self.assertEqual(self.run_fixture("pass", "nat", "relay"), 0, self.output)
        self.assertTrue(self.calls[1].endswith("--nocapture nat relay"), self.calls)
        logs = list((self.root / "logs").rglob("*.log"))
        self.assertEqual(len(logs), 2, self.output)
        self.assertTrue(any("Finished test profile" in p.read_text() for p in logs))
        self.assertTrue(any("[netlab-result] fixture" in p.read_text() for p in logs))

    def test_workspace_contains_builds_temporary_state_and_logs(self):
        workspace = self.root / "workspace with spaces"
        self.assertEqual(self.run_fixture("pass", workspace=workspace), 0, self.output)
        paths = (self.root / "cargo-paths").read_text().splitlines()
        self.assertEqual(paths, [str(workspace / "target"), str(workspace / "t")])
        self.assertTrue((workspace / "t").is_dir())
        self.assertEqual(len(list((workspace / "runs").rglob("*.log"))), 2)

    def test_thread_budget_is_explicit_and_invalid_budget_runs_no_cargo(self):
        from unittest.mock import patch
        with patch.dict(os.environ, {"NETLAB_TEST_THREADS": "1"}):
            self.assertEqual(self.run_fixture("pass"), 0, self.output)
        self.assertIn("--test-threads 1", self.calls[1])
        (self.root / "calls").unlink()
        with patch.dict(os.environ, {"NETLAB_TEST_THREADS": "zero"}):
            self.assertEqual(self.run_fixture("pass"), 2, self.output)
        self.assertEqual(self.calls, [])

    def test_turing_checkout_and_runner_home_are_passed_to_ssh(self):
        (self.bin / "uname").write_text("#!/bin/sh\necho Darwin\n")
        for name in ("rsync", "ssh"):
            script = self.bin / name
            script.write_text('#!/bin/sh\nprintf "%s\\n" "$@" >> "$NETLAB_REMOTE_CALLS"\n')
            script.chmod(0o755)
        calls = self.root / "storage-calls"
        result = subprocess.run(
            ["/bin/sh", str(self.root / "scripts/netlab.sh"), "case"],
            env={**os.environ, "PATH": f"{self.bin}:{os.environ['PATH']}",
                 "NETLAB_REMOTE_CALLS": str(calls)},
            text=True, capture_output=True, timeout=10,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        forwarded = calls.read_text()
        self.assertIn('mkdir -p "$HOME/khor-netlab/src/runner"', forwarded)
        self.assertIn("turing:khor-netlab/src/runner/", forwarded)
        self.assertIn(
            'NETLAB_ROOT="$HOME/khor-netlab" sh "$HOME/khor-netlab/src/runner/scripts/netlab.sh"',
            forwarded,
        )

    def test_remote_filters_are_literal_and_ssh_failure_propagates(self):
        (self.bin / "uname").write_text("#!/bin/sh\necho Darwin\n")
        capture = self.root / "capture.py"
        capture.write_text(
            "import json, os, sys\n"
            "with open(os.environ['NETLAB_REMOTE_ARGS'], 'w') as output:\n"
            "    json.dump(sys.argv[1:], output)\n"
        )
        import shlex
        mocks = {
            "rsync": "exit 0",
            "ssh": '/bin/sh -c "$2"\nexit 29',
            "sh": f'exec {shlex.quote(sys.executable)} {shlex.quote(str(capture))} "$@"',
        }
        for name, body in mocks.items():
            path = self.bin / name
            path.write_text("#!/bin/sh\nset -eu\n" + body + "\n")
            path.chmod(0o755)
        marker = self.root / "unexpected-execution"
        filters = ["with space", "one'two", f"$(touch {marker})", "a; echo unexpected", "last\n\n"]
        result = subprocess.run(
            ["/bin/sh", str(self.root / "scripts/netlab.sh"), "--on", "fixture-host", *filters],
            env={**os.environ, "PATH": f"{self.bin}:{os.environ['PATH']}",
                 "NETLAB_REMOTE_ARGS": str(self.root / "remote-args.json")},
            text=True, capture_output=True, timeout=10,
        )
        self.assertEqual(result.returncode, 29, result.stderr)
        received = json.loads((self.root / "remote-args.json").read_text())
        self.assertEqual(received, ["/tmp/khor-netlab-src/scripts/netlab.sh", *filters])
        self.assertFalse(marker.exists())


if __name__ == "__main__":
    unittest.main()
