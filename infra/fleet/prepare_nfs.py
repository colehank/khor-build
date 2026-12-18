#!/usr/bin/env python3
"""Run as the T1 directory owner after joining the dedicated build group.

This export has no POSIX ACL support. Only managed build directories change
group; the personal home and its sibling data retain their existing modes.
"""
import os
from pathlib import Path


def directory(path, mode):
    path.mkdir(parents=True, exist_ok=True)
    os.chown(path, -1, 49920)
    path.chmod(mode)


def main():
    if os.getuid() != 1110 or 49920 not in os.getgroups():
        raise PermissionError('Use a fresh operator login with the khor-build group')
    root = Path.home() / 'khor-build'
    for name in ['', 'work', 'cache', 'cache/hosts', 'cache/targets', 'logs', 'artifacts']:
        directory(root / name, 0o2750 if name in {'', 'work'} else 0o2710)
    for host in ['turing', 'hinton', 'lecun']:
        for name in ['work/' + host, 'work/' + host + '/tmp', 'cache/hosts/' + host,
                     'cache/hosts/' + host + '/cargo', 'cache/targets/' + host,
                     'logs/' + host, 'artifacts/' + host]:
            directory(root / name, 0o2770)
        config = root / 'cache/hosts' / host / 'cargo/config.toml'
        config.write_text('[source.crates-io]\nreplace-with = "rsproxy-sparse"\n'
                          '[source.rsproxy-sparse]\nregistry = "sparse+https://rsproxy.cn/index/"\n'
                          '[net]\ngit-fetch-with-cli = true\nretry = 3\n')
        os.chown(config, -1, 49920)
        config.chmod(0o640)
    print('Managed NFS directories and Cargo mirrors prepared for build group 49920')


if __name__ == '__main__':
    main()
