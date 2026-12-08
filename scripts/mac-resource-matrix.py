"""Run three matched installed-package resource comparisons on one disposable Mac."""
import ast
import base64
from contextlib import nullcontext
import datetime
import hashlib
import http.client
import importlib.util
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import signal
import socket
import stat
import subprocess
import sys
import time
import threading
import urllib.request
import urllib.error
import urllib.parse
import uuid
import zipfile


def digest(path):
    h = hashlib.sha256()
    with Path(path).open('rb') as stream:
        for block in iter(lambda: stream.read(1024**2), b''):
            h.update(block)
    return h.hexdigest()


def save(path, value):
    with Path(path).open('x') as stream:
        json.dump(value, stream, indent=2)
        stream.write('\n')


def tree(root):
    out = {}
    for path in sorted(Path(root).rglob('*')):
        mode = path.lstat().st_mode
        name = str(path.relative_to(root))
        if path.is_symlink():
            out[name] = dict(kind='symlink', target=os.readlink(path))
        elif path.is_file():
            out[name] = dict(kind='file', mode=stat.S_IMODE(mode), bytes=path.stat().st_size, sha256=digest(path))
        else:
            assert path.is_dir(), name
            out[name] = dict(kind='directory', mode=stat.S_IMODE(mode))
    return out


def private(path):
    Path(path).mkdir(mode=0o700, parents=True, exist_ok=False)
    assert not Path(path).is_symlink() and stat.S_IMODE(Path(path).stat().st_mode) == 0o700
    return Path(path)


def wait(check, seconds, description, sampler=None):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if sampler:
            sampler.check()
        try:
            result = check()
        except (FileNotFoundError, json.JSONDecodeError):
            result = None
        if result:
            return result
        time.sleep(.15)
    raise TimeoutError(description)


class Commands:
    def __init__(self, report, environment):
        self.report, self.environment, self.count, self.rows = report, environment, 0, []

    def run(self, name, args, env=None, timeout=120, sampler=None, expected=0, cwd=None):
        self.count += 1
        label = '%04d-%s' % (self.count, name)
        started = time.monotonic()
        measurement_child = None
        # Publish a measurement child's PID/birth before any sampler census
        # can classify it as an owned product process.
        with sampler.lock if sampler is not None else nullcontext():
            child = subprocess.Popen(list(map(str, args)), env=env or self.environment, cwd=cwd,
                                     stdout=subprocess.PIPE, stderr=subprocess.PIPE)
            if sampler:
                measurement_child = sampler.control(child.pid)
        try:
            stdout, stderr = child.communicate(timeout=timeout)
        except subprocess.TimeoutExpired:
            child.terminate()
            try:
                stdout, stderr = child.communicate(timeout=10)
            except subprocess.TimeoutExpired:
                child.kill()
                stdout, stderr = child.communicate(timeout=5)
            (self.report / (label + '.stdout.log')).write_bytes(stdout)
            (self.report / (label + '.stderr.log')).write_bytes(stderr)
            raise TimeoutError(name)
        (self.report / (label + '.stdout.log')).write_bytes(stdout)
        (self.report / (label + '.stderr.log')).write_bytes(stderr)
        self.rows.append(dict(label=label, argv=list(map(str, args)), exit=child.returncode,
                              measurementChild=measurement_child,
                              elapsedSeconds=time.monotonic()-started,
                              stdoutSHA256=hashlib.sha256(stdout).hexdigest(), stderrSHA256=hashlib.sha256(stderr).hexdigest()))
        assert child.returncode == expected, (label, child.returncode)
        return stdout.decode()


