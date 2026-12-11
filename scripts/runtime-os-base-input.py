"""One-job deterministic marker transfer using the official artifact protocol.

Protocol source: actions/toolkit@0c3a9c332b678ff1e776f93d728a4ad279803abe.
The job token remains in this runner; the ticket grants access to one blob.
This probe grants no product or actual operating-system reboot qualification.
"""
from pathlib import Path
import base64
import datetime
import hashlib
import io
import json
import os
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile

NONCE = os.environ['RUNTIME_INPUT_NONCE']
assert re.fullmatch('[0-9a-f]{32}', NONCE)
assert os.environ['GITHUB_REPOSITORY'] == 'colehank/khor-build'
ROOT = Path(os.environ['RUNNER_TEMP']) / ('runtime-os-base-input-' + NONCE)
REPORTS = ROOT / 'reports'
PRIVATE = ROOT / 'private'
TICKET = ROOT / 'ticket'
PHASE = os.environ['RUNTIME_INPUT_PHASE']
sha = lambda b: hashlib.sha256(b).hexdigest()


CONTROL = json.loads(Path(__file__).with_name('runtime-os-base-input.json').read_text())
assert CONTROL['nonce'] == NONCE

def save(path, row):
    with Path(path).open('x') as stream:
        json.dump(row, stream, indent=2)
        stream.write('\n')
    Path(path).chmod(0o600)

def ids():
    token = os.environ['ACTIONS_RUNTIME_TOKEN']
    encoded = token.split('.')[1]
    decoded = json.loads(base64.urlsafe_b64decode(encoded + '=' * (-len(encoded) % 4)))
    scope = [s.split(':') for s in decoded['scp'].split() if s.startswith('Actions.Results:')]
    assert len(scope) == 1 and len(scope[0]) == 3
    return dict(workflow_run_backend_id=scope[0][1], workflow_job_run_backend_id=scope[0][2])

def rpc(method, payload):
    origin = urllib.parse.urlsplit(os.environ['ACTIONS_RESULTS_URL'])
    assert origin.scheme == 'https' and origin.netloc and not origin.username
    url = urllib.parse.urlunsplit((origin.scheme, origin.netloc,
        '/twirp/github.actions.results.api.v1.ArtifactService/' + method, '', ''))
    ask = urllib.request.Request(url, data=json.dumps(payload).encode(), method='POST', headers={
        'Authorization': 'Bearer ' + os.environ['ACTIONS_RUNTIME_TOKEN'],
        'Content-Type': 'application/json', 'User-Agent': 'khor-runtime-marker/1'})
    with urllib.request.urlopen(ask, timeout=45) as reply:
        assert reply.status == 200
        body = reply.read(128 * 1024 + 1)
        assert len(body) <= 128 * 1024
        return json.loads(body)

def validate_blob_url(url):
    parsed = urllib.parse.urlsplit(url)
    query = urllib.parse.parse_qs(parsed.query, strict_parsing=True)
    save(REPORTS / ('blob-scope-' + PHASE + '.json'), dict(
        host=parsed.hostname, resource=query.get('sr'), permissions=query.get('sp'),
        expiry=query.get('se'), signedUrlSHA256=sha(url.encode())))
    assert parsed.scheme == 'https' and parsed.hostname.endswith('.blob.core.windows.net')
    assert not parsed.username and query['sr'] == ['b'] and len(query['sig']) == 1
    permissions = query['sp'][0]
    assert 'w' in permissions and set(permissions) <= set('rcw')
    print('::add-mask::' + query['sig'][0], flush=True)
    return dict(host=parsed.hostname, resource=query['sr'][0], permissions=permissions,
                expiry=query.get('se'), signedUrlSHA256=sha(url.encode()))

def github(path):
    ask = urllib.request.Request('https://api.github.com/repos/colehank/khor-build/' + path,
        headers={'Authorization': 'Bearer ' + os.environ['GITHUB_TOKEN'],
                 'Accept': 'application/vnd.github+json', 'User-Agent': 'khor-runtime-marker/2'})
    with urllib.request.urlopen(ask, timeout=30) as response:
        body = response.read(128 * 1024 + 1)
        assert len(body) <= 128 * 1024
        return json.loads(body)


def stream_hash(stream):
    digest, total, first = hashlib.sha256(), 0, b''
    for chunk in iter(lambda: stream.read(1024**2), b''):
        if not first:
            first = chunk[:8]
        total += len(chunk)
        digest.update(chunk)
    return dict(bytes=total, sha256=digest.hexdigest(), firstEightHex=first.hex())


