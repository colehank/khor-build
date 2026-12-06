"""Byte and source identities shared by the isolated Windows CI stages."""
from pathlib import Path
import hashlib
import json
import os
import subprocess

LAB = 'apps/gui/dev/lab/data/world.generated.json'


def sha(path):
    digest = hashlib.sha256()
    with Path(path).open('rb') as stream:
        for block in iter(lambda: stream.read(1024 ** 2), b''):
            digest.update(block)
    return digest.hexdigest()


def read(path):
    return json.loads(Path(path).read_text(encoding='utf-8'))


def write(path, data):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open('x', encoding='utf-8') as stream:
        json.dump(data, stream, indent=2)
        stream.write('\n')


def files(root):
    root = Path(root)
    output = {}
    for path in sorted(root.rglob('*')):
        assert not path.is_symlink(), path
        if path.is_file():
            output[path.relative_to(root).as_posix()] = dict(sha256=sha(path), bytes=path.stat().st_size)
    assert output, root
    return output


def git_map(root, commit):
    root = Path(root)
    process = subprocess.Popen(['git', '-C', str(root), 'cat-file', '--batch'],
                               stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    output = {}
    try:
        for row in subprocess.check_output(['git', '-C', str(root), 'ls-tree', '-rz', commit]).split(b'\0'):
            if not row:
                continue
            header, name = row.split(b'\t')
            _, kind, oid = header.split()
            assert kind == b'blob'
            process.stdin.write(oid + b'\n')
            process.stdin.flush()
            size = int(process.stdout.readline().split()[2])
            body = process.stdout.read(size)
            assert len(body) == size and process.stdout.read(1) == b'\n'
            output[name.decode()] = hashlib.sha256(body).hexdigest()
        process.stdin.close()
        assert process.wait() == 0 and output
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()
    return output


def identity(source):
    assert source['snapshot_commit'] == os.environ['WINDOWS_SNAPSHOT_SHA']
    return dict(source=source, runId=os.environ['GITHUB_RUN_ID'],
                attempt=os.environ['GITHUB_RUN_ATTEMPT'], builder=os.environ['GITHUB_SHA'],
                requestId=os.environ['WINDOWS_REQUEST_ID'])


def source_phase(folder, phase, expected_job, context):
    row = read(Path(folder) / ('windows-source-' + phase + '.json'))
    assert row['identity'] == context and row['job'] == expected_job and row['phase'] == phase
    assert row['sourceGitTree'] == context['source']['tree']
    assert row['sourceBuildCommit'] == context['source']['build_commit']
    original, actual = row['originalGitSHA256'], row['actualTrackedSHA256']
    assert original and set(original) == set(actual)
    differences = sorted(n for n in original if original[n] != actual[n])
    assert differences == row['trackedDifferences']
    assert set(differences) <= {LAB}
    if phase == 'materialized':
        assert not differences
    return row