class Installer:
    application = Path('/Applications/Khor.app')
    cli = Path('/usr/local/bin/khor')
    identifier = 'io.github.colehank.khor.installer'

    def __init__(self, commands, product, root, report, versions):
        self.commands, self.root, self.report, self.versions = commands, root, report, versions
        self.installed = None
        assert not self.application.exists() and not self.cli.exists() and not self.cli.is_symlink(), 'Use a fresh official runner'
        sys.path.insert(0, str(product / 'scripts'))
        import mac_installer
        self.expected = {}
        for name, version in versions.items():
            assert version['package'].stat().st_size == version['info']['packageBytes']
            assert digest(version['package']) == version['info']['packageSHA256']
            extracted = mac_installer.extract(version['package'], root / ('expanded-' + name))
            self.expected[name] = tree(extracted)
            save(report / (name + '-expected-payload.json'), self.expected[name])

    def install(self, name):
        assert self.installed is None and not self.application.exists()
        version = self.versions[name]
        self.commands.run('install-' + name, ['sudo', '/usr/sbin/installer', '-pkg', version['package'], '-target', '/'], timeout=600)
        self.installed = name
        assert self.cli.is_symlink() and self.cli.resolve().is_relative_to(self.application)
        assert tree(self.application) == self.expected[name], 'Installed payload differs from original package'
        info = plistlib.loads((self.application / 'Contents/Info.plist').read_bytes())
        assert info['CFBundleIdentifier'] == 'io.github.colehank.khor'
        gui = self.application / 'Contents/MacOS' / info['CFBundleExecutable']
        metadata = {}
        for component, path in [('cli', self.cli.resolve()), ('gui', gui),
                                ('host', self.application / 'Contents/MacOS/khor-session-host'),
                                ('node', self.application / 'Contents/MacOS/khor-server')]:
            if not path.exists():
                # rc.35 runs the session-host entry from its CLI or desktop
                # executable; the actual runtime image is verified below.
                assert name == 'baseline' and component in ('host', 'node')
                continue
            runtime = None
            if component in ('host', 'node'):
                # Dedicated session hosts report the runtime contract, not
                # _release_info. Use the installation verifier's original
                # role/platform/contract checks and retain the 30s ceiling.
                raw = self.commands.run('runtime-' + name + '-' + component, [path, '_runtime_info'], timeout=30)
                assert len(raw.encode()) <= 16 * 1024
                runtime = json.loads(raw)
                release = runtime['release']
                owner = metadata['cli']['metadata']
                expected_role = 'session-host' if component == 'host' else 'node-server'
                assert release['schema'] == 1 and release['role'] == expected_role
                assert 0 < len(release['version']) <= 64
                assert release['platform'] == owner['platform']['os'] + '-' + owner['platform']['arch']
                assert release['contract'] == owner['contract']
                assert Path(runtime['executable']).resolve() == path.resolve()
            if component == 'host':
                row = runtime
            else:
                row = json.loads(self.commands.run('identity-' + name + '-' + component, [path, '_release_info'], timeout=30))
                assert row['build']['source'] == version['info'].get('binarySource', version['info'].get('source'))
                if component == 'node':
                    assert row['build'] == metadata['cli']['metadata']['build']
            metadata[component] = dict(metadata=row, path=str(path), bytes=path.stat().st_size, sha256=digest(path))
            if runtime is not None:
                metadata[component]['runtimeContract'] = runtime
                metadata[component]['sourceBoundByExactOriginalInstalledPackageMember'] = True
        assert metadata['cli']['metadata']['component'] == 'cli'
        assert metadata['gui']['metadata']['component'] == 'desktop-app'
        if name == 'candidate':
            assert set(metadata) == {'cli', 'gui', 'host', 'node'}
        else:
            assert set(metadata) == {'cli', 'gui'}
        save(self.report / (name + '-installation-%s.json' % self.commands.count),
             dict(packageSHA256=version['info']['packageSHA256'], actualPayloadEqualsExpandedOriginal=True, components=metadata))
        return gui, metadata

    def remove(self):
        if self.installed is None:
            return
        assert self.application == Path('/Applications/Khor.app') and not self.application.is_symlink()
        assert self.cli.is_symlink() and self.cli.resolve().is_relative_to(self.application)
        self.commands.run('remove-owned-cli', ['sudo', '/bin/rm', self.cli])
        self.commands.run('remove-owned-app', ['sudo', '/bin/rm', '-rf', self.application])
        self.commands.run('forget-owned-package', ['sudo', '/usr/sbin/pkgutil', '--forget', self.identifier])
        self.installed = None


QUIT_SOURCE = r'''
import AppKit
import Darwin
guard CommandLine.arguments.count == 2, let pid = Int32(CommandLine.arguments[1]),
      let app = NSRunningApplication(processIdentifier: pid) else { exit(1) }
let deadline = Date().addingTimeInterval(15)
while !app.isFinishedLaunching && !app.isTerminated && Date() < deadline {
    RunLoop.current.run(until: Date().addingTimeInterval(0.1))
}
guard app.isFinishedLaunching && !app.isTerminated && app.terminate() else { exit(1) }
'''


def sdk_tools(package, root, report, commands):
    original = (package / 'mac-resource-probe.py').read_text()
    values = [n.value.value for n in ast.parse(original).body if isinstance(n, ast.Assign)
              and any(isinstance(t, ast.Name) and t.id == 'abi_source' for t in n.targets)]
    abi, = values
    c = root / 'sdk-abi.c'
    c.write_text(abi)
    shutil.copy2(c, report / c.name)
    commands.run('compile-sdk-abi', ['xcrun', 'clang', '-Wall', '-Werror', str(c), '-o', str(root / 'sdk-abi')])
    result = json.loads(commands.run('actual-sdk-abi', [root / 'sdk-abi']))
    assert result == dict(size=296, footprint=72, started=80, lifetime_peak=240)
    save(report / 'actual-sdk-abi.json', result)
    source = root / 'quit-app.swift'
    source.write_text(QUIT_SOURCE)
    shutil.copy2(source, report / source.name)
    quit_app = root / 'quit-app'
    commands.run('compile-quit-helper', ['xcrun', 'swiftc', str(source), '-o', str(quit_app)])
    return quit_app


