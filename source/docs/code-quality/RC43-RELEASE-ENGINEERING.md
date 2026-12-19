# RC43 release engineering

2026-12-13. This document records interfaces and outstanding evidence. Static checks do not qualify an installation or a release.

## Candidate installation before merge

Run Quality on the PR, then independently dispatch desktop preflight at the exact same source SHA/branch:

```sh
gh workflow run release.yml --repo colehank/khor --ref <candidate-branch> -f scope=desktop -f signed=false
```

`scope=desktop` is accepted only for manual dispatch on a branch ref; using a tag ref is rejected before release identity resolution. It builds one frontend and one agent runtime per target, then builds and installs macOS arm64/x86_64 PKG, Linux x86_64/aarch64 DEB and Windows x86_64 MSI packages on isolated hosted runners. Existing installer checks and artifact receipts remain in place. It omits the separate CLI-only matrix, duplicate Quality, iOS archive, Apple submission/notarization and publication. It rejects `signed=true` before building. Tags always execute the full original release graph, including Quality, signing, notarization, ten product artifacts and distribution. Do not use a tag for preflight.

Download for offline acceptance, preserving the source run and receipt:

```sh
gh run download <preflight-run> --repo colehank/khor --name mac-build-khor-macos-arm64 --dir <evidence>/mac-arm64
gh run download <preflight-run> --repo colehank/khor --name khor-windows-x86_64-app --dir <evidence>/windows
```

macOS PKG is unsigned and unnotarized in this mode; its runner installation proof does not establish Gatekeeper acceptance. Windows MSI and Mac PKG files, provenance receipts, and installer proof artifacts are retained for 14 days. Download them promptly. A failed install still retains the already uploaded Mac package or Windows package for diagnosis. Linux product upload follows successful install and receipt verification.

Manual GUI interaction and actual upgrade/rollback must still be performed in an isolated installation using the same source package. The automated installer probe is not a multiwindow update rehearsal. The existing native mac-updates tests remain required. Signed formal artifacts require the later complete release run. iPhone physical-device preflight remains separate; this mode does not produce an iOS test build.

## Stable main check

Read-only audit on 2026-12-13: `GET repos/colehank/khor/branches/main/protection` returned 404 (unprotected); repository rulesets listed only the active immutable release-tag rule. No settings were changed.

Proposed required GitHub Actions context: **Quality gate**, observed on a new PR after this workflow change is present. The stable aggregate requires every full-suite dependency to succeed, except the intentionally dispatch-only `dsh-integration`. Release-internal frontend reuse additionally permits the two frontend checks supplied by the release parent. Failed, cancelled or unexpectedly skipped jobs fail the aggregate. Focused manual suites or a focused interaction_scope emit the separate **Focused quality checks** context. Selected failures still fail that context; expected unselected skips permit diagnostic success. Focused success never emits or overwrites Quality gate. The aggregate reads all declared workflow job IDs and fails if any is omitted from its needs; regression tests cover future added jobs. PR triggers have no path filter, including documentation-only PRs. Push retains its existing docs filter; therefore do not depend on a docs-only push to emit this context.

Before changing protection, save the original protection/ruleset JSON. Configure strict up-to-date PR checks with the observed `Quality gate` context and GitHub Actions app identity (use the actual check-run app ID), require a PR, then read back the effective rule. Verify in a disposable PR that a named failing dependency makes the aggregate fail and prevents merging, and that the complete green run permits proceeding. Do not merge the test PR. Do not add the focused dispatch workflow, release candidate, or intentional skipped jobs as required checks. Merge queue is not currently configured; enabling it requires adding and validating the `merge_group` trigger first.

```sh
gh api repos/colehank/khor/branches/main/protection
gh api repos/colehank/khor/rulesets
gh api repos/colehank/khor/commits/<pr-head>/check-runs --jq '.check_runs[] | {name,conclusion,app_id:.app.id,head_sha}'
```

## Linux tmux

Original failure evidence: run 48988408248, `additional-tmux-baseline.log` and `additional-tmux-candidate.log`, line 181: `adaptor::tmux::tests::a_real_server_gives_the_two_words_it_can` failed `unmapped` 3 vs 0 in both baseline and candidate. The prior native reader batch 48987267405 retained ten tmux failures. Separately the runtime evidence records the long colored history cap/carry failure on tmux 3.0a and 3.4. These are actual failures, not flaky passes.

The scoped commits from the separate runtime branch are 0995e311f (history marker framing, pane creation history-limit and color-at-next-number assertion) and cbfdf5bc0 (versioned quoted pane rows, exact unquoting, multiline metadata and malformed-row isolation). They modify only `crates/node/src/adaptor/tmux.rs`; resident architecture changes were not imported. Raw frozen 3.0a and 3.4 output fixtures test the quoted parser. No global unescape of captured user text is performed.

