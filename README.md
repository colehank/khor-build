# Khor build control

Public build and validation workflows for [Khor](https://github.com/colehank/khor).
Product code stays in the product repository; this repository contains build
drivers and workflow definitions. Logs, artifacts and uploaded source snapshots
are public. Keep credentials and user state out of them.

## Runner status

| Machine | Current state | Intended role |
| --- | --- | --- |
| Existing z13/macserver | Registered legacy runner `khor-mac-mini-m4`, labels `khor-mac-mini`, `khor-dev` | Existing Mac development and native acceptance |
| Turing, Hinton, Lecun | Kernel resource caps and actual Actions runtime compilation/tests passed | Linux x64 builds and tests |
| New rented Mac (z9) | Runtime and all five native/simulator checks passed on the actual M4 | macOS ARM64 runtime, native checks and iOS simulator validation |
| Friend's Windows machine | Isolated service account; kernel probes and actual Actions runtime build passed | Windows x64 headless builds |
| GitHub-hosted machines | Available through explicit workflow routing | Intel Mac, ARM Linux, clean-environment checks and external PR validation |

The existing Mac runner is a different machine from the new rented Mac. Its
paths, service configuration and admission guard are unchanged. See the
[legacy Mac instructions](docs/legacy-macserver.md) before operating that runner.
The new fleet has independent accounts, services and host-slot locks. See
[resource enforcement](docs/resource-policy.md) and the [machine cards](docs/machines/profiles.json).
Desktop UI acceptance remains on an appropriate interactive/hosted executor.

## Supported workflow entrypoints

| Workflow | Purpose |
| --- | --- |
| [`fleet.yml`](.github/workflows/fleet.yml) | Verify signed source requests, execute the reusable Quality/unsigned release DAG, and return build artifacts |
| [`development.yml`](.github/workflows/development.yml) | Prepare source-only snapshots and run the existing development driver |
| [`native.yml`](.github/workflows/native.yml) | Pinned-source native acceptance on the legacy Mac |
| [`agent-integration.yml`](.github/workflows/agent-integration.yml) | Agent protocol and backend checks on hosted machines |
| [`source-format.yml`](.github/workflows/source-format.yml) | Format bounded source edits without a product build |
| [`developer-lab.yml`](.github/workflows/developer-lab.yml) | Developer Lab build and verification |
| [`developer-lab-local.yml`](.github/workflows/developer-lab-local.yml) | Verify the local Lab builder in a hosted environment |
| [`lab-preview.yml`](.github/workflows/lab-preview.yml) | Static Lab preview and browser checks |
| [`browser-regression.yml`](.github/workflows/browser-regression.yml) | Pinned-source browser regression checks |
| [`worker-smoke.yml`](.github/workflows/worker-smoke.yml) | Legacy runner toolchain and admission-guard smoke check |
| [`worker-storage.yml`](.github/workflows/worker-storage.yml) | Inspect the legacy worker's owned cache |

Workflow filenames remain stable for existing callers. The native entrypoint
still uses `scripts/webkit-loopback.swift`; that shared helper is retained.
One-off diagnostics and artifact-transfer workflows are indexed in
[the retirement record](docs/retired-workflows.md), with recovery instructions.

## Dispatch and source handling

The fleet entrypoint uses `workflow_dispatch` and verifies a signed request bound
to the source revision, source run attempt and executor revision. The source
bridge admits only owner-origin builds and same-repository owner PRs. Other
legacy entrypoints retain their existing repository-write permission boundary.
Production automatic routing is enabled for owner-origin Quality and unsigned
release builds after Khor PR55 passed complete required Quality and merged.
Runtime jobs use Turing as the primary Linux worker, the new M4 for macOS, and
the isolated Windows worker. Hinton and Lecun remain constrained standbys;
other Linux/frontend jobs retain hosted execution. The dedicated M4 also executes
`mac-icon`, `mac-updates`, macOS session-execution, `ios-native-ui`, and
`ios-terminal-keyboard`. All five completed on the actual isolated worker in
[the expanded routing verification](https://github.com/colehank/khor-build/actions/runs/50438701061),
including real simulator clipboard input. This is automated validation; visual
acceptance still requires a person. Windows desktop UI remains hosted.
[Initial production Quality verification](https://github.com/colehank/khor/actions/runs/50305331952)
covered the runtime routing merged in Khor PR55. The
[expanded Source Quality verification](https://github.com/colehank/khor/actions/runs/50438627354)
also covers the five native/simulator Mac checks and the returned artifact gate.

New private runners enforce owner-authorized source revisions at job admission;
external PRs stay on GitHub-hosted machines. Build-repository fork workflow
approval is configured for all outside collaborators. An author check in
PR-editable YAML alone is not the policy boundary.

Legacy source snapshot inputs use a parentless commit whose complete source tree is below
`source/`. The hosted preparation step validates its identity and materializes a
separate checkout. Source workflow files therefore do not become control
workflows, and checkout credentials are not forwarded to the worker.

Keep receipts binding the requested source, source tree, transport snapshot and
materialized build commit. Retire a temporary snapshot branch only after its
request has finished and its current SHA still matches the receipt. Never delete
an input used by an active or queued run. Existing source/Lab artifacts retain
their configured three-day lifetime; evidence retains its seven-day lifetime.

Production signing and releases stay on their existing trusted GitHub-hosted
path. Development-worker caches and receipts are not release attestations.
