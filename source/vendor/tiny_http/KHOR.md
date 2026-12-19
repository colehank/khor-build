# tiny_http 0.12.0: bounded cleanup and connection-reader reservations

Source: crates.io `tiny_http` 0.12.0, MIT OR Apache-2.0. Both license files are retained. The cached `.crate` archive SHA-256 was verified against the original Cargo.lock checksum:

`389915df6413a2e74fb181895f933386023c71110878cd0825588928e64cdc82`

Upstream revision recorded by the published crate: `212b1c45852fef2093dc1374875a9393c55eb4b9`. `UPSTREAM.json` records every copied original file hash. All 43 published source/manifests/tests/examples/benches/documentation/license files needed for this vendored copy are retained. Registry installation markers, CI files, and the upstream development Cargo.lock are omitted. No dependency versions or default features change.

## Patch

`src/util/equal_reader.rs::Drop` previously allocated a Vec as large as the unread Content-Length on each drain iteration. Rejecting a JSON body early therefore allowed the HTTP request destructor to allocate the attacker's declared remaining length. Cleanup now uses a fixed 8KiB stack buffer and takes the smaller of that buffer or the declared remainder. It still drains exactly the remainder and preserves original EOF/error/channel notification semantics. Three local unit tests cover arbitrary declared length, exact partial drain, and early EOF; the original two unit tests remain.

This patch bounds cleanup memory. It does **not** add a deadline, abort a slow connection, limit network bytes drained after a rejection, or change tiny_http's keep-alive behavior. Application JSON budgets live in crates/web/src/json_request.rs; raw upload limits remain with their existing handlers.

Remove the workspace patch and this directory when a published upstream release fixes cleanup allocation, then rerun the request-lifecycle and Web HTTP input tests against that release. Upstream master was also observed to retain the old allocation on 2026-10-25; do not replace this patch with an unverified upgrade.

## Verification

Lightweight source test (no dependency build):

```
rustc --edition=2018 --test vendor/tiny_http/src/util/equal_reader.rs -o /tmp/khor-tiny-http-cleanup-test
/tmp/khor-tiny-http-cleanup-test
```

Workspace validation uses `cargo test --locked -p khor-web --lib -j2 -- --test-threads=1`, with a built frontend available as required by crates/web/build.rs. No real user command is invoked by the loopback tests; their only accepted command is the static console catalog.

## Connection-reader reservation patch (RC44)

`src/util/task_pool.rs::spawn` formerly treated every notified-but-not-yet-awake waiter as free. During one accepted-connection burst, several tasks could reserve the same waiter. Once those readers entered persistent HTTP connections, the remaining queued connections had no reader and their first requests could wait indefinitely. The Windows installed launch trace showed the first lock-state OPTIONS never completing, concurrent other preflights succeeding, and the later fresh-connection retry completing immediately.

Under the existing `todo` mutex, `spawn` now subtracts queued reservations from `waiting_tasks`: it starts a connection reader only when `waiting_tasks <= todo.len()`. Newly started threads already own their initial connection task and are not idle waiters. A waiter increments its counter while holding the same mutex and decrements it before claiming a queued task. This preserves the mutex/condvar ordering and does not hold the mutex while reading a connection.

This pool runs **one task per accepted TCP connection**, not one thread per HTTP request (`src/lib.rs` accept loop; the task iterates `ClientConnection`). Idle readers are still reused. The existing minimum of four, excess-reader five-second idle timeout, worker registration, shutdown trigger and connection closure are unchanged. The upstream pool has no hard TCP-connection/thread ceiling; this patch adds no new limit and removes no existing limit. Khor's four window/web command workers and their handler admission limits are separate and unchanged. Existing consumers are the desktop loopback transport, dev bridge, web face, and their loopback test fixtures; a burst now uses the same connection-reader capacity that upstream already creates for staggered connections. It does not increase command-handler concurrency or bypass request/body/auth limits.

The workspace already uses `[patch.crates-io] tiny_http = { path = "vendor/tiny_http" }`; Cargo.lock has a path-package entry without registry source/checksum. This directory is not a Cargo source-replacement vendor directory and has no `.cargo-checksum.json`. `UPSTREAM.json` remains an immutable record of original upstream bytes (including task_pool.rs), not a hash of the modified patch. Both MIT and Apache-2.0 licenses and all manifests/version/features/dependencies remain unchanged.

Two deterministic unit regressions cover (1) eight persistent tasks submitted while holding the queue mutex, so the initial four waiters cannot wake between reservations, and (2) repeated completed tasks reusing the original four idle readers. The first test strands four connections with the old condition; the release guard also unblocks readers on assertion failure. No live network/user data is required. Remote commands:

```sh
cargo test --locked -p tiny_http --lib util::task_pool::tests -- --test-threads=1
cargo test --locked -p tiny_http --test promptness -- --test-threads=1
cargo test --locked -p tiny_http --test network -- --test-threads=1
```

These tests and the installed Windows cold/reopen comparison must run on the coordinator's remote workers; only rustfmt/diff/provenance checks were performed on the source-only development machine. Remove this reservation patch only after an upstream replacement proves the persistent-connection burst regression, in addition to the original bounded-cleanup tests.
