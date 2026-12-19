#!/usr/bin/env python3
"""Owner-only cross-repository build dispatch and artifact relay credentials."""
import argparse
import base64
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import tempfile
import time
import urllib.error
import urllib.request

BUILD_REPO = 'colehank/khor-build'
OWNER_ID = 72941250


def encode(value):
    return base64.urlsafe_b64encode(value).rstrip(b'=').decode()


def sign(value, pem):
    with tempfile.TemporaryDirectory(prefix='khor-app-') as directory:
        key = Path(directory) / 'key.pem'
        key.write_text(pem)
        key.chmod(0o600)
        return subprocess.check_output(['openssl', 'dgst', '-sha256', '-sign', str(key)], input=value)


class Client:
    def __init__(self, pem, app_id, installation):
        self.pem, self.app_id, self.installation = pem, str(app_id), str(installation)
        self.token = None
        self.refresh_at = 0

    def refresh(self):
        if time.time() < self.refresh_at:
            return
        now = int(time.time())
        body = encode(b'{"alg":"RS256","typ":"JWT"}') + '.' + encode(json.dumps({'iat': now-30, 'exp': now+540, 'iss': self.app_id}).encode())
        jwt = body + '.' + encode(sign(body.encode(), self.pem))
        request = urllib.request.Request('https://api.github.com/app/installations/' + self.installation + '/access_tokens', data=b'{"permissions":{"actions":"write"}}', method='POST', headers={'Authorization': 'Bearer '+jwt, 'Accept': 'application/vnd.github+json', 'Content-Type': 'application/json', 'User-Agent': 'khor-build-router'})
        with urllib.request.urlopen(request, timeout=30) as response:
            data = json.load(response)
        self.token = data['token']
        print('::add-mask::' + self.token, flush=True)
        self.refresh_at = now + 45*60

    def api(self, path, method='GET', data=None):
        self.refresh()
        request = urllib.request.Request('https://api.github.com/' + path, method=method,
            data=json.dumps(data).encode() if data is not None else None,
            headers={'Authorization': 'Bearer '+self.token, 'Accept': 'application/vnd.github+json', 'Content-Type': 'application/json', 'User-Agent': 'khor-build-router'})
        for attempt in range(4):
            try:
                with urllib.request.urlopen(request, timeout=30) as response:
                    raw = response.read()
                    return json.loads(raw) if raw else None
            except urllib.error.HTTPError as error:
                if method != 'GET' or attempt == 3 or error.code not in {429, 500, 502, 503, 504}:
                    raise
            except (urllib.error.URLError, TimeoutError):
                if method != 'GET' or attempt == 3:
                    raise
            time.sleep(2 ** attempt)



def origin(env, event):
    if env.get('GITHUB_REPOSITORY') != 'colehank/khor' or int(env.get('GITHUB_ACTOR_ID', 0)) != OWNER_ID or env.get('GITHUB_TRIGGERING_ACTOR') != 'colehank':
        raise PermissionError('Only owner-origin Khor runs may use the build fleet')
    pr = event.get('pull_request')
    if pr and (pr['user']['id'] != OWNER_ID or pr['head']['repo']['full_name'] != 'colehank/khor'):
        raise PermissionError('External PRs stay on GitHub-hosted runners')
    sha = pr['head']['sha'] if pr else env['GITHUB_SHA']
    if not re.fullmatch('[0-9a-f]{40}', sha):
        raise ValueError('Expected a full immutable source commit')
    return sha, pr


def output(name, value):
    with open(os.environ['GITHUB_OUTPUT'], 'a') as target:
        target.write(name + '=' + str(value) + '\n')


