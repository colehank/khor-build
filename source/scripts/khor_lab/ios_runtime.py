"""Observe the installed application's real resumable node in a dedicated simulator."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time

from khor_lab.artifacts import write_json


def build_query(report):
    log = report / 'runtime-query-cargo.jsonl'
    command = ['cargo', 'build', '--locked', '-j1', '-p', 'khor-node', '--example',
               'simulator_resident', '--message-format=json']
    with log.open('w') as output:
        subprocess.run(command, stdout=output, check=True, timeout=7200)
    rows = [json.loads(line) for line in log.read_text().splitlines()]
    example, = [Path(row['executable']) for row in rows
                if row.get('reason') == 'compiler-artifact' and row.get('executable')
                and row['target']['name'] == 'simulator_resident' and row['target']['kind'] == ['example']]
    with example.open('rb') as file:
        digest = hashlib.file_digest(file, 'sha256').hexdigest()
    write_json(report / 'runtime-query.json', {'command': command, 'sha256': digest})
    return example


def wait_for(description, check, seconds=45):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        result = check()
        if result is not None:
            return result
        time.sleep(.2)
    raise TimeoutError(description)


def simulator_runtime(udid, identifier, query, report):
    if not identifier.startswith('io.github.colehank.khor.developer-lab.'):
        raise ValueError(f'Expected an isolated developer application, got {identifier}')
    environment = dict(os.environ, SIMCTL_CHILD_KHOR_BIND_IP='127.0.0.1', SIMCTL_CHILD_KHOR_NO_MDNS='1')

    def sim(*args):
        return subprocess.check_output(['xcrun', 'simctl', *args], env=environment, text=True, timeout=45).strip()

    data = Path(sim('get_app_container', udid, identifier, 'data')).resolve()
    if udid.lower() not in [part.lower() for part in data.parts]:
        raise ValueError('Simulator data container does not belong to the requested device')
    store = data / 'Library/Application Support'
    dot = store / '.khor'
    endpoint = dot / 'endpoint.json'
    journal = dot / 'journal/here.jsonl'
    events = report / 'runtime-events.jsonl'
    # Only the disposable simulator's own endpoint is supplied to this client.
    query_home = report / 'query-home'
    query_runtime = query_home / 'runtime'
    query_runtime.mkdir(mode=0o700, parents=True, exist_ok=True)
    query_env = dict(os.environ, HOME=str(query_home), KHOR_RUNTIME_DIR=str(query_runtime))
    query_env.pop('KHOR_HOME', None)

    def record(event, **fields):
        with events.open('a', encoding='utf-8') as output:
            output.write(json.dumps(dict(event=event, elapsed=time.monotonic()-start, **fields))+'\n')

    def process(pid):
        result = subprocess.run(['ps', '-p', str(pid), '-o', 'lstart='], capture_output=True, text=True, timeout=5)
        return result.stdout.strip() if result.returncode == 0 else ''

    def launch():
        answer = sim('launch', udid, identifier)
        app, sep, value = answer.rpartition(':')
        if not sep or app.strip() != identifier:
            raise ValueError(f'Unexpected simctl launch result: {answer}')
        pid = int(value)
        born = process(pid)
        if pid <= 1 or not born:
            raise RuntimeError('simctl did not return a live application process')
        return pid, born

    def snapshot(stage, app):
        def ready():
            try:
                owner = json.loads(endpoint.read_text())
            except (FileNotFoundError, json.JSONDecodeError):
                return None
            if owner.get('pid') != app[0] or not owner.get('ipc_port'):
                return None
            if owner.get('web') is not None or owner.get('doctor_hosts') is not False:
                raise AssertionError('The foreground phone node advertised Web or session hosting')
            if not owner.get('id') or process(app[0]) != app[1]:
                raise AssertionError('The app process did not retain its published node')
            # The query uses the published endpoint and has no standalone fallback.
            try:
                result = subprocess.run([str(query), str(store)], env=query_env, capture_output=True,
                                        text=True, timeout=12)
            except subprocess.TimeoutExpired:
                return None
            if result.returncode:
                return None
            view = json.loads(result.stdout)
            if not isinstance(view.get('home_connected'), bool):
                raise ValueError('Unexpected connections response')
            return dict(pid=app[0], birth=app[1], identity=owner['id'],
                        web=owner.get('web'), hosts=owner['doctor_hosts'], home_connected=view['home_connected'], peers=len(view['peers']))
        value = wait_for(stage+' resident did not answer', ready)
        record(stage, **value)
        return value

    def cursor():
        return journal.stat().st_size if journal.exists() else 0

    def observed(offset, event):
        def read():
            if not journal.exists():
                return None
            with journal.open('rb') as stream:
                stream.seek(offset)
                for line in stream:
                    if not line.endswith(b'\n'):
                        break
                    value = json.loads(line)
                    if value.get('e') == event:
                        return value
            return None
        value = wait_for('node journal did not record '+event, read, 90)
        record('node-'+event, journal=value)

    start = time.monotonic()
    # The normal Lab deployment has already launched this fixture. Set its
    # relay list while it is stopped, before measuring either fresh launch.
    deployed = launch()
    sim('terminate', udid, identifier)
    wait_for('deployed app did not terminate', lambda: True if process(deployed[0]) != deployed[1] else None)
    dot.mkdir(parents=True, exist_ok=True)
    relay = dot / 'relays.json'
    relay.write_text(json.dumps({'relays': [{'url':'http://127.0.0.1:9'}], 'only_mine':True}), encoding='utf-8')
    app = launch()
    first = snapshot('first-launch', app)
    offset = cursor()
    sim('launch', udid, 'com.apple.Preferences')
    observed(offset, 'rest')
    if process(app[0]) != app[1]:
        raise AssertionError('The simulator removed the backgrounded app')
    offset = cursor()
    if launch() != app:
        raise AssertionError('Bringing the app forward launched a replacement process')
    observed(offset, 'front')
    resumed = snapshot('foreground-again', app)
    if resumed['identity'] != first['identity']:
        raise AssertionError('Foregrounding changed the node identity')
    sim('terminate', udid, identifier)
    wait_for('first measured app did not terminate', lambda: True if process(app[0]) != app[1] else None)
    new_app = launch()
    restarted = snapshot('relaunched', new_app)
    if new_app == app or restarted['identity'] != first['identity']:
        raise AssertionError('Relaunch must serve the original identity from a new process')
    return {'resident_lifecycle_verified': True, 'initial_pid': app[0], 'relaunched_pid': new_app[0]}