class Fixture:
    def __init__(self, label, version, seed, root, workspace, report, commands, sampler_module, protocol, gui, metadata, quit_app):
        self.label, self.version, self.workspace = label, version, workspace
        self.report, self.commands, self.protocol, self.gui, self.metadata = report, commands, protocol, gui, metadata
        self.native, self.same, self.quit_helper = sampler_module.native, sampler_module.same, quit_app
        self.home = private(root / label)
        self.store = self.home / 'store'
        shutil.copytree(seed, self.store)
        assert tree(self.store) == tree(seed)
        self.dot = self.store / '.khor'
        self.runtime = private(self.home / 'runtime')
        self.tmp = private(self.home / 'tmp')
        with socket.socket() as listener:
            listener.bind(('127.0.0.1', 0))
            self.port = listener.getsockname()[1]
        self.environment = dict(commands.environment, HOME=str(self.home), KHOR_HOME=str(self.store),
            KHOR_RUNTIME_DIR=str(self.runtime), XDG_RUNTIME_DIR=str(self.runtime), TMPDIR=str(self.tmp),
            KHOR_WEB_MODE='loopback', KHOR_WEB_PORT=str(self.port), KHOR_SHELL='/bin/sh',
            KHOR_BIND_IP='127.0.0.1', KHOR_NO_MDNS='1', LANG='en_US.UTF-8')
        for name in ('ENV', 'BASH_ENV', 'ZDOTDIR', 'RUST_MIN_STACK', 'TOKIO_WORKER_THREADS', 'MALLOC_CONF', 'MALLOC_ARENA_MAX'):
            self.environment.pop(name, None)
        roots = [Installer.application, self.runtime]
        roots.extend(self.runtime.with_name(self.runtime.name + suffix)
                     for suffix in ('-node-servers', '-session-hosts', '-sessions'))
        self.sampler = sampler_module.Sampler(report / (label + '-samples.jsonl'), roots, gui, protocol)
        self.service = self.service_log = self.app = self.node = self.host = self.child = None
        self.session = self.generation = self.connection = self.connection_socket = self.lease = None
        self.cursor, self.web_key, self.closed = 0, None, False
        self.started, self.gui_before_quit = [], []
        self.http_lock = threading.RLock()
        self.http_thread = self.http_stop = None
        self.http_error, self.http_epoch = None, 0
        self.http_requests, self.http_connections = [], []
        self.sampler.start()

    def cli(self, *args):
        return self.commands.run(self.label + '-cli-' + args[0], [Installer.cli, *args], env=self.environment,
            timeout=30, sampler=self.sampler, cwd=self.workspace).strip()

    def owner(self):
        record = json.loads((self.dot / 'endpoint.json').read_text())
        web = record.get('web')
        assert web is None or isinstance(web, dict)
        return dict(pid=record['pid'], identity=record['id'], ipcPort=record['ipc_port'],
                    web={k: web.get(k) for k in ('state', 'addr')} if web is not None else None)

    def node_ready(self, web):
        if self.service is not None and self.service.poll() is not None:
            raise RuntimeError('Original supervision process exited before node readiness')
        info = self.owner()
        if not info['ipcPort']:
            return None
        if web:
            if self.version == 'baseline' and info['web'] is None:
                # rc.35 EndpointFile has no Web publication field. Its actual
                # socket is checked here and bound to the original PID below.
                with socket.socket() as probe:
                    if probe.connect_ex(('127.0.0.1', self.port)) != 0:
                        return None
            else:
                if (info.get('web') or {}).get('state') != 'listening':
                    return None
                assert info['web']['addr'] == '127.0.0.1:' + str(self.port)
        else:
            state = (info.get('web') or {}).get('state')
            # The frozen legacy seed can still contain an absent Web receipt.
            # Wait for the current resident's explicit disabled publication.
            if state in (None, 'starting'):
                return None
            assert state == 'disabled'
            with socket.socket() as probe:
                assert probe.connect_ex(('127.0.0.1', self.port)) != 0
        with socket.socket() as probe:
            if probe.connect_ex(('127.0.0.1', info['ipcPort'])) != 0:
                return None
        return info

    def bind_node(self, web):
        self.original_owner = wait(lambda: self.node_ready(web), 60, 'Original node readiness', self.sampler)
        self.node = self.sampler.register('node', self.original_owner['pid'])
        self.started.append(self.node)
        for name, port in [('ipc', self.original_owner['ipcPort']), *([('web', self.port)] if web else [])]:
            self.commands.run(self.label + '-actual-' + name + '-listener',
                ['/usr/sbin/lsof', '-nP', '-a', '-p', str(self.node['pid']), '-iTCP:' + str(port), '-sTCP:LISTEN'], timeout=8)
        if self.version == 'candidate':
            assert Path(self.node['executable']).name == 'khor-server'
            assert digest(self.node['executable']) == self.metadata['node']['sha256']
        else:
            assert digest(self.node['executable']) in {self.metadata[name]['sha256'] for name in ('cli', 'gui')}
        if self.service is not None and self.service.pid != self.node['pid']:
            supervisor = self.sampler.register('keeper', self.service.pid)
            self.started.append(supervisor)
            parent = int(self.commands.run(self.label + '-node-parent', ['ps', '-p', str(self.node['pid']), '-o', 'ppid=']).strip())
            assert parent == self.service.pid

    def serve(self, web):
        self.environment['KHOR_WEB_MODE'] = 'loopback' if web else 'off'
        self.service_log = (self.report / (self.label + '-serve.log')).open('xb')
        self.service = subprocess.Popen([str(Installer.cli), 'serve'], env=self.environment, cwd=self.workspace,
            stdin=subprocess.DEVNULL, stdout=self.service_log, stderr=subprocess.STDOUT)
        self.bind_node(web)

    def _launch_gui(self):
        before = self.owner() if self.node else None
        names = ('HOME', 'KHOR_HOME', 'KHOR_RUNTIME_DIR', 'XDG_RUNTIME_DIR', 'TMPDIR', 'KHOR_WEB_MODE',
                 'KHOR_WEB_PORT', 'KHOR_NO_MDNS', 'KHOR_BIND_IP', 'KHOR_SHELL', 'LANG')
        arguments = [word for name in names for word in ('--env', name + '=' + self.environment[name])]
        self.commands.run(self.label + '-launch-services', ['/usr/bin/open', *arguments, str(Installer.application)], env=self.environment, timeout=8)
        def launched():
            rows = []
            for pid in self.native.user_pids():
                try:
                    if self.native.executable(pid) == str(self.gui):
                        rows.append(pid)
                except OSError as error:
                    if error.errno != __import__('errno').ESRCH:
                        raise
            assert len(rows) <= 1
            return rows[0] if rows else None
        pid = wait(launched, 60, 'Installed App startup', self.sampler)
        self.app = self.sampler.register('gui', pid)
        self.started.append(self.app)
        if self.node is None:
            self.bind_node(True)
        else:
            assert self.owner() == before == self.original_owner
            self.assert_work()

    def open_shell(self):
        self.session = self.cli('open', '-d', '--title', 'Runtime resource matrix')
        assert re.fullmatch(r'shell/[A-Za-z0-9._-]+', self.session)
        leaf = self.session.partition('/')[2]
        host_path = self.dot / 'sessions' / ('shell-' + leaf) / 'host.json'
        record = wait(lambda: json.loads(host_path.read_text()), 30, 'Original host publication', self.sampler)
        self.host = self.sampler.register('session-host', record['host_pid'])
        self.child = self.sampler.register('user-shell', record['child_pid'])
        self.started.extend([self.host, self.child])
        host_digest = digest(self.host['executable'])
        if self.version == 'baseline':
            original, = [row for name, row in self.metadata.items()
                         if name in ('cli', 'gui') and row['sha256'] == host_digest]
            actual = json.loads(self.commands.run(self.label + '-legacy-host-image-identity',
                [self.host['executable'], '_release_info'], env=self.environment, timeout=30, sampler=self.sampler))
            assert actual == original['metadata']
            save(self.report / (self.label + '-legacy-host-image.json'), dict(originalInstalledImage=original,
                actualHost=self.host, actualRuntimeImageSHA256=host_digest, actualMetadata=actual,
                sameOriginalPublishedImageUsedForLegacyHost=True))
        else:
            assert host_digest == self.metadata['host']['sha256']
        self.generation = json.loads(self.cli('terminal', 'read', self.session))['output']['generation']
        self.host_path = host_path
        self.host_record = {k: record[k] for k in ('host_pid', 'child_pid')}

    def api(self, operation, **fields):
        with self.http_lock:
            self.connection.request('POST', '/api/' + operation, json.dumps(fields),
                {'Authorization': 'Bearer ' + self.web_key, 'Content-Type': 'application/json'})
            with self.connection.getresponse() as response:
                body = response.read()
                assert response.status == 200, (operation, response.status)
            assert self.connection.sock is self.connection_socket, 'Authenticated connection changed'
            self.http_requests.append(dict(monotonic=time.monotonic(), operation=operation,
                epoch=self.http_epoch, phase=self.sampler.phase,
                readOnlyKeepalive=threading.current_thread() is self.http_thread))
            return json.loads(body)

    def connect_http(self):
        assert self.connection is None and self.http_thread is None
        self.connection = http.client.HTTPConnection('127.0.0.1', self.port, timeout=8)
        self.connection.connect()
        self.connection_socket = self.connection.sock
        self.http_epoch += 1
        self.http_connections.append(dict(epoch=self.http_epoch, opened=time.monotonic(),
            local=list(self.connection_socket.getsockname()), peer=list(self.connection_socket.getpeername())))

    def start_http_activity(self):
        assert self.connection is not None and self.http_thread is None
        stop = threading.Event()
        original_socket = self.connection_socket
        self.http_stop, self.http_error = stop, None
        def pulse():
            while not stop.wait(2):
                try:
                    assert self.connection.sock is original_socket
                    self.api('sessions', by='recent')
                except BaseException as error:
                    self.http_error = type(error).__name__ + ': ' + str(error)
                    return
        self.http_thread = threading.Thread(target=pulse, name='matrix-active-http', daemon=True)
        self.http_thread.start()

    def stop_http_activity(self, check=True):
        if self.http_thread is not None:
            self.http_stop.set()
            self.http_thread.join(timeout=12)
            assert not self.http_thread.is_alive()
            self.http_thread = self.http_stop = None
        if check:
            assert self.http_error is None, self.http_error

    def suspend_http_for_quiet_window(self):
        self.stop_http_activity()
        assert self.connection.sock is self.connection_socket
        before = self.http_connections[-1]
        self.connection.close()
        self.connection = self.connection_socket = None
        before['closed'] = time.monotonic()
        return dict(beforeEpoch=before['epoch'], quietStart=time.monotonic(),
            explicitIdleSamplingBoundary=True, originalAttachmentLeaseSHA256=hashlib.sha256(self.lease.encode()).hexdigest())

    def http_gui_transition(self, name, action):
        if self.connection is None:
            return action()
        self.api('sessions', by='recent')
        original_socket, epoch = self.connection_socket, self.http_epoch
        endpoints = dict(local=list(original_socket.getsockname()), peer=list(original_socket.getpeername()))
        before = time.monotonic()
        value = action()
        assert self.connection.sock is self.connection_socket is original_socket and self.http_epoch == epoch
        self.api('sessions', by='recent')
        save(self.report / (self.label + '-http-gui-' + name + '.json'), dict(
            start=before, end=time.monotonic(), epoch=epoch, endpoints=endpoints,
            sameOriginalAuthenticatedSocketAcrossGuiTransition=True, noReconnect=True,
            originalNode=self.node, originalHost=self.host, originalUserShell=self.child,
            originalGeneration=self.generation))
        return value

    def launch_gui(self):
        return self.http_gui_transition('launch', self._launch_gui)

    def quit_gui(self):
        return self.http_gui_transition('quit', self._quit_gui)

    def attach(self):
        self.web_key = (self.dot / 'web.key').read_text().strip()
        assert self.web_key
        self.connect_http()
        self.lease = self.api('attachment_begin', id=self.session, kind='terminal')
        assert self.api('term_open', id=self.session, lease=self.lease, cols=92, rows=28) is None
        self.cursor = self.api('term_attach', id=self.session, lease=self.lease)['seq']
        self.api('term_ready', id=self.session, lease=self.lease)
        self.echo()
        self.start_http_activity()

    def echo(self):
        marker = uuid.uuid4().hex[:12]
        self.api('term_key', id=self.session, lease=self.lease, keys="printf '%s%s\\n' KHOR_RESOURCE " + marker + '\r')
        output = bytearray()
        def received():
            chunk = self.api('term_stream', id=self.session, lease=self.lease, since=self.cursor)
            self.cursor = chunk['seq']
            output.extend(base64.b64decode(chunk['bytes']))
            return ('KHOR_RESOURCE' + marker).encode() in output
        wait(received, 8, 'Original PTY echo', self.sampler)
        return dict(marker=marker, originalAuthenticatedConnection=True, echoed=True, connectionEpoch=self.http_epoch)

    def assert_work(self):
        assert self.owner() == self.original_owner and self.same(self.node) and self.same(self.host) and self.same(self.child)
        record = json.loads(self.host_path.read_text())
        assert {k: record[k] for k in self.host_record} == self.host_record
        assert json.loads(self.cli('terminal', 'read', self.session))['output']['generation'] == self.generation
        if self.connection is not None:
            assert self.connection.sock is self.connection_socket
            assert any(row['id'] == self.session for row in self.api('sessions', by='recent'))

    def _quit_gui(self):
        assert self.app and self.same(self.app)
        self.gui_before_quit = [row for row in self.sampler.collect()['processes'] if row['guiExclusive']]
        self.sampler.allow_exit('gui')
        self.commands.run(self.label + '-normal-appkit-quit', [self.quit_helper, str(self.app['pid'])], env=self.environment, timeout=30)
        wait(lambda: not self.same(self.app), 30, 'Original App did not exit', self.sampler)
        if self.version == 'candidate':
            wait(self.sampler.gui_resources_retired, 30, 'GUI-exclusive resources did not retire', self.sampler)
            assert all(not self.same(row) for row in self.gui_before_quit)
            self.assert_work()
            proof = self.echo()
            save(self.report / (self.label + '-gui-quit.json'), dict(normalQuit=True, originalNode=self.node,
                originalHost=self.host, originalUserShell=self.child, originalGeneration=self.generation,
                retiredGuiExclusiveIdentities=self.gui_before_quit, originalAuthenticatedConnection=True, echo=proof))

    def close(self):
        if self.closed:
            return
        self.stop_http_activity()
        self.sampler.allow_exit('node', 'keeper', 'session-host', 'user-shell', 'gui')
        self.sampler.set_phase(self.label + '-cleanup', verify=False)
        try:
            if self.connection is not None:
                if self.lease is not None and self.node and self.same(self.node):
                    self.api('term_leave', id=self.session, lease=self.lease)
                self.connection.close()
                self.connection = None
            if self.session and self.node and self.same(self.node):
                self.cli('close', self.session)
            if self.app and self.same(self.app):
                self.commands.run(self.label + '-cleanup-app-quit', [self.quit_helper, str(self.app['pid'])], env=self.environment, timeout=30)
                wait(lambda: not self.same(self.app), 30, 'App cleanup')
            if self.node and self.same(self.node):
                self.cli('quit')
            wait(lambda: all(not self.same(row) for row in self.started), 30, 'Owned fixture processes did not retire')
            wait(lambda: not self.sampler.collect()['processes'], 30, 'Owned product or GUI services did not retire')
            if self.service is not None:
                self.service.wait(timeout=10)
            self.sampler.finish()
            save(self.report / (self.label + '-cleanup.json'), dict(allOriginalIdentitiesRetired=True,
                actualObservedProcessLifetimePeaks=list(self.sampler.seen.values()),
                httpRequests=self.http_requests, httpConnections=self.http_connections, wholeGoalComplete=False))
            self.closed = True
        finally:
            if self.service_log is not None:
                self.service_log.close()

    def abort(self):
        self.stop_http_activity(check=False)
        save(self.report / (self.label + '-sampling-error.json'), dict(
            samplerError=self.sampler.error, samplerErrorTraceback=self.sampler.error_traceback,
            lastCatalogueContext=self.sampler.last_catalogue_context, httpActivityError=self.http_error,
            httpRequests=self.http_requests, httpConnections=self.http_connections,
            noFailedFixtureOrResourceQualification=True))
        self.sampler.allow_exit('node', 'keeper', 'session-host', 'user-shell', 'gui')
        self.sampler.set_phase(self.label + '-failed-fixture-cleanup', verify=False)
        if self.connection is not None:
            self.connection.close()
            self.connection = None
        self.sampler.stop.set()
        self.sampler.thread.join(timeout=15)
        assert not self.sampler.thread.is_alive()
        # A failed experiment never receives a normal-quit/resource pass.
        # Signals apply only to identities proven in this private fixture.
        sent = []
        for number in (signal.SIGTERM, signal.SIGKILL):
            current = self.sampler.collect()
            assert not current['readErrors']
            for row in current['processes']:
                if row['role'] == 'measurement-control':
                    continue
                if self.same(row):
                    os.kill(row['pid'], number)
                    sent.append(dict(pid=row['pid'], startAbstime=row['startAbstime'], signal=int(number)))
            time.sleep(1)
        assert not self.sampler.collect()['processes']
        self.sampler.stream.close()
        if self.service_log is not None:
            self.service_log.close()
        save(self.report / (self.label + '-failed-cleanup.json'), dict(signals=sent,
            onlyActualPrivateFixturePidBirthsSignalled=True, noNormalQuitOrResourceQualification=True))
        self.closed = True


