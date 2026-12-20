# Fleet resource enforcement

These limits apply to the whole isolated runner process tree, including Cargo
children, linkers and tests. Cargo jobs/test threads are additional scheduling
settings; they do not establish a kernel CPU or memory limit.

| Host | CPU time equivalents | Memory | Cargo jobs / test threads | Enforcement |
| --- | ---: | ---: | ---: | --- |
| Turing | 32 | 64 GiB | 24 / 8 | cgroup-v1 CPU quota and resident/page-cache limit |
| Hinton | 8 | 24 GiB | 6 / 4 | same |
| Lecun | 4 | 12 GiB | 3 / 2 | same |
| New M4 Mac | 10 | 14 GiB | 6 / 4 | sampled soft CPU/kernel physical-footprint supervisor; host pressure |
| Windows | 6 | 16 GiB | 4 / 2 | Job Object CPU hard cap and aggregate private-commit limit |

Production currently selects Turing (`khor-linux-turing`) for Linux runtime
jobs so repeated builds reuse its warmed cache. Hinton and Lecun remain
constrained standbys. The shared `khor-linux-runtime` label exists on all three
but is not the current production selector; each host always retains its own
root-enforced card.
Generic Linux/frontend jobs keep the hosted Ubuntu 24.04 environment because
the science machines run Ubuntu 20.04.

Every host admits one heavy job. Linux's top-level `khorbuild.slice` and runner
have CPUShares=128 and Nice=10. CPU shares give the build less weight under
contention and allow it to consume idle cycles **up to its fixed quota**. Windows
uses a below-normal job priority and a CPU rate derived from its logical CPU
count. The dedicated Mac uses normal priority and an Interactive launchd process class,
with sampled CPU throttling. These mechanisms do not
increase the hard/soft ceiling when a host becomes idle.

The rented M4 is dedicated to Actions. The owner approved full use of its 10
logical CPUs and a 14 GiB sampled physical-footprint ceiling on 16 GiB RAM. This is a fixed
dedicated-host budget, not an enabled dynamic expansion controller.

Memory metrics differ by OS. Linux's cgroup-v1 resident/cache limit does not
include a separate swap guarantee. Windows private commit is not RSS. Mac sums
kernel-reported per-process physical footprints (`proc_pid_rusage`,
`ri_phys_footprint`); RSS remains diagnostic because repeated shared mappings
falsely exhausted even a 14 GiB RSS ceiling during CoreSimulator cold startup.
Per-process footprint totals are still sampled, not a unique whole-host physical
memory measurement. Sustained critical host memory pressure for five seconds
also stops only the build UID. Unknown/unreadable metrics fail closed. A Mac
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

The meter partitions traversal into four concurrent walks and subdivides a
subtree when a serial walk takes over 20 seconds. Incomplete subtotals are
discarded; files and directories are still counted in full. A single 240-second
deadline covers the owner scan, worker-private scan and publication. The next
scan is scheduled 30 seconds after completion, within the existing 300-second
report lifetime. Hardlinks crossing scan boundaries can be counted more than
once, so this remains a conservative sampled allocation budget.

A healthy report is published before a runner paused by the storage guard is
restarted. Only guard-owned pauses recover automatically. An explicit owner
stop or deployment cancels pending recovery; unknown scan failures and expired
or over-budget reports still stop admission. No filesystem quota or runner
CPU/memory ceiling is raised by this recovery mechanism.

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

All five workers passed actual `khor-runtime` compilation/tests in the same
[executor run](https://github.com/colehank/khor-build/actions/runs/50300958773).
All five proof artifacts returned to the
[Khor origin run](https://github.com/colehank/khor/actions/runs/50291129324)
(attempt 5), whose result job also passed.

Linux kernel probes established CPU limits, child inheritance, no cgroup writes
and rejection of a second slot. Windows reduced-cap probes established non-admin
execution, descendant inheritance, blocked breakaway, 96 MiB allocation rejection
and about 0.51 CPU usage under a 0.5 CPU cap. Windows additionally passed 2,000
restricted-worker reads while SYSTEM replaced the resource snapshot. Snapshot
sharing retries are bounded; persistent errors and stale reports still reject
admission. The restricted service uses Git-bundled SSH for source transport.

Production Quality verification is recorded in the
[Khor origin run](https://github.com/colehank/khor/actions/runs/50305331952).
Linux and Windows use the USTC Rust distribution mirror after its Rust 1.95
manifest checksum was compared with the official distribution. The other
package mirrors retain their configured TLS/checksum validation.

NFS small-file writeback made the first Linux runtime/update build slow; choosing
Turing initially avoids repeatedly warming three separate caches. A bounded
RAM temporary area is an optional proposal awaiting the owner's storage choice;
no local disk volume or RAM mount has been created. Persistent work and caches
remain on T1.
