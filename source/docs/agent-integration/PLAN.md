# Agent integration — 2026-12-07

The owner authorizes implementation: on opening Khor, discover installed coding agents and their sessions; view and, where supported, adopt existing non-Khor sessions; create TUI or richly rendered GUI sessions. Prefer maintained upstream adapters and reusable discovery libraries over new vendor protocol bridges. Main integration, release and production-session mutations are separate from feature implementation.

## Contract

- Installation, stored history, a live writer, terminal ownership and writable control are distinct facts. Configuration leftovers do not prove installation; a transcript does not prove liveness.
- ACP-native/registry agents use the shared client. Query advertised capabilities before list/load/read/control. Unsupported, unavailable, empty and authentication-required are distinct results.
- External observation never resumes or stops its writer. Read-only following uses `_session/read` only when advertised; terminal attachment requires an actual attachable host. Adoption preserves provider/session identity and requires the appropriate control handoff; it must not silently create a second writer.
- GUI rendering preserves structured messages, tool actions and results, diffs, resources/attachments, plans, permissions/questions and child sessions when the source provides them. Live delivery, read-only replay and reopened history share the presentation path. Source-only omissions stay explicit.
- Discovery uses cached metadata and background refresh. Do not launch every installed agent or parse every transcript during a list poll. Load bodies on demand and bound/cancel all reads.
- Unknown agents may be registered by command. TUI requires an interactive CLI; GUI requires ACP or another supported structured interface. Capabilities determine available actions.

## Implementation order

1. Extend the existing agent directory/launch catalog; qualify upstream Codex and Claude adapters and preserve explicit registrations. Evaluate the detection-only Rust library separately from rich history parsing.
2. Implement a bounded capability-qualified ACP read-only observer, cursor following and recovery, without granting terminal execution or starting a session.
3. Wire discovered sessions, observation and creation into the existing shared session/catalog UI and local Lab; preserve identity across observation/adoption/reopening.
4. Complete shared rich tool presentation and resource projection, including replay consistency, child references and source-provided location/state details.
5. Validate the provider capability matrix with isolated fake agents and read-only real-provider probes; test GUI with explicit fixture data. No prompts, approvals, kills or takeover against the owner's actual sessions.

## Acceptance

- Installed/absent/custom agent and missing adapter are distinguishable; saved registrations win.
- Codex and Claude external stored/running sessions can be listed and observed without a new provider session or a writer lock.
- Cursor success appends once; invalidation replaces atomically; cancellation/error retains the last successful view.
- Active external writers remain untouched; takeover is offered only through qualified existing control paths.
- TUI/GUI creation follows the selected target machine and installed agent capabilities.
- Tool title/icon/status, diffs, media, attachments and child relationships remain consistent across live and replay; user disclosure and reading position survive completion.
- Unsupported providers/features produce a useful explicit state, never an empty fake conversation.

## Validation cadence

Keep the existing live HMR Lab. During development run direct TypeScript checks and focused fixtures; Rust/backend compilation uses the authorized remote build workflow and a source-pinned receipt. Broad native/release matrices and main integration follow feature acceptance.
