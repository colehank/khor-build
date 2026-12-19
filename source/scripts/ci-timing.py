#!/usr/bin/env python3
"""Read completed Actions timing and first failed steps, without reading log bodies."""
import argparse
from datetime import datetime
import json
from pathlib import Path
import subprocess


def seconds(start, end):
    if not start or not end:
        return None
    value = (datetime.fromisoformat(end.replace('Z', '+00:00')) -
             datetime.fromisoformat(start.replace('Z', '+00:00'))).total_seconds()
    return value if value >= 0 else None


def collect(repo, run_id):
    def api(path, paginate=False):
        command = ['gh', 'api']
        if paginate:
            command += ['--paginate', '--slurp']
        return json.loads(subprocess.check_output(command + [path], text=True))
    run = api(f'repos/{repo}/actions/runs/{run_id}')
    pages = api(f'repos/{repo}/actions/runs/{run_id}/jobs?filter=latest&per_page=100', True)
    jobs = []
    for page in pages:
        for job in page['jobs']:
            steps = [{key: step.get(key) for key in ('name', 'number', 'conclusion')}
                     | {'seconds': seconds(step.get('started_at'), step.get('completed_at'))}
                     for step in job.get('steps', [])]
            jobs.append({'name': job['name'], 'id': job['id'], 'conclusion': job['conclusion'],
                         'created_at': job.get('created_at'),
                         'started_at': job.get('started_at'),
                         'completed_at': job.get('completed_at'),
                         'queue_seconds': seconds(job.get('created_at'), job.get('started_at')),
                         'queue_timestamp_anomaly': bool(job.get('created_at') and job.get('started_at') and
                                                         seconds(job['created_at'], job['started_at']) is None),
                         'start_offset_seconds': seconds(run['created_at'], job.get('started_at')),
                         'seconds': seconds(job.get('started_at'), job.get('completed_at')),
                         'first_failed_step': next((step for step in steps if step['conclusion'] == 'failure'), None),
                         'retry': ({'scope': 'this job and its dependents, same run and source',
                                    'command': ['gh', 'run', 'rerun', str(run_id), '--repo', repo, '--job', str(job['id'])],
                                    'precondition': 'Inspect first failure and retained artifacts; recover existing signing/notary/upload requests before retrying. No automatic retry.'}
                                   if job['conclusion'] in ('failure', 'cancelled', 'timed_out') else None),
                         'steps': steps})
    return {'repository': repo, 'run_id': run_id, 'url': run['html_url'], 'source': run['head_sha'],
            'attempt': run['run_attempt'], 'status': run['status'], 'conclusion': run['conclusion'],
            'wall_seconds': seconds(run['created_at'], run.get('updated_at')) if run['status'] == 'completed' else None,
            'timing_note': 'queue_seconds is job created_at to started_at; start_offset includes dependency waiting and queue. '
                           'Steps group build/test/sign/notarize/upload work; Apple processing requires its separate receipt. '
                           'Negative or absent timestamps are unknown, never zero; retained prior-attempt jobs can have reset created_at. Latest attempt of each job only.',
            'jobs': jobs}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--repo', required=True)
    parser.add_argument('--run', required=True, type=int)
    parser.add_argument('--output', required=True, type=Path)
    args = parser.parse_args()
    args.output.write_text(json.dumps(collect(args.repo, args.run), indent=2) + '\n')


if __name__ == '__main__':
    main()