def inspect_archive(path):
    with path.open('rb') as stream:
        archive = stream_hash(stream)
    assert archive['bytes'] == CONTROL['archiveBytes'] and archive['sha256'] == CONTROL['archiveSHA256']
    files = CONTROL['manifest']['files']
    assert len(files) == 1 and set(files) == {'focal-server-cloudimg-amd64.img'}
    with zipfile.ZipFile(path) as stream:
        assert sorted(stream.namelist()) == sorted(['manifest.json', *files])
        for item in stream.infolist():
            assert item.external_attr >> 16 == 0o100400 and item.compress_type == zipfile.ZIP_STORED
        raw = stream.read('manifest.json')
        assert sha(raw) == CONTROL['manifestSHA256'] and json.loads(raw) == CONTROL['manifest']
        for name, expected in files.items():
            with stream.open(name) as image:
                actual = stream_hash(image)
            assert actual['bytes'] == expected['bytes'] and actual['sha256'] == expected['sha256']
            assert actual['firstEightHex'].startswith('514649fb')
    return dict(archiveBytes=archive['bytes'], archiveSHA256=archive['sha256'],
                actualBaseImage=actual, allZipMembersCrcAndPayloadHashesVerified=True)


def prepare():
    ROOT.mkdir(mode=0o700)
    for directory in [REPORTS, PRIVATE, TICKET]:
        directory.mkdir(mode=0o700)
    for name in ['home', 'runtime']:
        (PRIVATE / name).mkdir(mode=0o700)
    backend = ids()
    name = 'runtime-os-base-input-' + NONCE
    response = rpc('CreateArtifact', dict(backend, name=name, version=7, mime_type='application/zip',
        expires_at=(datetime.datetime.now(datetime.timezone.utc) + datetime.timedelta(days=1)).isoformat()))
    assert response['ok'] is True
    url = response['signed_upload_url']
    scope = validate_blob_url(url)
    ticket = dict(schema=1, nonce=NONCE, run=int(os.environ['GITHUB_RUN_ID']),
        builder=os.environ['GITHUB_SHA'], artifactName=name, signedUploadUrl=url,
        archiveBytes=CONTROL['archiveBytes'], archiveSHA256=CONTROL['archiveSHA256'],
        manifest=CONTROL['manifest'], manifestSHA256=CONTROL['manifestSHA256'],
        blobScope=scope, osBaseInputOnly=True, ackRef='evidence/runtime-os-base-input/' + NONCE)
    save(TICKET / 'ticket.json', ticket)
    save(PRIVATE / 'state.json', dict(ticket=ticket, backend=backend))
    save(REPORTS / 'prepare.json', {k: v for k, v in ticket.items() if k != 'signedUploadUrl'})
    print(json.dumps(dict(baseInputPrepared=True, bytes=ticket['archiveBytes'],
                          sha256=ticket['archiveSHA256'], productQualification=False)), flush=True)


