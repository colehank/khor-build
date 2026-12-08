# ACP interaction review — 2026-12-08

Khor currently negotiates ACP **v1**, using the pinned Rust SDK3.5.0 and registry adapters Claude0.115.0 / Codex2.13.0. v2 is explicitly labelled **Preview** by the protocol. Supporting an adapter is different from enabling every optional capability it offers.

## Commands and completion

`available_commands_update` replaces the advertised slash-command list. Khor already receives this list and renders filtered candidates above the composer with keyboard selection. The textarea now exposes combobox/list-autocomplete semantics. Unknown typed command entries are ignored rather than incorrectly invoked as `/name`; choosing a candidate fills the input and does not execute it.

`@` is commonly file/context mention syntax; `$` can denote a skill in a particular agent. They are not interchangeable with standard slash commands. Khor must only offer skills from negotiated, understood command entries, and file suggestions must refer to the session execution machine, not the viewing phone. No hardcoded cross-agent command list or claim of native-TUI command parity is appropriate.

Source: [ACP v1 slash commands](https://agentclientprotocol.com/protocol/v1/slash-commands), [Codex adapter features](https://github.com/agentclientprotocol/codex-acp). The pinned package sources were inspected without executing either agent.

## Background terminals and subagents

v1 defines optional `subagent_update` and child-session message routing, gated by the client's `subagents` capability. Khor does **not** advertise this yet: its current host enforces parent-session IDs, so merely turning on the capability would reject child traffic. Correct integration needs child registration, per-child transcripts, request routing and parent-state aggregation. A tool named `exec` or `spawn` is not sufficient evidence that a process or subagent remains running.

The Claude adapter also publishes optional async-task lifecycle updates; v2 adds explicit terminal updates and background snapshots. Counts must be derived from identified lifecycle entities, with completion/removal/reconnect handling, and remain absent when unknown. Do not synthesize zero or parse counts from prose.

Source: [ACP v1 subagents](https://agentclientprotocol.com/protocol/v1/subagents), [v2 foreground/background lifecycle](https://agentclientprotocol.com/protocol/v2/prompt-lifecycle). These require a host integration increment, not just a composer badge.

## Input and configuration while running

The user's item 3 includes **all advertised session configuration while running**, not only follow-up messages: model, permission/mode, reasoning effort, fast mode and other understood option types. Do not disable these merely because a turn is active, queue them behind turn completion, or cancel the turn to apply them. Use the advertised option ID and values, not a hardcoded cross-agent list.

Rechecked against the official specifications on 2026-12-08: [v1 config options](https://agentclientprotocol.com/protocol/v1/session-config-options#setting-a-config-option) explicitly permits changes while generating; [legacy session modes](https://agentclientprotocol.com/protocol/v1/session-modes#setting-the-current-mode) does too. Prefer `session/set_config_option` when available. Its response replaces the **whole** option list, including dependent choices after a model switch. [v2 config options](https://agentclientprotocol.com/protocol/v2/session-config-options#setting-a-config-option) explicitly leaves application to current versus later work to the agent. An accepted setting must not be presented as proof that an already-issued model request changed. Read-only observations and child sessions without mutation rights remain read-only.

The existing Khor host already processes model/mode changes asynchronously while a prompt is running. The GUI's unconditional running/approval lock has been removed; read-only/disconnected sessions and an unconfirmed setting operation still disable changes. Values continue to follow correlated host/agent receipts, and rejection retains the previous value. A change is not a promise that an already-started model request changes retroactively.

Sources: [ACP config options](https://agentclientprotocol.com/protocol/v1/session-config-options), `crates/node/src/gui_host.rs` setting-control branches and `ChatView.tsx` confirmed settings owner.

Pinned adapter source inspection (no agent executed): [Claude0.115.0](https://github.com/agentclientprotocol/claude-agent-acp/blob/v0.115.0/src/v1/acp-agent.ts) serializes configuration changes separately and forwards model/mode changes to its live SDK query; model changes rebuild dependent options. [Codex2.13.0](https://github.com/agentclientprotocol/codex-acp/blob/v2.13.0/src/CodexAcpServer.ts) accepts advertised model/mode/effort/fast changes without a turn-idle guard and updates session option state. These source checks are not live acceptance of each runtime's effective-change timing. Verify that streaming, pending interactions and reading position survive accepted/rejected switches, with the returned complete configuration owning the UI.

Both official adapters implement the pre-standard `_session/steering` extension, advertised in **top-level** `InitializeResponse._meta.steering.supported`. Khor currently drops that top-level metadata and rejects another prompt while one is in flight. Immediate injection therefore remains **unimplemented**, not enabled by this UI change. Required work: preserve metadata; capability-gate the extension; correlate its result and actual user-message echo; retain input on failure/unknown outcome; handle `promptRequired` without cancelling or answering a pending permission. Avoid automatic retry after an ambiguous result.

Queueing should be explicitly labelled “send after this turn” unless an adapter guarantees an earlier boundary. A client queue must retain drafts across view switches, expose cancel/edit, and avoid dispatch after session ownership or connection changes. v1 has no universal “after the current tool call” delivery setting. v2 permits prompts during active work but changes acceptance/completion semantics; migrating it requires a separate host lifecycle change.

Sources: [Codex steering extension](https://github.com/agentclientprotocol/codex-acp/blob/main/docs/steering.md), [Claude example client](https://github.com/agentclientprotocol/claude-agent-acp/blob/main/examples/simple-client.ts), [ACP v2 prompt lifecycle](https://agentclientprotocol.com/protocol/v2/prompt-lifecycle).

Configuration requests and slash commands have different delivery contracts. [v1 slash commands](https://agentclientprotocol.com/protocol/v1/slash-commands) travel in regular `session/prompt` requests. [v2](https://agentclientprotocol.com/protocol/v2/prompt-lifecycle#prompts-during-active-work) allows prompts in `running` and `requires_action`, but insertion/processing may be deferred; it does not promise immediate execution of every command. [Codex2.13.0 steering](https://github.com/agentclientprotocol/codex-acp/blob/v2.13.0/docs/steering.md) specifically gives slash commands their own execution slot. Keep runtime configuration available on v1 without waiting for a v2 migration, and capability-gate follow-up delivery separately.

## Permission, choices and free text

`session/request_permission` answers an advertised option ID or cancellation. Arbitrary text cannot be added to that response. Extra instructions are a separate prompt/steer, subject to the above capability and pending-interaction lifecycle.

Structured questions use `elicitation/create`, already advertised and connected through Khor's `AgentInteraction`: enums, multiple selections, strings/numbers/booleans, review before submission, decline and cancel. “Other” free text is possible when the agent's schema includes that field; Khor must not send an unadvertised enum value. A numbered question delivered only as ordinary assistant prose cannot safely be reinterpreted as an elicitation.

Sources: [ACP elicitation](https://agentclientprotocol.com/protocol/v1/elicitation), [ACP tool permissions](https://agentclientprotocol.com/protocol/v1/tool-calls#requesting-permission). Current UI work does not claim steering, async counts or queueing are complete.
