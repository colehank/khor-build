"""Verify the actual Tauri host loads the managed App and can invoke its real backend."""
from http.server import ThreadingHTTPServer
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading
import time
from urllib.parse import parse_qs, urlsplit
from urllib.error import URLError
from urllib.request import urlopen

from .config import load
from .environment import native_environment
from .server import Handler, Lab
from .artifacts import write_json


def probe(app, frontend, root, port, output):
    ready = threading.Event()
    maturity = os.environ.get("KHOR_LAB_MATURITY_PROBE") == "1"
    receipt = {}
    private_home = None
    client = json.loads((frontend / 'lab-manifest.json').read_text())
    try:
        with urlopen(f'http://127.0.0.1:{port}/lab/status', timeout=2) as response:
            manager = json.load(response)
    except URLError:
        manager = None
    if manager is not None:
        if manager.get('mode') != 'full' or manager.get('source', {}).get('tree') != client['tree']:
            raise ValueError('Another App or source owns the configured native Lab port')
        # The local manager already serves this exact UI and owns final native launch.
        result = {'managed_frontend': True, 'real_backend': False, 'tree': client['tree'], 'snapshot_commit': client['snapshot_commit']}
        write_json(output / 'native-probe.json', result)
        return result
    class ProbeHandler(Handler):
        def do_GET(self):
            url = urlsplit(self.path)
            if maturity and url.path == '/lab/native-fence':
                import fcntl
                # Only this disposable host's path; never accepts a request path.
                gate = (private_home / 'store/.khor/trust-mutation/gate').open('r+b')
                end = time.monotonic() + 2
                while True:
                    try:
                        fcntl.flock(gate, fcntl.LOCK_EX | fcntl.LOCK_NB)
                        break
                    except BlockingIOError:
                        if time.monotonic() >= end:
                            gate.close()
                            return self.respond(409, False)
                        time.sleep(.005)
                def release():
                    time.sleep(.35)
                    gate.close()
                threading.Thread(target=release, daemon=True).start()
                return self.respond(200, True)
            if url.path == '/lab/native-probe':
                query = parse_qs(url.query)
                if all(query.get(key) == ['1'] for key in ('native', 'backend', 'rendered')):
                    ready.set()
                return self.respond(200, True)
            return super().do_GET()

        def do_POST(self):
            if maturity and urlsplit(self.path).path == '/lab/native-maturity':
                size = int(self.headers.get('Content-Length', 0))
                if not 0 < size <= 65536:
                    return self.respond(400, False)
                receipt.update(json.loads(self.rfile.read(size)))
                ready.set()
                return self.respond(200, True)
            return super().do_POST()

        def respond(self, code, data, content_type='application/json'):
            if content_type.startswith('text/html'):
                script = b'''<script>
                let sent = false;
                const check = async () => {
                  if (sent || !document.querySelector('[data-list]') || !window.__TAURI_INTERNALS__) return;
                  sent = true;
                  try {
                    const devices = await window.__TAURI_INTERNALS__.invoke('devices');
                    if (Array.isArray(devices) && devices.some(d => d.me)) fetch('/lab/native-probe?native=1&backend=1&rendered=1');
                  } catch (error) { console.error('Native probe failed', error); }
                };
                new MutationObserver(check).observe(document.documentElement, {subtree:true,childList:true});
                check();
                </script>'''
                if maturity:
                    script = b'<script>' + (root / 'scripts/khor_lab/maturity-probe.js').read_bytes() + b"""
                    let started = false;
                    const run = () => {
                      if (started || !document.querySelector('[data-list]') || !window.__TAURI_INTERNALS__) return;
                      started = true;
                      maturityProbe().then(result => fetch('/lab/native-maturity', {method:'POST',body:JSON.stringify({passed:true,...result})}))
                        .catch(error => fetch('/lab/native-maturity', {method:'POST',body:JSON.stringify({passed:false,error:String(error),stack:String(error?.stack||''),stage:window.nativeMaturityStage,
                          seats:[...document.querySelectorAll('[data-landing]')].map(node=>({key:node.dataset.landing,inert:!!node.closest('[inert]'),hidden:!!node.closest('[aria-hidden="true"]'),rects:node.getClientRects().length,role:node.closest('[role="tab"]')?.outerHTML.slice(0,700)})),
                          native:!!window.__TAURI_INTERNALS__,rootLists:document.querySelectorAll('[data-list]').length})}));
                    };
                    new MutationObserver(run).observe(document.documentElement,{subtree:true,childList:true});run();
                    </script>"""
                if maturity and os.environ.get('KHOR_LAB_OPTICS_PROBE') == '1':
                    script = script.replace(b'maturityProbe().then', b'maturityProbe({profile:true}).then')
                data += script
            super().respond(code, data, content_type)

    with tempfile.TemporaryDirectory(prefix='khor-native-probe-') as temporary:
        home = Path(temporary)
        private_home = home
        bundle = home / 'versions/probe'
        bundle.mkdir(parents=True)
        for name in ('index.html', 'lab-manifest.json'):
            shutil.copyfile(frontend / name, bundle / name)
        shutil.copytree(frontend / 'assets', bundle / 'assets')
        lab = Lab(load(root, {'mode': 'full', 'builder': 'local', 'scene': 'live', 'port': port}), home)
        lab.value.update(version='probe', available=True, source=client)
        server = ThreadingHTTPServer(('127.0.0.1', port), ProbeHandler)
        server.lab = lab
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        environment = native_environment(home, 'Khor native probe')
        with (output / 'native-probe.log').open('wb') as log:
            process = subprocess.Popen([str(app / 'Contents/MacOS/KhorDeveloperLab')], env=environment, cwd=environment['HOME'], stdout=log, stderr=log)
            try:
                if not ready.wait(timeout=90 if maturity else 40):
                    raise ValueError('Native host did not load the managed App and invoke its real backend; inspect native-probe.log')
            finally:
                process.terminate()
                try:
                    process.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
                server.shutdown()
                server.server_close()
        if maturity:
            write_json(output / 'native-maturity.json', receipt)
            if receipt.get('passed') is not True:
                raise ValueError('Native maturity probe failed: ' + str(receipt))
        result = {'managed_frontend': True, 'real_backend': True, 'tree': client['tree'], 'snapshot_commit': client['snapshot_commit']}
        write_json(output / 'native-probe.json', result)
        return result
