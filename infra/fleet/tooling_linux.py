"""Root installs only pinned official archives; large mutable caches stay on T1."""
import hashlib
import os
from pathlib import Path
import pwd
import shutil
import subprocess
import tempfile

ROOT = Path('/opt/khor-build')
ARCHIVES = {
    'linux-x64.tar.gz': '54f810059f43463d2caf9d57fec2fc04fab8f57fd207c6d77be57ff7f07ba11f',
    'python-linux.tar.gz': 'ff74eb4cbfedf13968cb04545b4626bbcd1c05bf976f7dbaa625cb5143ef44b7',
    'rustup-init-linux': 'dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13',
    # Official action files at the workflow-pinned commit IDs; setup-python's
    # required problem matcher is included. The staged archive is hash checked.
    'actions-cache.tar.gz': 'e400028933d3c3fa78171783c8f61eca9ced2cb20b5d8ddcb10e2f50230a095d',
}


def install(policy, operator_uid):
    if shutil.disk_usage(ROOT).free < 4 * 1024**3:
        raise RuntimeError('Root filesystem needs 4 GiB free for bounded runner/tool infrastructure')
    operator = pwd.getpwuid(operator_uid).pw_name
    downloads = Path(policy['storage_root']) / 'cache/downloads/runner-2.339.1'
    tools = ROOT / 'tools'
    tools.mkdir(mode=0o755, exist_ok=True)
    for name, digest in ARCHIVES.items():
        target = tools / {'linux-x64.tar.gz': 'runner-2.339.1',
                          'python-linux.tar.gz': 'python-3.13.18',
                          'actions-cache.tar.gz': 'action-cache',
                          'rustup-init-linux': 'bin/rustup'}[name]
        marker = tools / (name + '.sha256')
        if marker.exists() and marker.read_text().strip() == digest and target.exists():
            continue
        with tempfile.NamedTemporaryFile(prefix='khor-tool-', dir=str(tools)) as archive:
            subprocess.run(['/usr/sbin/runuser', '-u', operator, '--', '/bin/cat', str(downloads / name)], stdout=archive, check=True)
            archive.flush()
            h = hashlib.sha256()
            with open(archive.name, 'rb') as source:
                for block in iter(lambda: source.read(1024*1024), b''):
                    h.update(block)
            if h.hexdigest() != digest:
                raise PermissionError('Pinned tool archive checksum mismatch: ' + name)
            if name == 'rustup-init-linux':
                target.parent.mkdir(mode=0o755, exist_ok=True)
                shutil.copyfile(archive.name, target)
                target.chmod(0o755)
                for tool in ['cargo', 'rustc', 'rustfmt', 'cargo-fmt', 'cargo-clippy', 'clippy-driver', 'rustdoc']:
                    link = target.parent / tool
                    if not link.exists():
                        link.symlink_to('rustup')
            else:
                target.mkdir(mode=0o755, exist_ok=True)
                command = ['/bin/tar', '-xzf', archive.name, '-C', str(target)]
                if name == 'python-linux.tar.gz':
                    command.append('--strip-components=1')
                subprocess.run(command, check=True)
            marker.write_text(digest + '\n')
            if name == 'actions-cache.tar.gz':
                for directory, folders, files in os.walk(target):
                    os.chown(directory, 0, 0)
                    os.chmod(directory, 0o755)
                    for filename in files:
                        path = Path(directory) / filename
                        executable = path.stat().st_mode & 0o111
                        os.chown(path, 0, 0)
                        path.chmod(0o755 if executable else 0o644)
    runner = ROOT / 'runner'
    if not runner.exists():
        runner.symlink_to(tools / 'runner-2.339.1')
    diag = runner / '_diag'
    diag.mkdir(mode=0o700, exist_ok=True)
    os.chown(diag, 49920, 49920)
    subprocess.run([str(tools / 'python-3.13.18/bin/python3'), '-I', '-c', 'import ssl,tomllib;print("Python toolchain ready")'], check=True)
    subprocess.run([str(runner / 'bin/Runner.Listener'), '--version'], check=True)
