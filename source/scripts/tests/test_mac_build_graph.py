import json
from pathlib import Path
import stat
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import apple_release as apple


class MacBuildGraphTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.gui = self.root / "apps/gui"
        (self.gui / "src-tauri").mkdir(parents=True)
        (self.gui / "src-tauri/tauri.ci.json").write_text(
            '{"build":{"beforeBuildCommand":""},"bundle":{"icon":[]}}')

    def test_one_compile_builds_all_programs_before_staging_and_bundling(self):
        events = []
        configs = {}

        def run(command, **_):
            phase = command[4]
            events.append(phase)
            configs[phase] = json.loads(command[command.index("--config") + 1])
            if phase == "build":
                self.assertIn("--no-bundle", command)
                packages = [command[i + 1] for i, value in enumerate(command) if value == "--package"]
                self.assertEqual(set(packages), {"khor-gui", "khor-cli", "khor-node"})
                self.assertEqual(configs[phase]["bundle"]["externalBin"], [])
            else:
                self.assertEqual(phase, "bundle")
                self.assertEqual(events, ["build", "stage", "bundle"])
                self.assertEqual(configs[phase]["bundle"]["externalBin"],
                                 ["binaries/khor", "binaries/khor-server"])
                self.assertIn("--no-sign", command)

        with patch.object(apple, "GUI", self.gui), patch.object(apple, "compile_icon"), \
                patch.object(apple, "verify_app"), patch.object(apple, "run", side_effect=run), \
                patch.object(apple, "stage_mac_programs", create=True,
                             side_effect=lambda target: events.append("stage")):
            apple.mac_build("aarch64-apple-darwin", False)
        self.assertEqual(events, ["build", "stage", "bundle"])
        self.assertEqual(configs["build"]["build"], configs["bundle"]["build"])

    def test_failed_compilation_never_stages_or_bundles(self):
        with patch.object(apple, "GUI", self.gui), patch.object(apple, "compile_icon"), \
                patch.object(apple, "verify_app") as verify, \
                patch.object(apple, "run", side_effect=RuntimeError("compile failed")) as run, \
                patch.object(apple, "stage_mac_programs", create=True) as stage:
            with self.assertRaisesRegex(RuntimeError, "compile failed"):
                apple.mac_build("aarch64-apple-darwin", False)
        run.assert_called_once()
        stage.assert_not_called()
        verify.assert_not_called()

    def test_missing_program_stops_before_bundling(self):
        with patch.object(apple, "GUI", self.gui), patch.object(apple, "compile_icon"), \
                patch.object(apple, "verify_app") as verify, patch.object(apple, "run") as run:
            with self.assertRaises(FileNotFoundError):
                apple.mac_build("aarch64-apple-darwin", False)
        run.assert_called_once()
        verify.assert_not_called()

    def test_staged_programs_preserve_target_bytes_and_executable_mode(self):
        for target in ["aarch64-apple-darwin", "x86_64-apple-darwin"]:
            with self.subTest(target=target):
                output = self.root / "target" / target / "release"
                output.mkdir(parents=True)
                for name in ["khor", "khor-server"]:
                    program = output / name
                    program.write_bytes((target + name).encode())
                    program.chmod(0o755)
                with patch.object(apple, "GUI", self.gui):
                    apple.stage_mac_programs(target)
                for name in ["khor", "khor-server"]:
                    staged = self.gui / "src-tauri/binaries" / f"{name}-{target}"
                    self.assertEqual(staged.read_bytes(), (target + name).encode())
                    self.assertEqual(stat.S_IMODE(staged.stat().st_mode), 0o755)

    def test_timestamp_recovery_only_wraps_bundling(self):
        with patch.object(apple, "GUI", self.gui), patch.object(apple, "compile_icon"), \
                patch.object(apple, "verify_app"), patch.object(apple, "required", return_value="fixture"), \
                patch.object(apple, "stage_mac_programs", create=True) as stage, \
                patch.object(apple, "run") as run, patch.object(apple, "run_signed_mac_build") as recovery:
            apple.mac_build("x86_64-apple-darwin", True)
        compile_calls = [call for call in run.call_args_list if call.args[0][:4] == ["npm", "run", "tauri", "--"]]
        self.assertEqual(len(compile_calls), 1)
        self.assertIn("--no-bundle", compile_calls[0].args[0])
        stage.assert_called_once_with("x86_64-apple-darwin")
        recovery.assert_called_once()
        self.assertEqual(recovery.call_args.args[0][4], "bundle")


if __name__ == "__main__":
    unittest.main()