def download(url, path, expected_bytes, expected_sha256, headers=None, artifact=False):
    class NoRedirect(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, *args, **kwargs):
            return None
    if artifact:
        try:
            urllib.request.build_opener(NoRedirect).open(urllib.request.Request(url, headers=headers), timeout=45)
            raise AssertionError('Expected GitHub artifact redirect')
        except urllib.error.HTTPError as response:
            assert response.code == 302
            url = response.headers['Location']
        parsed = urllib.parse.urlsplit(url)
        assert parsed.scheme == 'https' and parsed.hostname.endswith('.blob.core.windows.net')
        assert not parsed.username and not parsed.password
    partial = path.with_suffix(path.suffix + '.partial')
    try:
        with urllib.request.urlopen(url, timeout=45) as response, partial.open('xb') as stream:
            count, h = 0, hashlib.sha256()
            for block in iter(lambda: response.read(1024**2), b''):
                count += len(block)
                assert count <= expected_bytes
                stream.write(block)
                h.update(block)
            stream.flush()
            os.fsync(stream.fileno())
    except Exception as error:
        # Never emit the temporary redirect URL or authorization headers.
        raise RuntimeError('Original package download failed: ' + type(error).__name__) from None
    assert count == expected_bytes and h.hexdigest() == expected_sha256
    partial.rename(path)