def dispatch(client, args):
    event = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text())
    sha, pr = origin(os.environ, event)
    request_id = os.environ['GITHUB_RUN_ID'] + '-' + os.environ['GITHUB_RUN_ATTEMPT']
    executor = subprocess.check_output(['git', 'ls-remote', 'https://github.com/'+BUILD_REPO+'.git', 'refs/heads/main'], text=True).split()[0]
    body = {'schema': 1, 'issued_at': time.time(), 'source_repository': 'colehank/khor',
            'source_sha': sha, 'source_ref': os.environ['GITHUB_REF'], 'executor_sha': executor,
            'request_id': request_id, 'actor_id': OWNER_ID, 'triggering_actor': 'colehank',
            'kind': args.kind, 'suite': args.suite, 'scope': args.scope, 'interaction_scope': args.interaction_scope,
            'pr_author_id': pr['user']['id'] if pr else OWNER_ID,
            'pr_repository': pr['head']['repo']['full_name'] if pr else 'colehank/khor'}
    raw = json.dumps(body, sort_keys=True, separators=(',', ':')).encode()
    ticket = encode(raw) + '.' + encode(sign(raw, client.pem))
    inputs = {'request_id': request_id, 'source_sha': sha, 'source_ref': body['source_ref'],
              'kind': args.kind, 'suite': args.suite, 'scope': args.scope, 'interaction_scope': args.interaction_scope, 'admission_ticket': ticket}
    display = 'Khor '+args.kind+' '+request_id+' @'+sha
    run = None
    finished = False
    def cancel_signal(*unused):
        raise KeyboardInterrupt
    signal.signal(signal.SIGTERM, cancel_signal)
    try:
        client.api('repos/'+BUILD_REPO+'/actions/workflows/fleet.yml/dispatches', 'POST', {'ref': 'main', 'inputs': inputs})
        deadline = time.monotonic() + args.timeout
        while time.monotonic() < deadline:
            if run is None:
                runs = client.api('repos/'+BUILD_REPO+'/actions/workflows/fleet.yml/runs?event=workflow_dispatch&per_page=100')['workflow_runs']
                matches = [item for item in runs if item['display_title'] == display and item['head_sha'] == executor]
                if matches:
                    run = min(matches, key=lambda item: item['id'])
                    print('Build execution: '+run['html_url'], flush=True)
            else:
                run = client.api('repos/'+BUILD_REPO+'/actions/runs/'+str(run['id']))
            if run and run['status'] == 'completed':
                finished = True
                break
            time.sleep(20)
        if not finished:
            raise TimeoutError('Build execution did not finish within the origin timeout')
        artifacts = []
        page = 1
        while True:
            items = client.api('repos/'+BUILD_REPO+'/actions/runs/'+str(run['id'])+'/artifacts?per_page=100&page='+str(page))['artifacts']
            artifacts.extend(item['name'] for item in items if not item['expired'] and not (args.exclude_frontend and item['name']=='frontend'))
            if len(items) < 100:
                break
            page += 1
        output('run_id', run['id'])
        output('run_url', run['html_url'])
        output('conclusion', run['conclusion'])
        output('artifacts', json.dumps(artifacts, separators=(',', ':')))
        with open(os.environ['GITHUB_STEP_SUMMARY'], 'a') as target:
            target.write('Khor source `'+sha+'` → [khor-build execution]('+run['html_url']+')\n\nResult: **'+str(run['conclusion'])+'**\n')
    finally:
        if not finished:
            try:
                if run is None:
                    candidates = client.api('repos/'+BUILD_REPO+'/actions/workflows/fleet.yml/runs?event=workflow_dispatch&per_page=100')['workflow_runs']
                    run = next((item for item in candidates if item['display_title'] == display and item['head_sha'] == executor and item['status'] != 'completed'), None)
                if run is not None:
                    client.api('repos/'+BUILD_REPO+'/actions/runs/'+str(run['id'])+'/cancel', 'POST')
            except (urllib.error.URLError, TimeoutError):
                pass


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('action', choices=['dispatch', 'token'])
    parser.add_argument('--kind', choices=['quality', 'release', 'probe'], default='quality')
    parser.add_argument('--suite', default='all')
    parser.add_argument('--scope', default='all')
    parser.add_argument('--interaction-scope', choices=['all', 'settings', 'dsh'], default='all')
    parser.add_argument('--exclude-frontend', action='store_true')
    parser.add_argument('--timeout', type=int, default=5*3600)
    args = parser.parse_args()
    client = Client(os.environ['KHOR_BUILD_APP_PRIVATE_KEY'], os.environ['KHOR_BUILD_APP_ID'], os.environ['KHOR_BUILD_INSTALLATION_ID'])
    if args.action == 'token':
        client.refresh()
        output('token', client.token)
    else:
        dispatch(client, args)


if __name__ == '__main__':
    main()
