# Isolated native update admission

Run on macOS26 with a logged-in WindowServer session, Xcode26, the candidate's Rust toolchain, Cargo dependencies/network and native WebKit. No frontend build, product install, signing, update download, account, credential or Khor store is used. The first build compiles the existing gui-core dependency graph and can take several minutes; reuse the same output target. Do not run on a source-only coordinator.

```sh
python3 apps/gui/scripts/native-update-admission-probe/run.py --out "$RUNNER_TEMP/update-admission"
```

The standalone Rust main runs a real `tauri::Builder`/Wry event loop on the main thread. `tauri::test::mock_context` supplies empty configuration/assets only; the runtime is **not MockRuntime**. Real WKWebViews navigate to owned static HTML through the registered `khor-update-probe://localhost/...` protocol; the empty asset provider is not used to serve these pages. The harness compiles verbatim production UpdateAdmission and the native-main settings helper, with the actual gui-core UpdateBlocker/UpdatePreparation and catalog. Window checkpoints receive targeted Tauri events and evaluate blocker arrays in their real WK documents. This surrogate checkpoint does not claim to test the production React lifecycle, installer or vendor login; those remain separate gates.

Covered: main containing a real browser child (and absent from Tauri webview_windows), settings routed to that same main, compatibility with a legacy standalone settings window, unclosed code: editor rejected without being closed, main unsaved-content blocker, actual unchanged five-second legacy-settings timeout, recovery after both failures, and permit-drop followed by another successful preparation. Reports retain each window's received count, precise failure and source/lock hashes. The probe does not grant a restart or install anything outside its process.

Negative controls modify owned **copies** only and must exit nonzero:

```sh
python3 apps/gui/scripts/native-update-admission-probe/run.py --out "$RUNNER_TEMP/update-admission" --legacy-window-enumeration
python3 apps/gui/scripts/native-update-admission-probe/run.py --out "$RUNNER_TEMP/update-admission" --legacy-settings-lookup
```

Use `--build-only` for remote compilation without launching windows. It is not a native acceptance result. Outputs and the generated Cargo project stay in the owned external evidence directory. Source-only validation is limited to Python/Rust syntax and API inspection; the native test must be run on the builder before counting P1-02 as passed.

The generated standalone manifest inherits the root workspace resolver and **all** root `[patch.*]` entries. Local patch paths are rebased to absolute checkout paths; git/version/features are preserved. Each run re-seeds Cargo.lock from the candidate, including a reused output directory after a failed build. Cargo may add the probe package; after building, every other resolved package's name/version/source must exist in the candidate lock before native execution is allowed. Receipts retain the root manifest hash, normalized patch map and both lock hashes. Product manifests and locks are never edited.

Source-only regression (Python3.11+, no Cargo process):

```sh
python3 apps/gui/scripts/native-update-admission-probe/check_manifest.py
```

It checks actual manifest generation with all repository patches, resolver inheritance, reused-lock reset, TOML field preservation, vendored iroh versus registry substitution, and dependency version drift. Native process timeouts preserve partial logs and a failed receipt; stale native reports are removed before each launch. These checks do not replace remote Rust compilation or native execution.

Startup waits for the real `PageLoadEvent::Finished` hook from all four views before any JavaScript evaluation. The hook is registered on Builder before setup creates windows and retains completed labels, so an early load cannot be missed. In Wry0.55.1, `did_commit_navigation` drains `pending_scripts` before Finished; evaluating earlier would queue only the script and drop its callback. The existing document.readyState checks still run after this native barrier. Production admission's five-second deadline is unchanged.

Native errors include a stage and window, loaded-window set, received checkpoint counts and callback errors. JavaScript dispatch, callback timeout and closed channel identify their view. Tauri2.11.5 `AnyLabel` targets match the registered `Webview` label even when its native parent owns another child; subsequent checkpoints therefore use the same native event route after load without navigating the documents. Reports retain setup failures too. This barrier/API review is source-only until the runner executes it.

The third runner attempt exposed a distinct startup cause: tauri-runtime-wry2.11.4 explicitly skips `with_url` for the literal `about:blank`. That sentinel creates the view without starting navigation, so no commit/Finished occurs and Wry retains its pending-script queue. The probe now uses a registered custom protocol with a real HTML response for each of the four URLs. It still requires Finished plus document.readyState=complete, and additionally checks the served document's marker; WK error/empty pages cannot satisfy it.

Both Started and Finished events and every owned protocol request are retained with view/URL. Diagnostics include native window visibility/size/child-view membership, event-loop Ready/Resumed/turn count/exit requests and actual process exit code, WebKit content-process termination (Tauri does not expose its underlying reason code), and a panic hook that writes phase/window/PID before preserving normal stderr. Stages are logged immediately, so a hang also leaves evidence in partial stderr. No navigation or admission assertion is skipped; source-only formatting and manifest checks still require the next real runner run for validation.
