"""Two fresh owned bridges: real pairing and same-source activity snapshots.

No GUI/transport replacement, internal history writes, customer homes or CI.
Only the independent readonly ACP vendor fixture is written between snapshots.
"""
import argparse
import contextlib
import hashlib
import http.client
import json
import os
from pathlib import Path
import queue
import socket
import subprocess
import sys
import threading
import time
import uuid

AGENT = 'rc44-h3h4-owned'
MARK = 'RC44_H3H4_'


def need(condition, code):
    if not condition:
        raise ProbeError(code)


class ProbeError(Exception):
    def __init__(self, code, status=0):
        self.code, self.status = code, status
        super().__init__('isolated history probe refused')


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True, separators=(',', ':')).encode()).hexdigest()


def semantic(text, kind=None, role='agent_message_chunk', ident='message'):
    row = dict(sessionUpdate=role, messageId=ident, content=dict(type='text', text=text))
    if kind:
        row['_meta'] = {'io.khor.message': {'source': 'codex-app-server', 'kind': kind}}
    return row


def fixture(count):
    rows = [semantic(MARK+'RAW '+MARK+'ENCRYPTED '+MARK+'INTERNAL', 'raw_reasoning', 'user_message_chunk', 'user'),
            semantic(MARK+'PUBLIC_SUMMARY', 'reasoning_summary', 'agent_thought_chunk', 'summary'),
            semantic(MARK+'PROGRESS', 'commentary', ident='progress'),
            semantic(MARK+'PARTIAL', 'partial_answer', ident='partial'),
            semantic(MARK+'RAW', 'raw_reasoning', 'agent_thought_chunk', 'raw'),
            semantic(MARK+'ENCRYPTED', 'encrypted_reasoning', 'agent_thought_chunk', 'encrypted'),
            semantic(MARK+'INTERNAL', 'internal', 'agent_thought_chunk', 'internal'),
            semantic(MARK+'GENERIC', role='agent_thought_chunk', ident='generic')]
    for i in range(count):
        rows.append(dict(sessionUpdate='tool_call', toolCallId=f'call-{i:03}', title=f'RC44 tool {i:03}',
                         kind='execute', status='in_progress', rawInput={'synthetic': i},
                         content=[{'type': 'content', 'content': {'type': 'text', 'text': 'RC44 result '+str(i)}}]))
    for i in reversed(range(count)):
        rows.append(dict(sessionUpdate='tool_call_update', toolCallId=f'call-{i:03}',
                         status='failed' if i == count-1 else 'in_progress' if i == count-2 else 'completed'))
    return rows


def appended(count):
    return [dict(sessionUpdate='tool_call_update', toolCallId='call-000', status='failed'),
            dict(sessionUpdate='tool_call_update', toolCallId=f'call-{count-2:03}', status='completed'),
            dict(sessionUpdate='tool_call', toolCallId=f'call-{count:03}', title=f'RC44 tool {count:03}', kind='read', status='in_progress'),
            dict(sessionUpdate='tool_call_update', toolCallId=f'call-{count:03}', status='completed'),
            semantic(MARK+'FINAL', 'final_answer', ident='final')]


