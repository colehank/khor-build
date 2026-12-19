# Installed tool history comparison

Run `scripts/check-installed-readings.py --suite tool-wire` on an isolated
GitHub-hosted Windows runner with the same verified MSI, source, output and
legacy arguments as the rail suite. The launcher checks both installed binary
identities. The legacy fixture establishes an independent viewer device ID.
The source uses a new home, the bundled CLI and the synthetic read-only ACP
fixture. Both processes allow direct IP transport on this private runner.
Discovery stays off and the only configured relay is an unused loopback port.
The test pairs exactly two devices and checks every sync result.

The viewer reads through Tauri IPC. The source reads through the loopback
HTTP API. Both read the same preview ID and locator with the same source
cursor. Each side must report 260 tools in the original call order across at
least three pages in each direction. Reverse-order status changes must leave
the last original call as the latest. After appending a call, both sides
must still agree on the complete old snapshot and report 261 on the new one.

`installed-tool-wire.json` contains fixed numeric fields and booleans only.
Require `passed`, stage 8 and six successful checks (two transports for each
of three snapshots). Check launcher exit and uninstall separately. Run the
synthetic protocol and privacy tests with `node tool-wire.test.mjs`.
