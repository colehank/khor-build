# Fleet build network

Turing is the Linux cluster's outbound gateway. Hinton has no working external
DNS, and Lecun's external connections fail. Mirrors alone do not supply network
access; GitHub runners also need HTTPS for receiving jobs and uploading results.

A separate Squid instance on Turing listens only on `127.0.0.1:17891`. It uses
Turing's direct egress, which passed the GitHub API probe. The existing Squid
configuration and Clash service are retained. The build proxy allows ports 80
and 443, denies other ports, and does not intercept TLS or retain access logs.

Hinton and Lecun each run `khor-build-egress.service`: SSH forwards their
`127.0.0.1:17890` to the gateway over `192.168.10.103`. A dedicated SSH key is
restricted to forwarding to the gateway port, with no remote shell. Host keys
are pinned. systemd starts the tunnels at boot and reconnects after failure;
SSH keepalives detect a lost connection. The runner UID cannot change the units
or read the operator's tunnel key.

The rented Mac uses its own direct HTTPS connection and GitHub SSH on port 443.
A repository-scoped read-only deploy key authenticates source fetches. An optional
loopback proxy can be supplied by Turing through `khor-build-mac-egress.service`;
it is a staging fallback, not the primary Mac build route. Its dedicated key
permits only the configured listening ports and has no shell access.

## Builder dependency settings

| Tool | Source |
| --- | --- |
| Rustup | `https://rsproxy.cn`, update root `/rustup` |
| Cargo | `sparse+https://rsproxy.cn/index/`, package checksums from Cargo.lock retained |
| npm | `https://registry.npmmirror.com` |
| pip | `https://mirrors.aliyun.com/pypi/simple/` |
| GitHub actions and source | Official GitHub; Linux offline hosts use the Turing proxy/tunnel, Mac uses direct egress |

These settings apply to the dedicated build environment. TLS verification stays
on. The Tsinghua PyPI mirror returned HTTP 403 from the rented Mac, so it is not
used. Rustup, npm and PyPI mirror probes succeeded. There is no silent fallback
that removes TLS or lockfile checks.

Large pinned runner/SDK archives are downloaded once, SHA256 verified, and staged
under the shared T1 `khor-build/cache/downloads` directory. Per-host Cargo,
Rustup, npm, pip and Actions tool caches stay under `cache/hosts/<host>`; compiled
targets stay under `cache/targets/<host>`. Caches consume the existing shared
storage budget, rather than a new allocation per mirror. This is an online
cached build system: a fully disconnected cold build is not promised.

## Verification and failure handling

The signed host `probe` operation kills the gateway/tunnel's main process,
checks that systemd replaces it, then requests GitHub, the Cargo index and PyPI
through the configured proxy. Turing, Hinton and Lecun passed this recovery test
on 2026-12-18. The probe refuses to run while that host's runner service is active.

Turing is currently a single point of failure. If it or the LAN fails, private
runners cannot receive jobs reliably; keep the affected execution roles on
GitHub-hosted runners until network and actual build validation pass. Shared
files do not replace a live Actions control connection. An already dispatched
job is not silently duplicated on another runner.

The NFS export does not support POSIX ACLs. `prepare_nfs.py`, run as the directory
owner after a fresh SSH login, grants the dedicated build group access only to
managed build directories. It does not change the personal home or sibling data.
