"""Compile the actual finite process owner in an isolated, small diagnostic crate."""
import hashlib
import json
import shutil
import sys
import tomllib
from pathlib import Path

if sys.argv[1] == "verify-lock":
    source, output, evidence = map(Path, sys.argv[2:])
    def registry_rows(path):
        return {(p["name"], p["version"], p.get("source"), p.get("checksum"))
                for p in tomllib.loads(path.read_text())["package"] if p.get("source")}
    expected = registry_rows(source / "Cargo.lock")
    actual = registry_rows(output / "Cargo.lock")
    extra = actual - expected
    assert not extra, ("probe must use only registry identities in the product lock", sorted(extra))
    shutil.copy2(output / "Cargo.lock", evidence / "Cargo.lock")
    (evidence / "lock-verification.json").write_text(json.dumps({
        "allRegistryPackagesMatchProductLock": True,
        "registryPackages": len(actual),
        "scope": "The standalone probe may prune unused workspace entries; the original source lock is unchanged",
    }, indent=2) + "\n")
    raise SystemExit(0)

source, output = map(Path, sys.argv[1:])
output.mkdir()
code = output / "src"
code.mkdir()
hashes = {}
for name in ["khor_agent_process.rs", "khor_agent_process_unix.rs",
             "khor_agent_process_windows.rs", "join_process.rs"]:
    original = source / "crates/node/src" / name
    data = original.read_bytes()
    hashes[name] = hashlib.sha256(data).hexdigest()
    (code / name).write_bytes(data)
unix = code / "khor_agent_process_unix.rs"
text = unix.read_text()
point = "                            if count == 1 && members[0] == self.child.id() as libc::pid_t {"
assert text.count(point) == 1
text = text.replace(point, '''                            eprintln!("OWNED_EPERM pid={} count={} members={:?}", self.child.id(), count, members);
''' + point)
unix.write_text(text)
(output / "source-hashes.json").write_text(json.dumps({
    "source": str(source), "originalFilesSha256": hashes,
    "diagnosticOnly": "One log at the existing Darwin EPERM group check; no process policy changes",
}, indent=2) + "\n")
(output / "Cargo.toml").write_text(f'''[package]
name = "khor-owned-process-probe"
version = "0.0.0"
edition = "2024"
[workspace]
[dependencies]
khor-runtime = {{ path = "{source / 'crates/runtime'}" }}
libc = "0.2"
serde_json = "1"
''')
lock = (source / "Cargo.lock").read_text()
lock += '''
[[package]]
name = "khor-owned-process-probe"
version = "0.0.0"
dependencies = ["khor-runtime", "libc", "serde_json"]
'''
(output / "Cargo.lock").write_text(lock)
(code / "main.rs").write_text(r'''
#[path="khor_agent_process.rs"] mod agent_process;
#[path="join_process.rs"] mod join_process;
use std::{process::Command,time::Duration};
fn main() {
    let home=std::env::var("PROBE_HOME").unwrap();
    for case in ["shell", "ssh-version", "proxy-fast", "proxy-short", "proxy-fork"] {
        for iteration in 0..16 {
            let mut command=if case=="shell" {
                let mut c=Command::new("/bin/sh");c.args(["-c","printf marker"]);c
            } else {
                let mut c=Command::new("/usr/bin/ssh");
                if case=="ssh-version" {c.arg("-V");} else {
                    let proxy=match case {
                        "proxy-fast"=>"ProxyCommand=/usr/bin/true",
                        "proxy-short"=>"ProxyCommand=/bin/sh -c 'sleep 0.02; exit 0'",
                        _=>"ProxyCommand=/bin/sh -c 'sleep 0.02 & exit 0'",
                    };
                    c.args(["-F","/dev/null","-o","BatchMode=yes","-o","ControlMaster=no","-o","ControlPersist=no","-o","ForkAfterAuthentication=no","-o","UserKnownHostsFile=/dev/null","-o","GlobalKnownHostsFile=/dev/null","-o",proxy,"127.0.0.1","true"]);
                }
                c
            };
            command.env_clear().env("HOME",&home).env("TMPDIR",&home).env("PATH","/usr/bin:/bin");
            let now=std::time::Instant::now();
            let row=match join_process::run(command,&[],Duration::from_secs(3)) {
                Ok(out)=>serde_json::json!({"case":case,"iteration":iteration,"status":out.status.code(),"timedOut":out.timed_out,"stdoutBytes":out.stdout.len(),"stderrBytes":out.stderr.len(),"stderrTruncated":out.stderr_truncated,"elapsedMs":now.elapsed().as_millis()}),
                Err(error)=>serde_json::json!({"case":case,"iteration":iteration,"error":error,"elapsedMs":now.elapsed().as_millis()}),
            };
            println!("{row}");
        }
    }
}
''')
