#!/usr/bin/env python3
"""Run the same execution lifecycle contracts on each native desktop platform."""
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import time


def main():
    for stream in (sys.stdout, sys.stderr):
        reconfigure = getattr(stream, "reconfigure", None)
        if reconfigure is not None:
            reconfigure(encoding="utf-8", errors="replace")
    output = Path(os.environ.get("SESSION_EXECUTION_EVIDENCE", "session-execution-evidence"))
    output.mkdir(parents=True, exist_ok=True)
    source = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    filters = ["command_task", "user_environment", "shell_start::", "integration::", "answers::", "host::ring_file_tests", "host::handshake_tests", "once::shell_claim_tests", "live::tests::startup_failure", "host::startup_failure_tests", "platform_path_tests", "mcp::tests", "link::execution::tests", "link::legacy_shell_tests", "runtime_image::compatibility_tests"]
    if sys.platform == "win32":
        # This bounded login probe is Unix-only; Windows uses its native
        # inherited environment, covered by the path and real worker checks.
        filters.remove("user_environment")
        filters.extend(["live::tests::windows_close", "win_process::tests",
                        "commands::tests::history_is_searched_by_words_directory_and_failure"])
    # Keep native transcript and file-lock coverage on the same desktop matrix.
    filters.extend(["adaptor::codex", "host::agent_draft::tests",
                    "agent_fleet::", "files::tests", "session_import::stored::"])
    # A listed terminal owns its agent history even when the shell has a
    # different Khor ID. Preserve this check alongside the cold-store cases.
    filters.extend(["live::tests::a_hosted_codex_row_learns_its_rollout_from_the_pid_under_its_host",
                    "live::tests::a_khor_terminal_wears_the_agent_inside_it_and_ends_only_with_its_shell"])
    target = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--no-deps"], text=True
    ))["target_directory"]
    debug = Path(target) / "debug"
    suffix = ".exe" if sys.platform == "win32" else ""
    commands = [
        ["cargo", "build", "--locked", "-p", "khor-cli", "--bin", "khor",
         "-p", "khor-node", "--bin", "khor-server", "-p", "khor-acp", "--bin", "acp-stub"],
        [sys.executable, "scripts/check-session-server.py", str(debug / f"khor{suffix}"),
         "--sidecar", str(debug / f"khor-server{suffix}"), "--acp", str(debug / f"acp-stub{suffix}")],
    ]
    commands.extend(
        ["cargo", "test", "--locked", "-p", "khor-node", "--lib", name,
         "--", "--nocapture", "--test-threads=1"]
        for name in filters
    )
    commands.append(["cargo", "test", "--locked", "-p", "khor-node", "--test", "execution_wire", "--", "--nocapture", "--test-threads=1"])
    commands.append(["cargo", "test", "--locked", "--no-fail-fast", "-p", "khor-cli", "--test", "command_tasks",
                     "--test", "mcp_terminals", "--test", "run", "--test", "open",
                     "--", "--nocapture", "--test-threads=1"])
    if sys.platform == "win32":
        # Only the Windows Tauri library compiles the native command transport.
        # Catch changes to async command signatures before release packaging.
        commands.append(["cargo", "check", "--locked", "-p", "khor-gui", "--lib"])
    report = {"source": source, "platform": platform.platform(), "checks": []}
    code = 0
    try:
        for index, command in enumerate(commands):
            started = time.monotonic()
            log = output / f"{index:02d}.log"
            print("Running " + " ".join(command), flush=True)
            with log.open("wb") as stream:
                completed = subprocess.run(command, stdout=stream, stderr=subprocess.STDOUT, check=False)
            report["checks"].append({"command": command, "exit": completed.returncode,
                                      "seconds": time.monotonic() - started, "log": log.name})
            if completed.returncode:
                print(log.read_text(encoding="utf-8", errors="replace")[-24000:])
                # These contracts run in separate processes. Retain the first
                # failure while still collecting worker, MCP and CLI evidence.
                if not code:
                    code = completed.returncode
    finally:
        (output / "result.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    return code


if __name__ == "__main__":
    sys.exit(main())
