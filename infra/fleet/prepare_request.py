#!/usr/bin/env python3
"""Hosted admission before selecting any private runner."""
import json
import os
from pathlib import Path
import sys

from admission import BOT, OWNER, verify_ticket


def main():
    if (os.environ['GITHUB_REPOSITORY'] != 'colehank/khor-build' or
        os.environ['GITHUB_EVENT_NAME'] != 'workflow_dispatch' or
        os.environ['GITHUB_REF'] != 'refs/heads/main' or
        int(os.environ['GITHUB_ACTOR_ID']) not in {OWNER, BOT}):
        raise PermissionError('Unapproved build executor origin')
    event = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text())
    values = event['inputs']
    data = verify_ticket(values['admission_ticket'], Path(__file__).parent / 'dispatcher-public-key.pem', os.environ['GITHUB_SHA'])
    for name in ['request_id', 'source_sha', 'source_ref', 'kind', 'suite', 'scope', 'interaction_scope']:
        if values.get(name) != data[name]:
            raise PermissionError('Input does not match signed request: ' + name)
    if data['suite'] not in {'all', 'agent', 'runtime', 'gui', 'node', 'updates'} or data['scope'] not in {'all', 'desktop'} or data['interaction_scope'] not in {'all', 'settings', 'dsh'}:
        raise PermissionError('Unrecognized validation scope')
    with open(os.environ['GITHUB_OUTPUT'], 'a') as target:
        for name in ['request_id', 'source_sha', 'source_ref', 'kind', 'suite', 'scope', 'interaction_scope']:
            if '\n' in str(data[name]) or '\r' in str(data[name]):
                raise PermissionError('Invalid control characters in build request')
            target.write(name + '=' + data[name] + '\n')
    print('Owner-authorized source ' + data['source_sha'] + '; executor ' + data['executor_sha'])


if __name__ == '__main__':
    main()
