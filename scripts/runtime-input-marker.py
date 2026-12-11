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

NONCE = os.environ['RUNTIME_MARKER_NONCE']
assert re.fullmatch('[0-9a-f]{32}', NONCE)
assert os.environ['GITHUB_REPOSITORY'] == 'colehank/khor-build'
ROOT = Path(os.environ['RUNNER_TEMP']) / ('runtime-input-marker-' + NONCE)
REPORTS = ROOT / 'reports'
PRIVATE = ROOT / 'private'
TICKET = ROOT / 'ticket'
PHASE = os.environ['RUNTIME_MARKER_PHASE']
sha = lambda b: hashlib.sha256(b).hexdigest()


def marker_body(nonce):
    return ('Khor runtime architecture input transport\nnonce=' + nonce + '\n').encode()


def marker_zip(nonce):
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, 'w', compression=zipfile.ZIP_STORED) as stream:
        entry = zipfile.ZipInfo('marker.txt', (1980, 1, 1, 0, 0, 0))
        entry.create_system = 3
        entry.external_attr = 0o100400 << 16
        stream.writestr(entry, marker_body(nonce))
    return buffer.getvalue()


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


def prepare():
    ROOT.mkdir(mode=0o700)
    for directory in [REPORTS, PRIVATE, TICKET]:
        directory.mkdir(mode=0o700)
    backend = ids()
    name = 'runtime-input-marker-' + NONCE
    request = dict(backend, name=name, version=7, mime_type='application/zip',
                   expires_at=(datetime.datetime.now(datetime.timezone.utc) + datetime.timedelta(days=1)).isoformat())
    response = rpc('CreateArtifact', request)
    assert response['ok'] is True
    url = response['signed_upload_url']
    scope = validate_blob_url(url)
    body = marker_zip(NONCE)
    ticket = dict(schema=1, nonce=NONCE, run=int(os.environ['GITHUB_RUN_ID']),
                  builder=os.environ['GITHUB_SHA'], artifactName=name, signedUploadUrl=url,
                  zipBytes=len(body), zipSHA256=sha(body), expectedBodySHA256=sha(marker_body(NONCE)),
                  blobScope=scope, deterministicMarkerOnly=True,
                  ackRef='evidence/runtime-input-marker/' + NONCE)
    save(TICKET / 'ticket.json', ticket)
    save(PRIVATE / 'state.json', dict(ticket=ticket, backend=backend))
    save(REPORTS / 'prepare.json', {k: v for k, v in ticket.items() if k != 'signedUploadUrl'})
    print(json.dumps(dict(markerPrepared=True, bytes=len(body), sha256=sha(body),
                          runtimeTokenExported=False, productQualification=False)), flush=True)


def github(path):
    ask = urllib.request.Request('https://api.github.com/repos/colehank/khor-build/' + path,
        headers={'Authorization': 'Bearer ' + os.environ['GITHUB_TOKEN'],
                 'Accept': 'application/vnd.github+json', 'User-Agent': 'khor-runtime-marker/2'})
    with urllib.request.urlopen(ask, timeout=30) as response:
        body = response.read(128 * 1024 + 1)
        assert len(body) <= 128 * 1024
        return json.loads(body)


def finish():
    state = json.loads((PRIVATE / 'state.json').read_text())
    assert state['backend'] == ids()
    ticket = state['ticket']
    assert ticket['nonce'] == NONCE and ticket['builder'] == os.environ['GITHUB_SHA']
    assert validate_blob_url(ticket['signedUploadUrl']) == ticket['blobScope']
    assert ticket['ackRef'] == 'evidence/runtime-input-marker/' + NONCE
    began = time.monotonic()
    deadline = began + 720
    while True:
        assert time.monotonic() < deadline, 'marker_not_received_in_transport_budget'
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
    ack_body = base64.b64decode(blob['content'])
    assert len(ack_body) == blob['size']
    assert hashlib.sha1(b'blob ' + str(len(ack_body)).encode() + b'\0' + ack_body).hexdigest() == entry['sha']
    ack = json.loads(ack_body)
    assert ack['nonce'] == NONCE and ack['run'] == ticket['run'] and ack['builder'] == ticket['builder']
    assert ack['status'] == 201 and ack['markerBytes'] == ticket['zipBytes'] and ack['markerSHA256'] == ticket['zipSHA256']
    assert ack['senderReceiptSHA256'] and ack['senderProgramSHA256']
    save(REPORTS / 'external-upload-receipt.json', dict(ack=ack, commit=ref['object']['sha'],
        blob=entry['sha'], receiptBodySHA256=sha(ack_body), originalParentlessEvidenceCommit=True))
    response = rpc('FinalizeArtifact', dict(state['backend'], name=ticket['artifactName'],
        size=str(ticket['zipBytes']), hash='sha256:' + ticket['zipSHA256']))
    assert response['ok'] is True
    artifact_id = int(response['artifact_id'])
    signed = rpc('GetSignedArtifactURL', dict(state['backend'], name=ticket['artifactName']))
    read_url = signed['signed_url']
    parsed = urllib.parse.urlsplit(read_url)
    query = urllib.parse.parse_qs(parsed.query)
    assert parsed.scheme == 'https' and parsed.hostname.endswith('.blob.core.windows.net') and not parsed.username
    assert query['sr'] == ['b'] and query['sp'] == ['r']
    print('::add-mask::' + query['sig'][0], flush=True)
    with urllib.request.urlopen(read_url, timeout=30) as downloaded:
        body = downloaded.read(ticket['zipBytes'] + 1)
        etag = downloaded.headers['ETag']
    assert len(body) == ticket['zipBytes'] and sha(body) == ticket['zipSHA256']
    assert body == marker_zip(NONCE)
    with zipfile.ZipFile(io.BytesIO(body)) as stream:
        assert stream.testzip() is None and stream.namelist() == ['marker.txt']
        assert stream.read('marker.txt') == marker_body(NONCE)
    save(REPORTS / 'finalize.json', dict(artifactId=artifact_id,
        nonce=NONCE, originalRun=ticket['run'], builder=ticket['builder'],
        actualBlobBytes=len(body), actualBlobSHA256=sha(body), etag=etag,
        waitingSeconds=time.monotonic()-began, originalMarkerBytesAndZipCrcVerified=True,
        finalizedAfterExactExternalUploadReceipt=True, actualFinalizedBlobReadAndHashVerified=True,
        ackCommit=ref['object']['sha'], runtimeTokenExported=False,
        productQualification=False, actualOsRebootQualification=False))
    print(json.dumps(dict(markerPhysicallyReceivedAndFinalized=True, bytes=len(body),
                          sha256=sha(body), productQualification=False)), flush=True)


def verify():
    path = ROOT / 'downloaded'
    assert sorted(p.name for p in path.iterdir()) == ['marker.txt']
    body = (path / 'marker.txt').read_bytes()
    assert body == marker_body(NONCE)
    save(REPORTS / 'download-verified.json', dict(nonce=NONCE, actualBodySHA256=sha(body),
        downloadedThroughPinnedOfficialAction=True, exactMarkerBodyMatched=True,
        productQualification=False, actualOsRebootQualification=False))
    print(json.dumps(dict(officialArtifactDownloadVerified=True, productQualification=False)), flush=True)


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