def native_fixture(home):
    # Codex rollout discovery deliberately admits UUIDv7 session names only.
    # Synthetic fixture identity, not a mutation of the reader's admission rule.
    native = str(uuid.UUID(int=(int(time.time()*1000) << 80) | (7 << 76) | (uuid.uuid4().int & ((1 << 76)-1))))
    rows = [dict(type='session_meta', payload=dict(id=native, cwd=str(home/'work'), source='cli', originator='codex_cli_rs', cli_version='0.177.4')),
            dict(type='event_msg', payload=dict(type='user_message', message=MARK+'RAW '+MARK+'ENCRYPTED '+MARK+'INTERNAL')),
            dict(type='response_item', payload=dict(type='reasoning', id='summary', summary=[{'type':'summary_text','text':MARK+'PUBLIC_SUMMARY'}], content=[{'type':'text','text':MARK+'RAW'}], encrypted_content=MARK+'ENCRYPTED')),
            dict(type='event_msg', payload=dict(type='agent_message', message=MARK+'PROGRESS', phase='commentary', id='progress')),
            dict(type='event_msg', payload=dict(type='agent_message', message=MARK+'PARTIAL', phase='partial_answer', id='partial')),
            dict(type='response_item', payload=dict(type='function_call', name='read_file', call_id='native-call', arguments='{"path":"synthetic.txt"}')),
            dict(type='response_item', payload=dict(type='function_call_output', call_id='native-call', output='RC44 synthetic native result')),
            dict(type='response_item', payload=dict(type='reasoning', summary=[], content=[{'type':'text','text':MARK+'INTERNAL'}])),
            dict(type='event_msg', payload=dict(type='agent_message', message=MARK+'FINAL', phase='final_answer', id='final'))]
    directory = home/'.codex/sessions/2026/12/15'; directory.mkdir(parents=True)
    (directory/('rollout-2026-12-15T00-00-00-'+native+'.jsonl')).write_text(''.join(json.dumps(dict(row,timestamp='2026-12-15T00:00:00Z'))+'\n' for row in rows))
    return native, digest(rows)


def provider(index):
    spec = json.loads(index.read_text())
    data = Path(spec['file']).resolve(strict=True)
    need(data.is_relative_to(index.resolve().parent), 101)
    def send(value):
        print(json.dumps(dict(jsonrpc='2.0', **value)), flush=True)
    for line in sys.stdin:
        request = json.loads(line)
        key, method, params = request.get('id'), request.get('method'), request.get('params', {})
        if key is None:
            continue
        if method == 'initialize':
            result = dict(protocolVersion=1, agentCapabilities={'sessionCapabilities': {'list': {}}},
                          agentInfo={'name': AGENT, 'version': '1'}, _meta={'sessionRead': {'supported': True}})
        elif method == 'session/list':
            result = {'sessions': [{'sessionId': spec['id'], 'title': 'RC44 independent history wire', 'cwd': spec['cwd']}]}
        elif method == '_session/read' and params.get('sessionId') == spec['id']:
            rows = [json.loads(value) for value in data.read_text().splitlines()]
            cursor = params.get('replayFrom', {})
            at = int(cursor['cursorId'].split(':')[1]) if cursor.get('type') == 'cursor' else 0
            need(0 <= at <= len(rows), 102)
            for row in rows[at:]:
                send({'method': 'session/update', 'params': {'sessionId': spec['id'], 'update': row}})
            result = {'cursorId': '1:'+str(len(rows))}
        else:
            send({'id': key, 'error': {'code': -32601, 'message': 'owned readonly provider refuses execution'}})
            continue
        send({'id': key, 'result': result})


def environment(home, cli, name):
    env = {k: os.environ[k] for k in ('SystemRoot', 'WINDIR', 'COMSPEC') if k in os.environ}
    env.update(HOME=str(home), USERPROFILE=str(home), TMPDIR=str(home), TEMP=str(home), TMP=str(home),
               PATH=os.pathsep.join([str(home/'bin'), '/usr/bin', '/bin']) if os.name != 'nt' else str(home/'bin'),
               KHOR_HOME=str(home), KHOR_VENDOR_HOME=str(home), KHOR_NAME=name,
               KHOR_RUNTIME_DIR=str(home/'runtime'), KHOR_PATH=str(home/'bin'),
               KHOR_INSTALL_SOURCE=str(cli), KHOR_NO_MDNS='1', LANG='en_US.UTF-8')
    return env


