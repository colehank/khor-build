# Khor build control

Public build and validation workflows for [Khor](https://github.com/colehank/khor).
Product code stays in the product repository; this repository contains build
drivers and workflow definitions. Logs, artifacts and uploaded source snapshots
are public. Keep credentials and user state out of them.

## Runner status

| Machine | Current state | Intended role |
| --- | --- | --- |
| Existing z13/macserver | Registered legacy runner `khor-mac-mini-m4`, labels `khor-mac-mini`, `khor-dev` | Existing Mac development and native acceptance |
| Turing, Hinton, Lecun | Shared T1 storage prepared; new runners not registered | Linux x64 builds and tests |
| New rented Mac (z9) | Connection prepared; new runner not registered | macOS ARM64 and iOS development |
| Friend's Windows machine | Connection prepared; new runner not registered | Windows x64 builds and installation checks |
| GitHub-hosted machines | Available through explicit workflow routing | Intel Mac, ARM Linux, clean-environment checks and external PR validation |

The existing Mac runner is a different machine from the new rented Mac. Its
paths, service configuration and admission guard are unchanged. See the
[legacy Mac instructions](docs/legacy-macserver.md) before operating that runner.
This cleanup does not install runners or migrate existing jobs to the five new
machines.

## Supported workflow entrypoints

| Workflow | Purpose |
| --- | --- |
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

The retained workflows use `workflow_dispatch`. Their present GitHub permission
boundary is repository write access; they do not yet enforce an owner-only
allowlist. Public product PRs do not automatically dispatch this repository.

The agreed policy for the new runner deployment is to allow only owner-authorized
source revisions on self-hosted machines and keep external PR execution on
GitHub-hosted machines. Enforce that policy, including fork-workflow approvals,
before enabling the new runners. An author check in PR-editable YAML alone is
not the policy boundary. This cleanup does not claim that deployment is complete.

Source-only inputs use a parentless commit whose complete source tree is below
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
