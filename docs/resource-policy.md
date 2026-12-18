# Fleet resource enforcement

These limits apply to the whole isolated runner process tree, including Cargo
children, linkers and tests. Cargo jobs/test threads are additional scheduling
settings; they do not establish a kernel CPU or memory limit.

| Host | CPU time equivalents | Memory | Cargo jobs / test threads | Enforcement |
| --- | ---: | ---: | ---: | --- |
| Turing | 32 | 64 GiB | 24 / 8 | cgroup-v1 CPU quota and resident/page-cache limit |
| Hinton | 8 | 24 GiB | 6 / 4 | same |
| Lecun | 4 | 12 GiB | 3 / 2 | same |
| New M4 Mac | 4 | 6 GiB | 3 / 2 | sampled soft CPU/RSS supervisor |
| Windows | 6 | 16 GiB | 4 / 2 | Job Object CPU hard cap and aggregate private-commit limit |

The Linux `khor-linux-runtime` pool includes all three Linux workers; GitHub
selects an available member and the root hook applies that member's own card.
Generic Linux/frontend jobs keep the hosted Ubuntu 24.04 environment because
the science machines run Ubuntu 20.04.

Every host admits one heavy job. Linux's top-level `khorbuild.slice` and runner
have CPUShares=128 and Nice=10. CPU shares give the build less weight under
contention and allow it to consume idle cycles **up to its fixed quota**. Windows
uses a below-normal job priority and a CPU rate derived from its logical CPU
count. Mac workers have nice=10 and sampled throttling. These mechanisms do not
increase the hard/soft ceiling when a host becomes idle.

Memory metrics differ by OS. Linux's cgroup-v1 resident/cache limit does not
include a separate swap guarantee. Windows private commit is not RSS. Mac sums
RSS, can count shared pages repeatedly, and permits sampling overshoot. A Mac
soft limit must never be described as kernel isolation.

Each root-controlled installation records its policy hash. The job-start hook
verifies a signed owner-origin source ticket, actual resource limits, and a fresh
root-controlled supervisor/storage report. Completion also checks the source
checkout SHA. Receipts retain service-lifetime peak semantics; a lifetime peak
is not presented as a newly reset per-job measurement.

## Storage

Linux keeps persistent work/caches on T1. Runtime image/lease test state uses
local `/tmp` in the systemd PrivateTmp namespace: the runtime deliberately
rejects network filesystems. Official pinned action bundles are staged once in
root-owned read-only infrastructure storage to avoid repeated archive downloads.

Linux uses a combined 1 TiB **sampled soft budget** on T1, with 64 GiB free on T1
and 4 GiB root-infrastructure reserve. The export has root squash and no POSIX
ACL support. The meter counts operator-readable files plus worker-private cache
subtrees, and rejects incomplete scans. Stale reports stop admission/runners.

Windows uses an expanding 110000 MiB VHD on E:, with 120000000000 bytes as the
combined managed budget. The root monitor counts the VHD file, controller,
Windows SDK/VS installer directories outside the VHD, and a conservative 1 GiB
allowance for shared installer metadata. It checks every 60 seconds and keeps
128 GiB free on the host E: and 20 GiB on C:. The overall budget is sampled; the
VHD capacity itself is fixed. No friend-owned directories are deleted to make
space. Service jobs run without an interactive desktop; native desktop UI
acceptance remains on an appropriate interactive/hosted executor.

## Proposed elastic admission (not enabled)

Keep separate normal budgets, idle ceilings and host reserves in machine cards.
CPU can borrow above a normal budget only after an owner-approved idle ceiling
is recorded. Use sustained load/pressure and hysteresis rather than changing
quotas for every transient reading. Low scheduling weight already yields idle
cycles within today's ceilings.

At job admission, memory can be selected as the smaller of the approved ceiling
and available memory minus the host reserve. Reject/queue a job that cannot fit
its known requirement. Do not abruptly lower a running job's hard memory limit
when another workload appears: this can force reclaim/allocation failure/OOM.
Disk budgets remain fixed. Raising parallelism also needs measured memory and
I/O headroom; CPU idleness alone is insufficient.

## Evidence on 2026-12-18

The new M4 completed actual `khor-runtime` compilation/tests and artifact relay:
[Khor origin run](https://github.com/colehank/khor/actions/runs/50250713395)
(attempt 11), [executor run](https://github.com/colehank/khor-build/actions/runs/50274266357).
Linux kernel probes established CPU limits, child inheritance, no cgroup writes
and rejection of a second slot. All three also passed actual runtime compilation,
tests and proof uploads in [executor run](https://github.com/colehank/khor-build/actions/runs/50296619369)
(the Windows job failed checkout in that earlier run).
Windows reduced-cap tests established non-admin execution, descendant inheritance,
96 MiB allocation rejection and about 0.51 CPU usage under a 0.5 CPU cap. Full
runner registration and actual Windows compilation/tests/proof upload passed in
[executor run](https://github.com/colehank/khor-build/actions/runs/50298442895).
The restricted service token uses Git-bundled SSH for source transport; native
Windows OpenSSH exits before connecting under that token.