@contextlib.contextmanager
def bridge(binary, home, env):
    with socket.socket() as sock:
        sock.bind(('127.0.0.1', 0)); port = sock.getsockname()[1]
    (home/'.khor').mkdir(exist_ok=True)
    # Network configuration only; no history, identity or trust state is seeded.
    (home/'.khor/relays.json').write_text('{"relays":[{"url":"http://127.0.0.1:9"}],"only_mine":true}')
    with (home/'bridge-private.log').open('ab') as log:
        proc = subprocess.Popen([str(binary)], cwd=home, env=dict(env, BRIDGE_PORT=str(port)),
                                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=log)
        ready = queue.Queue()
        threading.Thread(target=lambda: ready.put(proc.stdout.readline()), daemon=True).start()
        try:
            line = ready.get(timeout=60)
            need(line.decode().strip() == f'bridge listening on 127.0.0.1:{port}', 110)
            def api(command, **params):
                need(proc.poll() is None, 111)
                connection = http.client.HTTPConnection('127.0.0.1', port, timeout=45)
                try:
                    connection.request('POST', '/'+command, json.dumps(params).encode(), {'Content-Type': 'application/json'})
                    response = connection.getresponse(); raw = response.read()
                    if response.status != 200:
                        (home/'last-failure-private.json').write_text(json.dumps({'command': command, 'body': raw.decode(errors='replace')}))
                        raise ProbeError(112, response.status)
                    return json.loads(raw)
                finally:
                    connection.close()
            devices = api('devices')  # Never retry a business failure on startup.
            own = [row for row in devices if row['me']]
            need(len(own) == 1 and own[0]['name'] == env['KHOR_NAME'], 113)
            yield api, own[0]['id']
        finally:
            if proc.poll() is None:
                proc.terminate()
                try: proc.wait(8)
                except subprocess.TimeoutExpired: proc.kill(); proc.wait()


def read(api, ident, binding, operation, **params):
    key = api('history_begin', id=ident, binding=binding)
    return api(operation, id=ident, binding=binding, requestKey=key, **params)


def page(api, ident, binding, cursor=None):
    for _ in range(60):
        result = read(api, ident, binding, 'history_page', cursor=cursor, newer=False, toolSummaries=True)
        if not result.get('indexing'):
            return result
        time.sleep(.1)
    raise ProbeError(120)


def payload(entry):
    frame = entry['frame']
    if frame.get('kind') != 'note': return None
    body = frame.get('update', {})
    return body.get('update', body)


def snapshot(api, ident, binding):
    tail = page(api, ident, binding)
    positions = [{k: entry['record'][k] for k in ('start', 'end', 'item')} for entry in tail['entries']
                 if entry.get('record') and payload(entry) and payload(entry).get('sessionUpdate') in ('tool_call', 'tool_call_update')]
    need(bool(positions), 121)
    return {'cursor': tail['newer'], 'positions': positions[:128], 'tail': tail}


def activity(api, ident, binding, snap, query):
    for _ in range(60):
        answer = read(api, ident, binding, 'history_activity', cursor=snap['cursor'], query=query)
        state = answer['read']['state']
        if state != 'building':
            need(state == 'ready', 122)
            return answer
        time.sleep(.1)
    raise ProbeError(123)


def directory(api, ident, binding, snap, count, phase):
    located = activity(api, ident, binding, snap, {'kind': 'locate', 'positions': snap['positions']})
    need(bool(located['tools']), 124)
    group = located['tools'][0]['summary']['group']
    need(group['count'] == count and group['latest']['id'] == f'call-{count-1:03}', 125)
    expected_last = 'completed' if phase == 'appended' else 'failed'
    need(group['latest']['status'] == expected_last, 126)
    rows, pages, after = [], 0, None
    while True:
        answer = activity(api, ident, binding, snap, dict(kind='tools', group=group['position'], contiguous=False, backwards=False, after=after))
        batch = [tool['summary'] for tool in answer['tools']]; pages += 1
        need(len(batch) <= 128 and pages < 12, 127)
        rows.extend(batch)
        if not answer['read']['more']: break
        need(bool(batch), 128); after = batch[-1]['position']
    need([row['id'] for row in rows] == [f'call-{i:03}' for i in range(count)], 129)
    need(len(rows) == count and pages >= 3, 130)
    for i, row in enumerate(rows):
        status = ('failed' if i in (0,count-2) else 'completed') if phase == 'appended' else ('failed' if i == count-1 else 'in_progress' if i == count-2 else 'completed')
        need(row['status'] == status and row['group']['count'] == count and row['group']['latest']['id'] == f'call-{count-1:03}', 131)
    # Exercise the inverse directory cursor too, not just one convenient edge.
    backward, after, inverse_pages = [], None, 0
    while True:
        answer = activity(api, ident, binding, snap, dict(kind='tools', group=group['position'], contiguous=False, backwards=True, after=after))
        batch = [tool['summary'] for tool in answer['tools']]; inverse_pages += 1
        need(len(batch) <= 128, 134)
        backward = batch + backward
        if not answer['read']['more']: break
        need(bool(batch) and inverse_pages < 12, 132); after = batch[0]['position']
    need(rows == backward, 133)
    return rows, {'tools': count, 'forwardPages': pages, 'backwardPages': inverse_pages, 'latestOrdinal': count-1, 'digest': digest(rows)}


