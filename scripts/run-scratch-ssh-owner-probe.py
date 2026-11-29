"""Private SSH world: no system SSH config, real Khor state or service manager."""
import json
import os
from pathlib import Path
import pwd
import shlex
import socket
import subprocess
import sys
import time

binary, root, evidence = map(Path, sys.argv[1:])
root.mkdir()
home = root / "client-home"
home.mkdir()
env = {"HOME": str(home), "TMPDIR": str(home), "PATH": "/usr/bin:/bin"}
key = root / "client-key"
subprocess.run(["/usr/bin/ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(key)], env=env, check=True)
config, known, children, hosts = [], [], [], []
user = pwd.getpwuid(os.getuid()).pw_name
try:
    for alias in ["target", "jump"]:
        part = root / alias
        part.mkdir()
        far_home = part / "home"
        far_home.mkdir()
        hostkey = part / "hostkey"
        subprocess.run(["/usr/bin/ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(hostkey)], env=env, check=True)
        authorized = part / "authorized_keys"
        authorized.write_bytes(key.with_suffix(".pub").read_bytes())
        wrapper = part / "wrap.sh"
        wrapper.write_text("#!/bin/sh\nexport HOME=" + shlex.quote(str(far_home)) +
                           "\ncase \"$HOME\" in " + shlex.quote(str(root)) + "/*) ;; *) exit 97 ;; esac\n" +
                           "cd \"$HOME\" || exit 97\nexec /bin/sh -c \"${SSH_ORIGINAL_COMMAND:?}\"\n")
        wrapper.chmod(0o700)
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            port = listener.getsockname()[1]
        settings = part / "sshd_config"
        settings.write_text(f"Port {port}\nListenAddress 127.0.0.1\nHostKey {hostkey}\nPidFile {part}/sshd.pid\n"
                            f"AuthorizedKeysFile {authorized}\nStrictModes no\nUsePAM no\nPasswordAuthentication no\n"
                            f"KbdInteractiveAuthentication no\nPubkeyAuthentication yes\nAllowTcpForwarding yes\nForceCommand {wrapper}\n")
        child = subprocess.Popen(["/usr/sbin/sshd", "-D", "-f", str(settings), "-E", str(evidence / (alias + "-sshd.log"))], env=env)
        children.append(child)
        hosts.append({"alias": alias, "port": port, "ownedSshdPid": child.pid, "home": str(far_home)})
        config.append(f"Host {alias}\n HostName 127.0.0.1\n Port {port}\n HostKeyAlias {alias}\n")
        known.append(alias + " " + " ".join(hostkey.with_suffix(".pub").read_text().split()[:2]) + "\n")
        deadline = time.monotonic() + 8
        while True:
            assert child.poll() is None, (alias, child.returncode)
            try:
                with socket.create_connection(("127.0.0.1", port), 0.1):
                    break
            except OSError:
                assert time.monotonic() < deadline, alias
                time.sleep(0.05)
    config.append(f"Host *\n User {user}\n IdentityFile {key}\n IdentitiesOnly yes\n UserKnownHostsFile {root}/known_hosts\n GlobalKnownHostsFile /dev/null\n StrictHostKeyChecking yes\n")
    (root / "known_hosts").write_text("".join(known))
    config_path = root / "config"
    config_path.write_text("".join(config))
    # Plain SSH confirms the fixture before the original Rust owner is exercised.
    for jump in [False, True]:
        command = ["/usr/bin/ssh", "-F", str(config_path), "-o", "BatchMode=yes"]
        if jump:
            command += ["-o", f"ProxyCommand=ssh -F {shlex.quote(str(config_path))} -o BatchMode=yes -W %h:%p jump"]
        result = subprocess.run(command + ["target", "printf marker"], env=env, capture_output=True, timeout=20)
        assert result.returncode == 0 and result.stdout == b"marker", (jump, result.returncode, result.stderr)
    (evidence / "fixture.json").write_text(json.dumps({"hosts": hosts, "plainDirectAndJumpPassed": True,
        "scope": "Unprivileged loopback sshds with generated keys and forced private HOME. No system sshd, user config or Khor installation used."}, indent=2) + "\n")
    with (evidence / "observations.jsonl").open("wb") as out, (evidence / "stderr.log").open("wb") as err:
        result = subprocess.run([str(binary)], env={**env, "PROBE_HOME": str(home), "PROBE_SSH_CONFIG": str(config_path)}, stdout=out, stderr=err, timeout=240)
    raise SystemExit(result.returncode)
finally:
    receipts = []
    for child in children:
        child.terminate()
        try:
            status = child.wait(timeout=5)
        except subprocess.TimeoutExpired:
            child.kill()
            status = child.wait(timeout=5)
        receipts.append({"ownedSshdPid": child.pid, "reapedStatus": status})
    (evidence / "cleanup.json").write_text(json.dumps(receipts, indent=2) + "\n")
