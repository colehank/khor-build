"""Use the original finite owner with real, private, loopback SSH hops."""
import subprocess
import sys
from pathlib import Path

source, output = map(Path, sys.argv[1:])
subprocess.run([sys.executable, str(Path(__file__).with_name("prepare-owned-process-probe.py")),
                str(source), str(output)], check=True)
unix = output / "src/khor_agent_process_unix.rs"
text = unix.read_text()
point = '                            eprintln!("OWNED_EPERM pid={} count={} members={:?}", self.child.id(), count, members);'
assert text.count(point) == 1
text = text.replace(point, point + r'''
                            let first_errno = std::io::Error::last_os_error().raw_os_error();
                            let mut full_members = [0 as libc::pid_t; 128];
                            let full_count = unsafe {
                                libc::proc_listpgrppids(self.child.id() as libc::pid_t,
                                    full_members.as_mut_ptr().cast(),
                                    std::mem::size_of_val(&full_members) as libc::c_int)
                            };
                            eprintln!("OWNED_GROUP_DETAIL pid={} first_errno={:?} full_count={} full_members={:?}",
                                self.child.id(), first_errno, full_count,
                                &full_members[..(full_count.max(0) as usize).min(full_members.len())]);
''')
point = '            let error = io::Error::last_os_error();\n'
assert text.count(point) == 1
text = text.replace(point, point + '            eprintln!("OWNED_TERMINATE_ERROR pid={} errno={:?} owned={}", self.child.id(), error.raw_os_error(), self.owns_group);\n')
unix.write_text(text)
metadata = output / "source-hashes.json"
identity = __import__("json").loads(metadata.read_text())
identity["diagnosticOnly"] = "Logs at original terminate error and EPERM group check, including a second bounded group enumeration; no process policy or acceptance condition changes"
metadata.write_text(__import__("json").dumps(identity, indent=2) + "\n")
(output / "src/main.rs").write_text(r'''
#[path="khor_agent_process.rs"] mod agent_process;
#[path="join_process.rs"] mod join_process;
use std::{process::Command,time::Duration};
fn main() {
    let home=std::env::var("PROBE_HOME").unwrap();
    let config=std::env::var("PROBE_SSH_CONFIG").unwrap();
    let options=["IgnoreUnknown=ForkAfterAuthentication", "ControlMaster=no",
                 "ControlPersist=no", "ForkAfterAuthentication=no"];
    let mut failures=0;
    for case in ["direct", "jump", "jump-input", "jump-tail", "jump-background"] {
        for iteration in 0..12 {
            let mut command=Command::new("/usr/bin/ssh");
            for option in options {command.args(["-o", option]);}
            command.args(["-F", &config, "-o", "BatchMode=yes"]);
            if case!="direct" {
                // Same road shape and finite options as Dest::road_for(true).
                let owned=options.iter().map(|x| format!("-o {x} ")).collect::<String>();
                let quoted=format!("'{}'",config.replace('\'',"'\\''"));
                let proxy=format!("ProxyCommand=ssh -F {quoted} {owned}-o BatchMode=yes -o ConnectTimeout=8 -W %h:%p 'jump'");
                command.args(["-o", &proxy]);
            }
            let remote=match case {
                "jump-input"=>"cat >/dev/null; printf marker",
                "jump-tail"=>"i=0; while [ $i -lt 512 ]; do printf marker; i=$((i+1)); done",
                "jump-background"=>"sleep 0.05 >/dev/null 2>&1 & printf marker",
                _=>"printf marker",
            };
            command.args(["target",remote]);
            command.env_clear().env("HOME",&home).env("TMPDIR",&home).env("PATH","/usr/bin:/bin");
            let input=if case=="jump-input" {vec![b'x';1024*1024]} else {Vec::new()};
            let expected=if case=="jump-tail" {"marker".repeat(512)} else {"marker".into()};
            let now=std::time::Instant::now();
            let row=match join_process::run(command,&input,Duration::from_secs(20)) {
                Ok(out)=>{
                    let correct=out.status.success() && !out.timed_out && out.stdout==expected.as_bytes();
                    if !correct {failures+=1;}
                    serde_json::json!({"case":case,"iteration":iteration,"status":out.status.code(),"correct":correct,"timedOut":out.timed_out,"stdoutBytes":out.stdout.len(),"stderr":String::from_utf8_lossy(&out.stderr),"stderrTruncated":out.stderr_truncated,"elapsedMs":now.elapsed().as_millis()})
                },
                Err(error)=>{failures+=1;serde_json::json!({"case":case,"iteration":iteration,"error":error,"elapsedMs":now.elapsed().as_millis()})},
            };
            println!("{row}");
        }
    }
    if failures!=0 {std::process::exit(1);}
}
''')
