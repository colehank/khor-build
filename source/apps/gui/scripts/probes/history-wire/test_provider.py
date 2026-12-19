"""Lightweight stdio fixture check; no Khor binary or product build required."""
import importlib.util
import json
from pathlib import Path
import queue
import subprocess
import sys
import tempfile
import threading
import uuid


def main():
    target = Path(__file__).with_name('probe.py').resolve()
    spec = importlib.util.spec_from_file_location('history_wire_probe', target)
    probe = importlib.util.module_from_spec(spec); spec.loader.exec_module(probe)
    base = Path(sys.argv[1]); assert base.is_absolute() and base.is_dir()
    with tempfile.TemporaryDirectory(prefix='owned-history-provider-', dir=base) as directory:
        root = Path(directory); data = root/'fixture.jsonl'; index = root/'index.json'
        updates = probe.fixture(260)
        data.write_text(''.join(json.dumps(row)+'\n' for row in updates))
        index.write_text(json.dumps({'id':'owned-session','cwd':str(root),'file':str(data)}))
        proc = subprocess.Popen([sys.executable,'-I','-B',str(target),'--provider',str(index)],
                                stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
        lines=queue.Queue()
        def receive():
            for line in proc.stdout: lines.put(line)
            lines.put('')
        threading.Thread(target=receive,daemon=True).start()
        def call(ident, method, params=None):
            proc.stdin.write(json.dumps({'jsonrpc':'2.0','id':ident,'method':method,'params':params or {}})+'\n'); proc.stdin.flush()
            notes=[]
            while True:
                line=lines.get(timeout=5); assert line, 'owned provider exited before reply'
                row=json.loads(line)
                if row.get('id')==ident: return row, notes
                assert row.get('method')=='session/update'; notes.append(row['params']['update'])
        try:
            result, notes=call(1,'initialize'); assert not notes and result['result']['_meta']['sessionRead']['supported']
            result,_=call(2,'session/list'); assert result['result']['sessions'][0]['sessionId']=='owned-session'
            result, notes=call(3,'_session/read',{'sessionId':'owned-session'})
            assert notes==updates
            cursor=result['result']['cursorId']
            extra=probe.appended(260)
            with data.open('a') as output:
                for row in extra: output.write(json.dumps(row)+'\n')
            result, notes=call(4,'_session/read',{'sessionId':'owned-session','replayFrom':{'type':'cursor','cursorId':cursor}})
            assert notes==extra and result['result']['cursorId']!=cursor
            for ident, method in enumerate(['session/new','session/load','session/prompt','session/fork'],5):
                result,notes=call(ident,method); assert result['error']['code']==-32601 and not notes
            # This assertion catches an inadmissible native seed before a real run.
            native,_=probe.native_fixture(root); assert uuid.UUID(native).version==7
        finally:
            proc.stdin.close()
            try: proc.wait(5)
            except subprocess.TimeoutExpired: proc.kill(); proc.wait(); raise
        assert proc.returncode==0
    print('PASS owned readonly provider: full replay, exact append cursor, execution refused, native UUIDv7')


if __name__=='__main__': main()
