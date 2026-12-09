# Current Windows cold/hot resident acceptance

This frozen probe consumes the exact source packet and three real roles extracted from a qualified current MSI. It runs actual CLI, Node, PTY and ACP processes; it never replaces product functions or replies and never installs an MSI.

Before creating its executable workflow, create a new child control with the independently verified current producer's exact source/tree/snapshot/build commit, run ID, members with bytes/SHA256, three physical role SHA256s, and `observeResidentRoles: true` in `scripts/runtime-windows-msi-live-upgrade.json`. The old configuration and workflows in this preparation snapshot remain unchanged and must not be treated as current bindings.

The workflow must download `dev-source` and `windows-package-installed-test-package` from that one producer into `current-resident-frozen-source` and `current-resident-frozen-package` under RUNNER_TEMP, supply a unique RESIDENT_REQUEST_ID, and execute `python -B -S scripts/windows-current-resident-cold-hot.py` in a disposable official Windows runner. Source inputs must be the exact 3581-file 549a13b6b8452d6b359384b0d7c8f1933efc3150 tree 6c9b4c02902130447d45a242c6418853732e5312. Do not reuse old DEA/B5 image or source claims.

The original hot duplicate 30-second budget, six cold fixtures, two un-serialized launches, one-second observation, 420-second outer limit, real PTY/ACP/once-only assertions and native owned cleanup remain. The measured keeper is the Node's actual byte-verified private parent, and foreground clients remain separately recorded and cleaned. Exactly one client, one private keeper and one Node must remain alive; the losing client must exit zero. The original source and both native scripts, three-role helper, cleanup helper and all source input/role bytes must be bound in the final raw-evidence audit.

This probe qualifies only extracted-package cold/hot behavior after execution and independent evidence audit. Actual installed MSI upgrade/downgrade/uninstall, client Ctrl-C/close/detach, failed startup fallback, Busy, signing and resources remain separate required gates.