def messages(api, ident, binding):
    pages, cursor, entries, seen = 0, None, [], set()
    while True:
        result = page(api, ident, binding, cursor); pages += 1
        entries = result['entries'] + entries
        if result['older'] is None: break
        need(result['older'] not in seen and pages < 32, 140)
        seen.add(result['older']); cursor = result['older']
    return [body for entry in entries if (body := payload(entry)) and body.get('sessionUpdate') != 'tool_call_update']


def check(args):
    need(all(path.is_absolute() for path in (args.root, args.cli, args.bridge, args.python)), 149)
    root = args.root.resolve(); need(root.is_absolute() and not root.exists(), 150); root.mkdir(mode=0o700, parents=True)
    cli, binary, python = (path.resolve(strict=True) for path in (args.cli, args.bridge, args.python))
    report = {'schema': 1, 'passed': False, 'phase': 0, 'tools': args.tools,
              'cliSha256': hashlib.sha256(cli.read_bytes()).hexdigest(), 'bridgeSha256': hashlib.sha256(binary.read_bytes()).hexdigest(), 'checks': []}
    def save(): (root/'report.json').write_text(json.dumps(report, indent=2))
    try:
        need(260 <= args.tools <= 512, 151)
        source, viewer = root/'a', root/'b'
        for home in (source, viewer): home.mkdir(mode=0o700); (home/'bin').mkdir(); (home/'work').mkdir()
        env_a, env_b = environment(source, cli, 'rc44-h3-source'), environment(viewer, cli, 'rc44-h3-viewer')
        spec = {'id': str(uuid.uuid4()), 'file': str(source/'fixture.jsonl'), 'cwd': str(source/'work')}
        index = source/'fixture-index.json'; index.write_text(json.dumps(spec))
        original = fixture(args.tools); report['fixtureDigest'] = digest(original)
        native = native_fixture(source) if args.native_codex else None
        Path(spec['file']).write_text(''.join(json.dumps(row)+'\n' for row in original))
        report['phase'] = 1; save()
        registered = subprocess.run([str(cli), 'agents', 'add', AGENT, '--', str(python), '-I', '-B', str(Path(__file__).resolve()), '--provider', str(index)],
                                    cwd=source/'work', env=env_a, capture_output=True, timeout=30)
        need(registered.returncode == 0, 152)
        with bridge(binary, source, env_a) as (local, home_a), bridge(binary, viewer, env_b) as (remote, home_b):
            need(home_a != home_b, 153); report['phase'] = 2; save()
            remote('pair', ticket=local('invite')['token'])
            for api in (local, remote):
                outcomes = api('sync_now'); need(bool(outcomes) and all(row['ok'] for row in outcomes), 154)
                need(len(api('devices')) == 2, 155)
            report['phase'] = 3; save()
            catalog = local('session_import', home=home_a, action={'kind': 'refresh', 'agent': AGENT})
            need(any(row['native_id'] == spec['id'] for row in catalog['value']['rows']), 156)
            report['phase'] = 31; save()
            preview = local('session_import', home=home_a, action={'kind': 'preview', 'agent': AGENT, 'native_id': spec['id']})
            report['phase'] = 32; save()
            ident, locator = preview['id'], preview['locator']
            bindings = [api('session_content', id=ident, locator=locator) for api in (local, remote)]
            need(all(row['kind'] == 'available' for row in bindings), 157)
            binding_a, binding_b = (row['binding'] for row in bindings)
            old = snapshot(local, ident, binding_a)
            wire = {'fixtureDigest': report['fixtureDigest'], 'initial': {'local': messages(local, ident, binding_a), 'remote': messages(remote, ident, binding_b)}}
            (root/'projection-input.json').write_text(json.dumps(wire))
            def compare(phase, snap, count, oracle):
                check = {'phase': phase}; values = []
                for side, api, binding in [('local',local,binding_a),('remote',remote,binding_b)]:
                    try:
                        rows, facts = directory(api,ident,binding,snap,count,oracle);check[side]=facts;values.append(rows)
                    except ProbeError as error:
                        check[side]={'failed':True,'code':error.code,'httpStatus':error.status};values.append(None)
                    save()
                check['matched']=None not in values and values[0]==values[1];report['checks'].append(check);save()
            compare('initial',old,args.tools,'initial')
            report['phase'] = 4; save()
            with Path(spec['file']).open('a') as output:
                for row in appended(args.tools): output.write(json.dumps(row)+'\n')
            local('session_import', home=home_a, action={'kind': 'preview', 'agent': AGENT, 'native_id': spec['id']})
            fresh = snapshot(local, ident, binding_a)
            for phase, snap, count in [('old-after-append', old, args.tools), ('appended', fresh, args.tools+1)]:
                oracle = 'initial' if phase != 'appended' else 'appended'
                compare(phase,snap,count,oracle)
            report['phase'] = 5; save()
            wire['appended'] = {'local': messages(local, ident, binding_a), 'remote': messages(remote, ident, binding_b)}
            (root/'projection-input.json').write_text(json.dumps(wire))
            if native:
                catalog=local('session_import',home=home_a,action={'kind':'refresh','agent':'codex-acp'})
                (source/'native-catalog-private.json').write_text(json.dumps(catalog))
                need(any(row['native_id']==native[0] for row in catalog['value']['rows']),161)
                row=local('session_import',home=home_a,action={'kind':'preview','agent':'codex-acp','native_id':native[0]})
                native_bindings=[api('session_content',id=row['id'],locator=row['locator']) for api in (local,remote)]
                need(all(value['kind']=='available' for value in native_bindings),162)
                wire['nativeFixtureDigest']=native[1]
                wire['native']={side:messages(api,row['id'],binding['binding']) for side,api,binding in zip(['local','remote'],[local,remote],native_bindings)}
            (root/'projection-input.json').write_text(json.dumps(wire))  # Only this independent synthetic fixture.
            report.update(passed=all(row['matched'] for row in report['checks']), phase=6, scope='paired real bridge/QUIC activity and classified replay; GUI and built-in Codex realtime are separate')
            need(report['passed'],160)
    except Exception as error:
        report['failure'] = {'code': error.code if isinstance(error, ProbeError) else 199, 'httpStatus': getattr(error, 'status', 0)}
        raise
    finally:
        save()


if __name__ == '__main__':
    if len(sys.argv) == 3 and sys.argv[1] == '--provider':
        provider(Path(sys.argv[2]).resolve(strict=True))
    else:
        parser = argparse.ArgumentParser(description=__doc__)
        for name in ('root', 'cli', 'bridge', 'python'): parser.add_argument('--'+name, type=Path, required=True)
        parser.add_argument('--tools', type=int, default=260)
        parser.add_argument('--native-codex', action='store_true')
        options = parser.parse_args()
        try: check(options)
        except Exception: print('FAIL isolated history wire probe; inspect fixed report code', file=sys.stderr); sys.exit(1)
