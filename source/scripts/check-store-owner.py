#!/usr/bin/env python3
"""Exercise the production ownership rules and scratch SSH boundary.

Requires Cargo and rustc, but no installed khor. Build the production runtime
dependencies with the workspace lockfile; the ownership and SSH probes use only
scratch state and a supplied machine fingerprint. Node's hardware lookup and
the CLI dispatch are separately covered by their Cargo tests.
"""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def main():
    repo = Path(__file__).resolve().parent.parent
    module = repo / "crates/node/src/store_owner.rs"
    output = Path(os.environ.get("STORE_OWNER_OUT") or tempfile.mkdtemp(prefix="khor-owner-evidence-"))
    output.mkdir(parents=True, exist_ok=True)
    report = {"module_sha256": hashlib.sha256(module.read_bytes()).hexdigest(), "checks": []}

    def run(name, args, env=None):
        result = subprocess.run(args, env=env, text=True, capture_output=True, timeout=180)
        (output / (name + ".log")).write_text(result.stdout + result.stderr)
        report["checks"].append({"name": name, "code": result.returncode})
        (output / "results.json").write_text(json.dumps(report, indent=2) + "\n")
        print(name, "PASS" if result.returncode == 0 else "FAIL")
        if result.returncode:
            print(result.stdout + result.stderr, file=sys.stderr, end="")
        return result.returncode

    with tempfile.TemporaryDirectory(prefix="khor-owner-rust-") as directory:
        scratch = Path(directory).resolve()
        for name in ("home", "runtime", "tmp"):
            (scratch / name).mkdir(mode=0o700)
        build_environment = {
            **os.environ,
            "RUSTUP_HOME": os.environ.get("RUSTUP_HOME", str(Path.home() / ".rustup")),
            "CARGO_HOME": os.environ.get("CARGO_HOME", str(Path.home() / ".cargo")),
            "CARGO_TARGET_DIR": str(scratch / "target"),
            "CARGO_BUILD_JOBS": "1",
            "CARGO_INCREMENTAL": "0",
            "HOME": str(scratch / "home"),
            "KHOR_HOME": str(scratch / "home/.khor"),
            "KHOR_RUNTIME_DIR": str(scratch / "runtime"),
            "TMPDIR": str(scratch / "tmp"),
        }
        lock = repo / "Cargo.lock"
        report["lock_sha256"] = hashlib.sha256(lock.read_bytes()).hexdigest()
        if run("compile-dependencies", ["cargo", "build", "--locked", "-j1", "--lib",
                "--manifest-path", str(repo / "Cargo.toml"), "-p", "khor-runtime",
                "--message-format=json"], build_environment):
            return 1
        artifacts = []
        for line in (output / "compile-dependencies.log").read_text().splitlines():
            try:
                artifacts.append(json.loads(line))
            except ValueError:
                pass
        assert artifacts[-1] == {"reason": "build-finished", "success": True}
        dependencies = {}
        required = ("khor_runtime", "tempfile") + (("libc",) if os.name == "posix" else ())
        for name in required:
            candidates = {path for row in artifacts
                          if row.get("reason") == "compiler-artifact" and row["target"]["name"] == name
                          for path in row["filenames"] if path.endswith(".rlib")}
            assert len(candidates) == 1, (name, candidates)
            dependencies[name] = Path(candidates.pop())
        assert hashlib.sha256(lock.read_bytes()).hexdigest() == report["lock_sha256"]
        report["production_dependencies"] = {
            name: {"path": str(path), "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}
            for name, path in dependencies.items()
        }
        dependency_dirs = {path.parent for path in dependencies.values()}
        rust_flags = ["--edition=2024"]
        for directory in sorted(dependency_dirs):
            assert directory.is_dir() and directory.resolve().is_relative_to(scratch / "target")
            rust_flags.extend(["-L", "dependency=" + str(directory)])
        for name, path in dependencies.items():
            rust_flags.extend(["--extern", name + "=" + str(path)])
        tests = scratch / "owner-tests"
        if run("compile-tests", ["rustc", *rust_flags, "--test", str(module), "-o", str(tests)], build_environment):
            return 1
        if run("rust-rules", [str(tests)], build_environment):
            return 1
        probe = scratch / "probe.rs"
        # Path is escaped as a Rust string (JSON string escaping is compatible
        # for this UTF-8 path once ensure_ascii is disabled).
        probe.write_text("#[path = " + json.dumps(str(module), ensure_ascii=False) + "]\n" + '''mod store_owner;
fn main() {
    let args: Vec<String> = std::env::args().collect();
    assert_eq!(args.len(), 4);
    if let Err(error) = store_owner::verify(std::path::Path::new(&args[1]), &args[2], Some(&args[3])) {
        eprintln!("{error:?}");
        std::process::exit(1);
    }
}
''')
        binary = scratch / "owner-probe"
        if run("compile-probe", ["rustc", *rust_flags, str(probe), "-o", str(binary)], build_environment):
            return 1
        environment = {**build_environment, "ONSET_TEST_OWNER_VERIFIER": str(binary),
                       "ONSET_TEST_OUT": str(output / "uninstall"), "PYTHONDONTWRITEBYTECODE": "1"}
        return run("uninstall-with-rust-owner", [sys.executable, str(repo / "scripts/check-onset-uninstall.py")], environment)


if __name__ == "__main__":
    sys.exit(main())
