# Retired diagnostic entrypoints · 2026-12-18

These one-off diagnostics are removed from the default branch's active workflow
directory. Their original files remain in Git history at
`a56361542ef4762f3768f9aa479afb39762d9e4e`. Existing run records and artifacts are
not deleted. Archived workflow registrations may be disabled in Actions to keep
the active entrypoint list focused.

| Retired workflow | Original purpose |
| --- | --- |
| `asset-fetch-probe.yml` | Diagnose release-asset download redirects |
| `lab-artifact-transport.yml` | Copy a diagnostic artifact into a temporary Git branch |
| `lab-browser-probe.yml` | Probe a previously built Lab's list scrolling |
| `lab-history-reader.yml` | Build a diagnostic Lab history reader |
| `provenance-probe.yml` | Diagnose synthetic-fixture filesystem timestamps |
| `webkit-loopback.yml` | Compare native WebKit loopback routing fixtures |
| `webkit-native.yml` | Compare two pinned WebKit fixture revisions |

Their otherwise-unreferenced helpers are also retired:

- `scripts/asset-fetch-probe.py`
- `scripts/provenance-probe.py`
- `scripts/webkit-loopback.py`
- `diagnostics/probe-list-scroll.mjs`

`scripts/webkit-loopback.swift` remains because `native.yml` packages it and
`native.sh` executes it. All other retained workflow and driver files are
unchanged by this cleanup. Reference checks found no callers of the retired
workflow names in the product repository's current `main` scripts, workflows or
documentation.

The queued development run `47900551029` uses the separate immutable control
commit `5f02ca19e05e1901543f501e2477e4e49b3d9cfc`. Its workflow registration,
control branch and potential source snapshot remain in place. It is not
cancelled or re-dispatched by this cleanup.

To inspect an original workflow:

```sh
git show a56361542ef4762f3768f9aa479afb39762d9e4e:.github/workflows/asset-fetch-probe.yml
```

If a diagnostic is needed again, restore its workflow and required helper from
that commit in a reviewed change, then explicitly re-enable its Actions
registration. Restoring a file alone does not re-enable a disabled workflow.
Preserve the original request, source SHA and evidence rather than treating a
new run as a continuation of an old run.