def finish():
    os.environ.update(HOME=str(PRIVATE / 'home'), XDG_RUNTIME_DIR=str(PRIVATE / 'runtime'))
    state = json.loads((PRIVATE / 'state.json').read_text())
    assert state['backend'] == ids()
    ticket = state['ticket']
    assert ticket['nonce'] == NONCE and ticket['builder'] == os.environ['GITHUB_SHA']
    assert ticket['archiveBytes'] == CONTROL['archiveBytes'] and ticket['archiveSHA256'] == CONTROL['archiveSHA256']
    assert ticket['manifest'] == CONTROL['manifest'] and ticket['manifestSHA256'] == CONTROL['manifestSHA256']
    assert validate_blob_url(ticket['signedUploadUrl']) == ticket['blobScope']
    assert ticket['ackRef'] == 'evidence/runtime-os-base-input/' + NONCE
    began = time.monotonic()
    deadline = began + CONTROL['transportBudgetSeconds']
    while True:
        assert time.monotonic() < deadline, 'base_input_not_received_in_transport_budget'
        try:
            ref = github('git/ref/heads/' + ticket['ackRef'])
            assert ref['object']['type'] == 'commit'
            break
        except urllib.error.HTTPError as error:
            if error.code != 404:
                raise
        time.sleep(3)
    commit = github('git/commits/' + ref['object']['sha'])
    assert commit['parents'] == []
    tree = github('git/trees/' + commit['tree']['sha'])
    assert not tree['truncated'] and len(tree['tree']) == 1
    entry = tree['tree'][0]
    assert entry['path'] == 'receipt.json' and entry['type'] == 'blob' and entry['mode'] == '100644'
    blob = github('git/blobs/' + entry['sha'])
    assert blob['encoding'] == 'base64' and blob['size'] < 8192
    body = base64.b64decode(blob['content'])
    assert len(body) == blob['size'] and hashlib.sha1(b'blob ' + str(len(body)).encode() + b'\0' + body).hexdigest() == entry['sha']
    ack = json.loads(body)
    assert ack['nonce'] == NONCE and ack['run'] == ticket['run'] and ack['builder'] == ticket['builder']
    assert ack['status'] == 201 and ack['archiveBytes'] == ticket['archiveBytes'] and ack['archiveSHA256'] == ticket['archiveSHA256']
    assert ack['senderReceiptSHA256'] and ack['senderProgramSHA256']
    save(REPORTS / 'external-upload-receipt.json', dict(ack=ack, commit=ref['object']['sha'],
        blob=entry['sha'], receiptBodySHA256=sha(body), originalParentlessEvidenceCommit=True))
    response = rpc('FinalizeArtifact', dict(state['backend'], name=ticket['artifactName'],
        size=str(ticket['archiveBytes']), hash='sha256:' + ticket['archiveSHA256']))
    assert response['ok'] is True
    artifact_id = int(response['artifact_id'])
    save(REPORTS / 'artifact-finalized.json', dict(artifactId=artifact_id, archiveBytes=ticket['archiveBytes'],
        archiveSHA256=ticket['archiveSHA256'], ackCommit=ref['object']['sha'], osBaseInputOnly=True))
    signed = rpc('GetSignedArtifactURL', dict(state['backend'], name=ticket['artifactName']))
    read_url = signed['signed_url']
    parsed = urllib.parse.urlsplit(read_url)
    query = urllib.parse.parse_qs(parsed.query)
    assert parsed.scheme == 'https' and parsed.hostname.endswith('.blob.core.windows.net') and not parsed.username
    assert query['sr'] == ['b'] and query['sp'] == ['r']
    print('::add-mask::' + query['sig'][0], flush=True)
    path = PRIVATE / 'received.zip'
    digest, count = hashlib.sha256(), 0
    with urllib.request.urlopen(read_url, timeout=45) as response, path.open('xb') as stream:
        assert response.status == 200 and int(response.headers['Content-Length']) == CONTROL['archiveBytes']
        etag = response.headers['ETag']
        for chunk in iter(lambda: response.read(1024**2), b''):
            count += len(chunk)
            assert count <= CONTROL['archiveBytes']
            digest.update(chunk)
            stream.write(chunk)
        stream.flush()
        os.fsync(stream.fileno())
    assert count == CONTROL['archiveBytes'] and digest.hexdigest() == CONTROL['archiveSHA256']
    actual = inspect_archive(path)
    save(REPORTS / 'finalize.json', dict(actual, artifactId=artifact_id, nonce=NONCE,
        originalRun=ticket['run'], builder=ticket['builder'], etag=etag,
        waitingSeconds=time.monotonic()-began, finalizedAfterExactExternalUploadReceipt=True,
        actualFinalizedBlobReadAndHashVerified=True, ackCommit=ref['object']['sha'],
        runtimeTokenExported=False, productQualification=False, actualOsRebootQualification=False))
    print(json.dumps(dict(baseInputPhysicallyReceivedAndVerified=True, archiveBytes=count,
                          archiveSHA256=digest.hexdigest(), actualOsRebootQualification=False)), flush=True)


def verify():
    path = ROOT / 'downloaded'
    files = CONTROL['manifest']['files']
    assert sorted(p.name for p in path.iterdir()) == sorted(['manifest.json', *files])
    raw = (path / 'manifest.json').read_bytes()
    assert sha(raw) == CONTROL['manifestSHA256'] and json.loads(raw) == CONTROL['manifest']
    for name, expected in files.items():
        item = path / name
        assert item.is_file() and not item.is_symlink()
        with item.open('rb') as stream:
            actual = stream_hash(stream)
        assert actual['bytes'] == expected['bytes'] and actual['sha256'] == expected['sha256']
        assert actual['firstEightHex'].startswith('514649fb')
    save(REPORTS / 'download-verified.json', dict(nonce=NONCE, actualBaseImage=actual,
        downloadedThroughPinnedOfficialAction=True, exactBaseImageMatched=True,
        productQualification=False, actualOsRebootQualification=False))
    print(json.dumps(dict(officialBaseInputDownloadVerified=True, actualOsRebootQualification=False)), flush=True)


if __name__ == '__main__':
    os.umask(0o077)
    try:
        assert PHASE in ['prepare', 'finish', 'verify']
        {'prepare': prepare, 'finish': finish, 'verify': verify}[PHASE]()
    except BaseException as error:
        REPORTS.mkdir(mode=0o700, parents=True, exist_ok=True)
        save(REPORTS / ('error-' + PHASE + '.json'), dict(
            phase=PHASE, errorClass=type(error).__name__, httpStatus=getattr(error, 'code', None),
            noCredentialOrSignedUrlLogged=True, productQualification=False,
            actualOsRebootQualification=False))
        print(json.dumps(dict(phase=PHASE, failed=True, errorClass=type(error).__name__,
                              httpStatus=getattr(error, 'code', None))), flush=True)
        sys.exit(1)