def packages(config, root, report):
    baseline, candidate = config['baseline'], config['candidate']
    old = root / 'original-desktop.pkg'
    download(baseline['url'], old, baseline['packageBytes'], baseline['packageSHA256'])
    raw = root / 'candidate-original.zip'
    token = os.environ['GH_TOKEN']
    download('https://api.github.com/repos/colehank/khor-build/actions/artifacts/' + str(candidate['artifactId']) + '/zip',
             raw, candidate['zipBytes'], candidate['zipSHA256'],
             headers={'Authorization': 'Bearer ' + token, 'Accept': 'application/vnd.github+json'}, artifact=True)
    token = None
    expanded = private(root / 'candidate-package')
    with zipfile.ZipFile(raw) as z:
        assert z.testzip() is None and len(z.namelist()) == len(set(z.namelist()))
        assert sum(m.file_size for m in z.infolist()) < 2 * 1024**3
        for member in z.infolist():
            path = Path(member.filename)
            assert not path.is_absolute() and '..' not in path.parts and not stat.S_ISLNK(member.external_attr >> 16)
        z.extractall(expanded)
    current, = expanded.rglob('*.pkg')
    assert current.stat().st_size == candidate['packageBytes'] and digest(current) == candidate['packageSHA256']
    identity = json.loads((expanded / 'source.json').read_text())
    receipt = json.loads((expanded / 'receipt.json').read_text())
    assert identity['base_commit'] == config['expectedSource'] and identity['tree'] == config['expectedTree'] and not identity['dirty']
    assert identity['build_commit'] == receipt['source_sha'] == candidate['binarySource']
    assert receipt['files'][current.name]['sha256'] == candidate['packageSHA256']
    assert (expanded / 'signed.txt').read_text().strip() == 'false'
    save(report / 'original-package-identities.json', dict(baseline=baseline, candidate=candidate,
        actualCandidateSource=identity, actualCandidateReceipt=receipt, actualRawZipAndInnerPackageHashesVerified=True,
        candidateIsUnsignedDevelopmentPackage=True, noSignedUpgradeRollbackQualification=True))
    return dict(baseline=dict(package=old, info=baseline), candidate=dict(package=current, info=candidate))


