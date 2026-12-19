#!/usr/bin/env python3
"""Aggregate complete or focused Quality results without confusing their check contexts."""
import json
import os
from pathlib import Path
import re


def declared_dependencies(workflow):
    """Read top-level job IDs in this workflow's two-space job mapping.

    This deliberately does not interpret general YAML. Job declarations must
    retain the repository's mapping style; an empty or duplicate map fails shut.
    The actual Actions parser/actionlint validates the rest of the YAML.
    """
    jobs = workflow.split('\njobs:\n', 1)[1]
    names = re.findall(r'^  ([a-z][a-z0-9_-]*):\s*$', jobs, re.MULTILINE)
    if not names or len(names) != len(set(names)) or 'quality-gate' not in names:
        raise ValueError('Cannot establish the complete Quality job map')
    return set(names) - {'quality-gate'}


def evaluate(results, expected, suite='', interaction_scope='', reuse_frontend=False, remote=False):
    missing = expected - results.keys()
    unexpected = results.keys() - expected
    if missing or unexpected:
        raise ValueError(f'Quality gate needs mismatch: missing={sorted(missing)}, unexpected={sorted(unexpected)}')
    complete = suite in ('', 'all') and interaction_scope in ('', 'all')
    if remote:
        failed = {name: result for name, result in results.items() if result != ('success' if name in {'route', 'remote-build'} else 'skipped')}
        return complete, failed
    allowed_skips = {'dsh-integration', 'remote-build'} if complete else set(results)
    if reuse_frontend:
        allowed_skips.update(('frontend', 'session-attention-unit'))
    failed = {name: result for name, result in results.items()
              if result != 'success' and not (result == 'skipped' and name in allowed_skips)}
    return complete, failed


def main():
    expected = declared_dependencies(Path('.github/workflows/quality.yml').read_text())
    results = {name: value['result'] for name, value in json.loads(os.environ['RESULTS']).items()}
    complete, failed = evaluate(results, expected, os.environ.get('SUITE', ''),
                                os.environ.get('INTERACTION_SCOPE', ''),
                                os.environ.get('REUSE_FRONTEND') == 'true',
                                os.environ.get('REMOTE_BUILD') == 'true')
    with open(os.environ['GITHUB_STEP_SUMMARY'], 'a') as stream:
        stream.write('Scope: ' + ('complete' if complete else 'focused (does not qualify the complete gate)') + '\n\n')
        stream.write('\n'.join(f'- {name}: {result}' for name, result in results.items()) + '\n')
    if failed:
        raise SystemExit('Quality dependencies did not pass: ' + json.dumps(failed))


if __name__ == '__main__':
    main()