The key integration checks two distinct protocol boundaries. Khor sends `ESC[27;2;13~` for Shift+Enter and `CR` for ordinary Enter into its host in every case. Upstream tmux 3.4's [input-keys.c](https://raw.githubusercontent.com/tmux/tmux/3.4/input-keys.c) transcodes modified Enter to `ESC[13;2u` and has no `extended-keys-format` option. In tmux 3.5+, [that option](https://raw.githubusercontent.com/tmux/tmux/3.5/options-table.c) defaults to `xterm`, emitting `ESC[27;2;13~`; explicit `csi-u` emits `ESC[13;2u`. Both encode key code 13 with Shift modifier 2, while unmodified Enter remains one CR. The fixture asserts each exact expected output independently, including an extra private-server `csi-u` pass on 3.5+. It does not accept arbitrary encodings or bare CR for Shift+Enter. This establishes key identity through tmux, not whether a particular vendor program binds the key to a newline; vendor continuation acceptance remains separate.

Quality now runs all tmux unit tests and four real-terminal integration suites after its existing native compilation. To reproduce an exact original failure first, then extend:

```sh
tmux -V
cargo test --locked -p khor-node --lib adaptor::tmux::tests::a_real_server_gives_the_two_words_it_can -- --exact --nocapture --test-threads=1
cargo test --locked -p khor-node --lib adaptor::tmux::tests::a_long_coloured_history_is_capped_and_its_colours_carried -- --exact --nocapture --test-threads=1
cargo test --locked -p khor-node --lib adaptor::tmux::tests -- --nocapture --test-threads=1
cargo test --locked -p khor-node --test host_shell_tmux --test host_tmux_attach --test tmux_extkeys --test tmux_mouse -- --nocapture --test-threads=1
```

Require installed tmux before testing: the existing tests return early without it. Ubuntu 24.04 provides the current-tool case; an isolated pinned 3.0a run of parser/history cases is additional compatibility evidence. Copy-mode prompt navigation requires 3.4; a 3.0a limitation must remain explicit. No old runtime launcher/nonce should be resubmitted. This candidate still needs actual native results; local work was source-only.

## Timing and failed stages

Use the read-only collector once after a run, without polling or reading sensitive log bodies:

```sh
python3 scripts/ci-timing.py --repo colehank/khor --run <run-id> --output <evidence>/timing.json
```

It paginates all latest job attempts, records source/run/attempt, wall duration, each job and step duration and first failing step. The initial job offset includes dependency waiting and queue time; queue_seconds separately measures job.created_at to started_at. Retained earlier-attempt jobs can have reset created_at newer than started_at; those queue values remain unknown with an anomaly flag. Missing or negative skipped timestamps remain unknown. Apple processing must also be read from its independent receipt. Use `gh run view <run> --repo colehank/khor --job <job> --log-failed` only for the selected failure. Failed/cancelled/timed-out jobs carry a suggested job-and-dependents retry command, never executed by the collector. Check original artifacts/source identity and recover existing notary/upload requests before accepting that scope. Do not repeat a successful build to obtain a log.

RC42 run 48894765354 completed successfully; API wall time was **16,367 seconds (4h32m47s)** including dependency waits and distribution. Latest job durations:

| Stage | RC42 seconds |
| --- | ---: |
| Frontend build | 376 |
| Mac arm64 package/install | 5,700 |
| Mac x86_64 package/install | 6,063 |
| Windows package | 4,871 |
| Windows installed App | 130 |
| iOS archive | 4,446 |
| Mac notarization arm64 / x86_64 | 93 / 170 |
| TestFlight upload/processing step job | 368 |
| Updater publication job | 116 |
| GitHub publication job | 138 |

The aggregate is not the sum of parallel jobs. The normal tagged RC graph now separates the five target agent-runtime jobs and gives Mac and Windows packages only their matching runtime dependency. Linux packages depend only on Linux runtimes, and the standalone native matrix no longer waits for the Windows runtime. Target artifacts and verification remain single-build and unchanged.

Each Mac architecture now has its own package → submit → notarize chain through mac-platform.yml. RC42 arm64 package completed at **00:55:50 UTC**, but its submit job could not start until **01:31:41 UTC**, after Intel completed at 01:31:38: a measured **2,151s (35m51s)** delay. The new dependency graph removes that cross-architecture wait and its failure coupling while still requiring both chains before the final candidate. The next old arm64 wait (its submit finished 01:32:14, notarize started 01:32:36) also disappears. RC42 target runtimes completed within 17s of one another; splitting them is principally failure and queue isolation, not a large measured runtime saving. The standalone matrix still has a four-runtime barrier; Linux's two-package matrix retains a two-runtime barrier. Their small historical runtime differences do not justify another workflow extraction in this change.

Desktop preflight additionally removes redundant full Quality, iOS and standalone CLI builds from the installation iteration; it preserves frontend, target runtime, package compilation and installer checks. No full-release wall-time gain is claimed before a real new run. Existing standalone Mac CLI builds remain separate: the App's CLI uses a sidecar whereas the standalone artifact embeds its host, so reusing those bytes without proving the different packaging contract would remove coverage. RC43 timings and before/after same-source results must be filled from the real run before concluding P2-03/04. RC42 had an invalid skipped-job timestamp; the collector preserves it as unknown. Signing/build and upload/processing share some existing steps, so their internal durations cannot be separated from these API timestamps alone.
