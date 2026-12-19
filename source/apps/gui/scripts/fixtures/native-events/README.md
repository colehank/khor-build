# Native event ownership fixture

`check-native-events.mjs` mounts the production `api.ts::hear` in React and uses the installed, locked `@tauri-apps/api` 2.12.5 event/core modules. It does not replace `listen`, `unregisterListener`, callback storage, or Promise handling. Only native IPC delivery is controlled, so registration eval and invoke acknowledgement can arrive in either order. The same order was observed in the real iOS quality App (Q043).

The small `tauri-2.12.7` source snapshot is third-party Tauri code, Copyright Tauri Programme within The Commons Conservancy, dual licensed MIT OR Apache-2.0. Both original license files are included. It is extracted from the original `tauri` 2.12.7 crate, checksum `30fbfbb9dc9a2697b0e96d909ddc295fb18d2d82a58ed542ab8d9eba2edbe6da`, which matches this repository's Cargo.lock. The five source files were compared byte for byte with that crate. Original locations:

- `core.js`: [scripts/core.js](https://github.com/tauri-apps/tauri/blob/tauri-v2.12.7/crates/tauri/scripts/core.js), SHA256 `71056442a732cca1f03572ccae96d68e16104c3a591c64de9618cd304e063070`.
- `event-mod.rs`: [src/event/mod.rs](https://github.com/tauri-apps/tauri/blob/tauri-v2.12.7/crates/tauri/src/event/mod.rs), SHA256 `dad05d91113bb2c932318db93a2dcf534d995c49039cd24cc66463690c82d6d3`.
- `event-init.js`: [src/event/init.js](https://github.com/tauri-apps/tauri/blob/tauri-v2.12.7/crates/tauri/src/event/init.js), SHA256 `8946488895cc9879f2bf8fee98be454d0f21949b946c264b47d2a2fc84eb1df0`.

`runtime.mjs` verifies those hashes, mechanically extracts the actual Rust format-string bodies, collapses Rust's doubled braces, and supplies test event/id/target/handler values. It supplies the core runtime's `ios`/`http` template values. CI needs no Cargo cache, Rust compilation, or download. In 2.12.7 the generated unlisten code guards a missing listener before unregistering its callback, and `event.js` routes through `__TAURI_EVENT_PLUGIN_INTERNALS__.unregisterListener` supplied by `event-init.js`; none of that cleanup can be made favorable by substituting a no-op engine.

The SDK version/hash check and the real core runtime form the compatibility contract for the adapter's cleanup path (`unregisterListener` → generated unlisten → `__TAURI_INTERNALS__.unregisterCallback`). Review this boundary and refresh these tests deliberately when upgrading Tauri. A missing cleanup primitive must fail before allocating a listener rather than falling back to an unsafe cleanup.

Run from the repository root:

```
node apps/gui/scripts/check-native-events.mjs
```

The fixture uses Chrome and WebKit via existing `playwright-core` dependencies. `PLAYWRIGHT_BROWSERS_PATH`, `PLAYWRIGHT_CHROMIUM_CHANNEL`, `NATIVE_EVENTS_PORT` (default 23843), `NATIVE_EVENTS_CHECK_DIR`, and `NATIVE_EVENTS_SCENARIOS` allow isolated verification. It touches no installed Khor App, native services, user files, or HOME. Each case gets a fresh document; successful unlisten is acknowledged only after the controlled native listener has actually been removed. A deliberately rejected unlisten must leave that resource visible and produce a diagnostic while releasing the JS business callback.


`check-native-helpers.mjs` uses the same genuine runtime and locked SDK for
production `onPageWord`, `onQuitRequested`, `onFullscreen`, `onWindowDrop` and
`listenNativeDragDrop`. It verifies exact Any/Window/Webview targets, tab
filtering and readiness, in-flight fullscreen queries, `CloseRequestedEvent`
prevention and owner-checked async destruction, all four `PhysicalPosition`
drag payloads, partial-admission rollback and refused native cleanup. A genuine
SDK drag listener is a separate payload-shape control. Native IPC answers remain
controlled; these browser checks do not claim an actual OS drag/window-close or
Rust listener-heap audit. `runtime.mjs` also pins window/webview/dpi source hashes;
upgrades must recheck their public helper semantics.

```
node apps/gui/scripts/check-native-helpers.mjs
```

The helper runner uses `NATIVE_HELPERS_PORT` (default 23844),
`NATIVE_HELPERS_CHECK_DIR` and `NATIVE_HELPERS_SCENARIOS` for isolation; browser
selection/cache use the same environment settings as the hear runner. All helper
production files, test sources, Cargo/package locks and SDK modules are
fingerprinted before/after each run. Invalid selectors and contract failures are
rejected before allocating a fixture or output directory.

The drag regression also pins Tauri 2.12.7's native delivery predicates:
`manager-window.rs` (upstream `src/manager/window.rs`, SHA256
`01afc333b4d626650a3e23cd526018bb6dd01e7dab8b45680b9f99404dc63b25`) and
`manager-webview.rs` (`src/manager/webview.rs`, SHA256
`3bfb8bba5dbd61d08ec5ff4ce2fa882997df78666b840a8f13b30aea2c2e7381`).
These files come from the same release tag as the existing snapshot and retain
the same third-party licenses. `emitNative` applies their labeled/window/webview
recipient predicates, then uses the genuine JS dispatcher. Opening a browser
child changes main-window delivery from a broad label to Window/WebviewWindow;
the App must receive one drop on either route and none for a website's label.
This is a native-protocol regression, not a claim of physical Finder interaction.
