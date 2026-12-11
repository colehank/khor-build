"""Exercise a development desktop client with an existing or freshly launched keeper on a Mac."""
import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from release_manifest import executable_info


def wait(check, process, description):
    deadline = time.monotonic() + 60
    while time.monotonic() < deadline:
        if process.poll() is not None:
            raise RuntimeError(f"{description}: process exited with {process.returncode}")
        try:
            result = check()
        except (FileNotFoundError, json.JSONDecodeError):
            result = None
        if result:
            return result
        time.sleep(.15)
    raise TimeoutError(description)


@contextmanager
def running(command, env, log):
    with log.open('wb') as output:
        child = subprocess.Popen(command, env=env, cwd=env['HOME'], stdin=subprocess.DEVNULL,
                                 stdout=output, stderr=subprocess.STDOUT)
        try:
            yield child
        finally:
            if child.poll() is None:
                child.terminate()
                try:
                    child.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    child.kill()
                    child.wait(timeout=10)


def check(gui, cli, report):
    report.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='khor-dev-window-') as temporary:
        private = Path(temporary)
        app = private / 'gui' / gui.name
        app.parent.mkdir()
        shutil.copy2(gui, app)
        gui_info, cli_info = executable_info(app), executable_info(cli)
        assert gui_info['component'] == 'desktop-app' and cli_info['component'] == 'cli'
        assert gui_info['build'] == cli_info['build'] and gui_info['build']['release'] is None

        def environment(name):
            home = private / name
            home.mkdir(mode=0o700)
            store = home / 'store'
            dot = store / '.khor'
            dot.mkdir(parents=True)
            (dot / 'relays.json').write_text('{"relays":[{"url":"http://127.0.0.1:9"}],"only_mine":true}')
            env = dict(os.environ, HOME=str(home), KHOR_HOME=str(store), KHOR_RUNTIME_DIR=str(home/'runtime'),
                       KHOR_NO_MDNS='1', KHOR_BIND_IP='127.0.0.1', KHOR_NAME=name,
                       KHOR_WEB_MODE='off', KHOR_SHELL='/bin/sh', KHOR_DESKTOP_CLI=str(cli))
            return env, dot

        def owner(dot):
            record = json.loads((dot/'endpoint.json').read_text())
            pid = record['pid']
            birth = subprocess.check_output(['ps','-p',str(pid),'-o','lstart='],text=True,timeout=3).strip()
            assert birth and record['ipc_port']
            return {'pid':pid, 'birth':birth, 'identity':record['id']}

        env, dot = environment('existing')
        def command(*args):
            return subprocess.check_output([str(cli), *args], env=env, cwd=env['HOME'], text=True, timeout=30).strip()
        with running([cli,'serve'], env, report/'keeper.log') as keeper:
            before = wait(lambda: owner(dot),keeper,'existing node readiness')
            terminal = command('open','-d','--title','development startup')
            try:
                def generation():
                    return json.loads(command('terminal','read',terminal))['output']['generation']
                original = generation()
                log = report/'existing-window.log'
                with running([app],env,log) as window:
                    wait(lambda: b'khor app: connected to the resident' in log.read_bytes(),
                         window,'window authenticated the existing resident')
                    assert keeper.poll() is None and owner(dot) == before and generation() == original
                    client_pid = window.pid
                assert keeper.poll() is None and owner(dot) == before and generation() == original
            finally:
                command('close',terminal)
        env, dot = environment('vacant')
        vacant_terminal = None
        local = None
        try:
            with running([app],env,report/'vacant-window.log') as window:
                local = wait(lambda: owner(dot),window,'window launched an independent resident')
                assert local['pid'] != window.pid
                vacant_terminal = command('open','-d','--title','development vacant startup')
                vacant_generation = json.loads(command('terminal','read',vacant_terminal))['output']['generation']
                vacant_window = window.pid
            assert owner(dot) == local
            assert json.loads(command('terminal','read',vacant_terminal))['output']['generation'] == vacant_generation
        finally:
            try:
                if vacant_terminal is not None:
                    command('close',vacant_terminal)
            finally:
                command('quit')
                if local is not None:
                    deadline = time.monotonic() + 30
                    while time.monotonic() < deadline:
                        state = subprocess.run(['ps','-p',str(local['pid']),'-o','lstart='],
                                               text=True,capture_output=True,timeout=3)
                        if state.returncode or state.stdout.strip() != local['birth']:
                            break
                        time.sleep(.15)
                    else:
                        raise TimeoutError('isolated development resident did not quit')
        (report/'development-window.json').write_text(json.dumps({
            'source':gui_info['build']['source'], 'keeper':keeper.pid, 'firstWindow':client_pid,
            'residentBeforeAndAfterWindow':before, 'terminal':terminal, 'generation':original,
            'vacantHomeResident':local, 'vacantWindow':vacant_window,
            'vacantTerminal':vacant_terminal, 'vacantGeneration':vacant_generation,
            'vacantResidentIndependentAndKeptAfterWindow':True,
        },indent=2)+'\n')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('gui',type=Path)
    parser.add_argument('cli',type=Path)
    parser.add_argument('--report',required=True,type=Path)
    args = parser.parse_args()
    check(args.gui.resolve(strict=True),args.cli.resolve(strict=True),args.report.resolve())