def phase(fixture, name):
    fixture.assert_work()
    boundary = fixture.suspend_http_for_quiet_window() if fixture.connection else None
    result = fixture.sampler.measure(name)
    if boundary is not None:
        boundary['quietEnd'] = time.monotonic()
        fixture.connect_http()
        boundary['afterEpoch'] = fixture.http_epoch
        assert boundary['originalAttachmentLeaseSHA256'] == hashlib.sha256(fixture.lease.encode()).hexdigest()
        fixture.start_http_activity()
        result['quietHttpBoundary'] = boundary
    fixture.assert_work()
    if fixture.connection:
        result['echoAfterSteadyWindow'] = fixture.echo()
    latest = fixture.sampler.collect()
    assert not latest['readErrors'] and not latest['safetyStops']
    assert sum(row['role'] == 'session-host' for row in latest['processes']) == 1
    result.update(originalNode=fixture.node, originalHost=fixture.host, originalUserShell=fixture.child,
                  originalGeneration=fixture.generation, owner=fixture.original_owner)
    categories = {}
    for row in latest['processes']:
        if row['role'] == 'measurement-control':
            continue
        # Category reports are outside the quiet measurement window.
        assert fixture.same(row)
        categories[str(row['pid'])] = dict(identity=row, report=fixture.native.footprint_categories(row['pid']))
    save(fixture.report / (fixture.label + '-' + name + '-categories.json'), categories)
    save(fixture.report / (fixture.label + '-' + name + '-phase.json'), result)
    return result


def run_version(name, number, gui, metadata, seed, root, workspace, report, commands, module, protocol, quit_app):
    prefix = 'round-%d-%s' % (number, name)
    results, fixture = {}, None
    all_samples = []
    try:
        if name == 'candidate':
            fixture = Fixture(prefix + '-off', name, seed, root, workspace, report, commands, module, protocol, gui, metadata, quit_app)
            fixture.serve(False)
            fixture.open_shell()
            results['pure-node'] = phase(fixture, 'pure-node')
            fixture.close()
            all_samples.extend(fixture.sampler.samples)
            fixture = Fixture(prefix + '-web', name, seed, root, workspace, report, commands, module, protocol, gui, metadata, quit_app)
            fixture.serve(True)
            fixture.open_shell()
            fixture.attach()
            results['node-with-web'] = phase(fixture, 'node-with-web')
            fixture.launch_gui()
            results['node-with-gui'] = phase(fixture, 'node-with-gui')
            fixture.quit_gui()
            results['after-gui-quit'] = phase(fixture, 'after-gui-quit')
            assert fixture.sampler.gui_resources_retired()
        else:
            fixture = Fixture(prefix + '-gui', name, seed, root, workspace, report, commands, module, protocol, gui, metadata, quit_app)
            fixture.launch_gui()
            fixture.open_shell()
            fixture.attach()
            results['original-desktop'] = phase(fixture, 'original-desktop')
        fixture.close()
        all_samples.extend(fixture.sampler.samples)
        return dict(phases=results, actualSampledWholeRunPeakBytes=max(p['sumKhorPhysicalFootprintBytes'] for p in all_samples),
                    sampledPeakIntervalSeconds=protocol['peakSampleSeconds'],
                    noUnsampledOrSimultaneousSumOfLifetimePeaksClaim=True,
                    pureNodeToWebExplicitRestartBoundary=name == 'candidate',
                    webGuiAndPostGuiSameOriginalNodeHostChildGeneration=name == 'candidate',
                    sameAuthenticatedSocketAcrossEachGuiTransition=name == 'candidate',
                    idleHttpClosedOnlyAtDeclaredQuietMeasurementBoundaries=True,
                    allFixturesNormallyRetired=True)
    except BaseException:
        if fixture and not fixture.closed:
            fixture.abort()
        raise


def main():
    assert sys.platform == 'darwin' and platform.machine() == 'arm64'
    assert os.environ['RUNNER_ENVIRONMENT'] == 'github-hosted'
    assert os.environ['RUNNER_ARCH'] == 'ARM64'
    assert not any(n in os.environ for n in ('RUST_MIN_STACK', 'TOKIO_WORKER_THREADS', 'MALLOC_CONF', 'MALLOC_ARENA_MAX'))
    os.umask(0o077)
    sys.dont_write_bytecode = True
    package = Path(os.environ['RUNNER_TEMP']) / 'source-package'
    config = json.loads((package / 'mac-resource-matrix.json').read_text())
    admission = json.loads((package / 'mac-resource-matrix-admission.json').read_text())
    assert admission['ready'] is True
    assert admission['source'] == config['expectedSource'] and admission['tree'] == config['expectedTree']
    assert admission['schedulingScope'] == 'independent-Mac-platform-resource-validation'
    assert admission['allOriginalLinuxFieldAcceptanceStillRequired'] is True
    assert all(admission[name] is True for name in ('actualCurrentCandidateLargePackageOnT1Verified',
        'actualPublishedBaselinePackageOnT1Verified', 'actualOriginalMacInstalledComponentAndSameSourceVerified',
        'readOnlyArchivalUsedOriginalFieldLockAndResourceFloors'))
    assert admission['candidateArtifactId'] == config['candidate']['artifactId']
    assert admission['candidateZipSHA256'] == config['candidate']['zipSHA256']
    assert re.fullmatch(r'[0-9a-f]{64}', admission['localIndependentAdmissionSHA256'])
    assert config['protocol']['rounds'] == 3 and config['protocol']['warmupSeconds'] == config['protocol']['steadySeconds'] == 60
    assert digest(package / 'mac-resource-observer.py') == config['originalNativeObserverSHA256']
    root = private(Path(os.environ['RUNNER_TEMP']) / 'mac-resource-matrix-run')
    report = private(Path(os.environ['RUNNER_TEMP']) / 'mac-resource-matrix-evidence')
    control_home, control_run, control_tmp = [private(root / name) for name in ('control-home', 'control-run', 'control-tmp')]
    environment = dict(os.environ, HOME=str(control_home), KHOR_HOME=str(control_home / 'store'),
        KHOR_RUNTIME_DIR=str(control_run), XDG_RUNTIME_DIR=str(control_run), TMPDIR=str(control_tmp))
    environment.pop('GH_TOKEN', None)
    environment.pop('GITHUB_TOKEN', None)
    commands = Commands(report, environment)
    outcome = dict(runId=os.environ['GITHUB_RUN_ID'], attempt=os.environ['GITHUB_RUN_ATTEMPT'],
                   matrix=config, admission=admission, rounds=[], wholeGoalComplete=False,
                   noSignedCandidateUpgradeRollbackBusyOrMobileQualification=True)
    installer = None
    try:
        memory = int(commands.run('physical-memory', ['sysctl', '-n', 'hw.memsize']))
        assert memory >= 7 * 1024**3 and shutil.disk_usage(root).free >= 20 * 1024**3
        def hardware(label):
            return dict(os=commands.run(label + '-os', ['/usr/bin/sw_vers']),
                        kernel=commands.run(label + '-kernel', ['sysctl', '-n', 'kern.osversion']),
                        boot=commands.run(label + '-boot', ['sysctl', '-n', 'kern.boottime']),
                        model=commands.run(label + '-model', ['sysctl', '-n', 'hw.model']),
                        cpus=commands.run(label + '-cpus', ['sysctl', '-n', 'hw.ncpu']), physicalMemoryBytes=memory)
        initial_hardware = hardware('initial')
        source = json.loads((package / 'source.json').read_text())
        assert source['snapshot_commit'] == os.environ['EXPECTED_SNAPSHOT']
        assert source['base_commit'] == config['expectedSource'] and source['tree'] == config['expectedTree'] and not source['dirty']
        product = root / 'source'
        commands.run('source-clone', ['git', 'clone', '--no-hardlinks', str(package / 'source.git'), str(product)])
        assert commands.run('source-head', ['git', '-C', product, 'rev-parse', 'HEAD']).strip() == source['build_commit']
        assert commands.run('source-tree', ['git', '-C', product, 'rev-parse', 'HEAD^{tree}']).strip() == source['tree']
        assert not commands.run('source-clean-before', ['git', '-C', product, 'status', '--porcelain']).strip()
        module_spec = importlib.util.spec_from_file_location('matrix_sample', package / 'mac-resource-sample.py')
        module = importlib.util.module_from_spec(module_spec)
        module_spec.loader.exec_module(module)
        quit_app = sdk_tools(package, root, report, commands)
        versions = packages(config, root, report)
        installer = Installer(commands, product, root, report, versions)
        commands.run('published-baseline-signature', ['/usr/sbin/pkgutil', '--check-signature', versions['baseline']['package']])
        workspace = private(root / 'workspace')
        (workspace / 'project.txt').write_text('Khor runtime resource comparison\n')
        initial = private(root / 'initial-data')
        dot = private(initial / '.khor')
        (dot / 'relays.json').write_text('{"relays":[{"url":"http://127.0.0.1:9"}],"only_mine":true}\n')
        gui, metadata = installer.install('baseline')
        seed_fixture = Fixture('seed-generation', 'baseline', initial, root, workspace, report, commands, module,
                               config['protocol'], gui, metadata, quit_app)
        try:
            seed_fixture.serve(True)
            seed_fixture.close()
        except BaseException:
            seed_fixture.abort()
            raise
        seed = root / 'frozen-data'
        shutil.copytree(seed_fixture.store, seed)
        seed_tree = tree(seed)
        save(report / 'frozen-dataset-manifest.json', seed_tree)
        installer.remove()
        orders = [('baseline', 'candidate'), ('candidate', 'baseline'), ('baseline', 'candidate')]
        for number, order in enumerate(orders, 1):
            current = dict(round=number, order=order, results={})
            for name in order:
                assert tree(seed) == seed_tree
                gui, metadata = installer.install(name)
                current['results'][name] = run_version(name, number, gui, metadata, seed, root, workspace, report,
                    commands, module, config['protocol'], quit_app)
                installer.remove()
            old = current['results']['baseline']
            new = current['results']['candidate']
            values = new['phases']
            old_steady = old['phases']['original-desktop']['medianKhorPhysicalFootprintBytes']
            current['comparison'] = dict(originalDesktopSteadyBytes=old_steady,
                candidateDesktopSteadyBytes=values['node-with-gui']['medianKhorPhysicalFootprintBytes'],
                desktopSteadyRatio=values['node-with-gui']['medianKhorPhysicalFootprintBytes'] / old_steady,
                originalSampledWholePeakBytes=old['actualSampledWholeRunPeakBytes'],
                candidateSampledWholePeakBytes=new['actualSampledWholeRunPeakBytes'],
                webIncrementBytes=values['node-with-web']['medianKhorPhysicalFootprintBytes']-values['pure-node']['medianKhorPhysicalFootprintBytes'],
                guiIncrementBytes=values['node-with-gui']['medianKhorPhysicalFootprintBytes']-values['node-with-web']['medianKhorPhysicalFootprintBytes'],
                recoveredAfterGuiQuitBytes=values['after-gui-quit']['medianKhorPhysicalFootprintBytes'])
            outcome['rounds'].append(current)
            save(report / ('round-%d.json' % number), current)
        assert tree(seed) == seed_tree
        assert hardware('final') == initial_hardware
        assert not commands.run('source-clean-after', ['git', '-C', product, 'status', '--porcelain']).strip()
        # Keys are used only in memory; neither endpoint cookies nor keys are
        # included in the report. Product/control logs are checked independently.
        keys = set()
        for path in root.glob('*/store/.khor/web.key'):
            keys.add(path.read_text().strip().encode())
        for path in report.rglob('*.log'):
            data = path.read_bytes()
            assert not any(value and value in data for value in keys), 'Test Web key leaked into a log'
        outcome.update(exit=0, actualSameHardwareAndByteIdenticalInitialDataThreeRounds=True,
            actualCandidateAllFourPhasesAndOriginalDesktopMeasured=True,
            actualNormalGuiQuitAndAllExclusiveResourcesRetiredWithOriginalNodePtyAndConnection=True,
            completeMacResourceMatrixObserved=True, source=source, hardware=initial_hardware,
            sampledWholePeakOnly=True, safetyStopIsNotPerformanceAcceptanceBudget=True,
            physicalFootprintRolesAndWholeDesktopIncludeWebKitAndMetal=True)
    except BaseException as error:
        outcome.update(exit=1, errorClass=type(error).__name__, error=str(error), completeMacResourceMatrixObserved=False)
        raise
    finally:
        outcome['commands'] = commands.rows
        outcome['utc'] = datetime.datetime.now(datetime.timezone.utc).isoformat()
        save(report / 'matrix.json', outcome)


if __name__ == '__main__':
    main()
