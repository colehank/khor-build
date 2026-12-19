# Importing agent sessions

Choose the machine that holds the original conversation. Its Khor installation
resolves the agent, reads the local profile, and starts any recovery process.
The import sidebar and `khor import` use the same catalog and admission checks.
Update the execution machine first. Older machines can return readable history
without sending the confirmation required for a writable import.

## Discover and preview

```sh
khor import --machine MacLab
khor import --machine MacLab --refresh codex-acp --agent codex-acp --json
khor import --machine MacLab --preview --agent codex-acp NATIVE_ID
```

Refresh updates one agent's local catalog. A plain list reads the snapshots.
The GUI can refresh detected agents automatically. Use the source details to
check the registration, adapter version, CLI, local history, authentication
and negotiated capabilities separately. A missing fact means unknown. A
desktop installation alone does not confirm access to its account or history.

For [DeepSeek Harness](https://deepseek.com/download/), Windows checks the
current user's installer registration and the files in its recorded location.
macOS checks the application bundle in the system or user Applications folder.
A moved or incomplete installation may show an unknown desktop state. The
[desktop app and command-line client](https://github.com/deepseek-ai/deepseek-harness/blob/master/apps/desktop/README.md)
can share a profile. To use the bundled command, enable the vendor's terminal
integration and make sure the Khor host can find `dsh`. Khor does not change
your PATH when inspecting installation metadata.

Preview opens temporary history without an input box or a saved session.
The CLI prints the most recent page of public user and agent text. Add
`--json` for structured output. Khor can cache pages and decompress snapshots
locally. Discovery and preview never call `session/new`, `session/load` or
`session/resume`. Generic ACP discovery negotiates `initialize` and paginated
`session/list`. History requires an advertised read-only method or a qualified
local transcript. An agent with no list method can still support new chats.

| Catalog state | What you can do |
| --- | --- |
| Already managed by Khor | Open the existing session. |
| Archived by its source | Hidden from the default catalog. |
| Eligible for takeover | Select the original for import. |
| Saved read-only by an earlier version | Read the saved row. Select it for in-place takeover when eligible. |
| Readable but busy, unavailable or unverified | Preview. Release any external writer and refresh before trying again. |
| No safe reader | Check the reason shown. Takeover eligibility is evaluated separately. |

A missing archive flag is common in ACP. Eligibility also depends on a fresh
catalog, a valid working directory, the execution machine, registered provider,
profile, full native ID, recovery support and evidence of writer ownership.
The title and a matching directory alone cannot identify a session.

## Take over the original

```sh
khor import --machine MacLab --agent codex-acp NATIVE_ID --token YOUR_UNIQUE_RETRY_TOKEN
khor import --machine MacLab --refresh dsh
```

Use a unique token per operation, 16–64 ASCII letters, digits, underscores or
hyphens. Keep that token for any retry after a lost reply. For interactive use
the CLI generates one when omitted. You can also use a row number from the
same filtered list. Select an agent when several providers have the same ID.
Use `--native-id ID` for numeric IDs or an ID starting with a dash. Use
`--row NUMBER` to explicitly select a one-based row from the filtered list.
A bare number that could select a different conversation by ID is refused.

The execution machine rechecks the source, serializes competing admissions,
and starts recovery under an execution reservation. It publishes the session
only after the original ID, history, writable connection and required provider
lock have been checked. No saved messages are resent as a prompt. If another
writer wins, the login fails, the directory changes or recovery times out,
the row stays unimported. A failed upgrade leaves the old read-only record
in place. A successful upgrade keeps its Khor ID, title and associations.

In the GUI, select multiple eligible sessions to import a batch. Each result
is independent. Previewing, selecting or failing an import never creates a
new read-only session. When a provider separately offers a fork, an explicit
`--fork` requests a branch and requires a different provider ID. Khor never
falls back to a branch.

### Provider checks

| Provider | Recovery and limits |
| --- | --- |
| Codex | The built-in adapter calls the installed CLI's App Server. Recovery loads the original thread, checks the returned ID and requires its writer lock. |
| Claude Code | Read local project history and start new chats with the installed CLI. Tested CLI and ACP versions allow two writers to resume the same ID, so external takeover is unavailable. |
| DeepSeek Harness | Khor runs `dsh --profile acp`. When the provider can resume without replay, Khor reads the matching local v4 history first. A missing or incomplete base prevents publication. The standalone desktop application needs separate verification. |
| Other ACP agents | Listing, read-only history, creation, load, resume, close and fork are separate capabilities. An ACP handshake alone cannot establish exclusive ownership. |

Cold takeover requires a tested provider and lock protocol. The current CLI
checks cover Codex 0.175.0, 0.177.4 and 0.178.0. For DSH they cover
0.2.1-rc.5, 0.2.2-rc.5 and 0.3.0-rc.2. If a CLI version is unverified,
Khor disables writable takeover. A matching version alone is
insufficient. If Khor cannot verify ownership, close the external session
and refresh. Finding no owner in a process scan cannot establish release.

If Codex returns `auth_required`, sign in with Codex on the execution machine
or restore the credentials for its configured model provider. Then refresh
the source and retry. The CLI can list local threads before checking whether
it can resume one.

If DSH reports that authentication is required, configure the model in DSH
on the execution machine, or make `DEEPSEEK_API_KEY` available to its Khor
process, then refresh. DSH can reopen a conversation even when it cannot
send a model request. Khor checks for missing or blank environment keys and
recognizes empty stores in the execution machine's DSH profile. It checks
only regular credential documents up to 64 KiB for empty forms such as an
empty mapping, comments alone, or a version 1 store with empty sections.
No credential values appear in the catalog, diagnostics or receipts.

A nonempty profile `.env` file is a possible fallback. Khor never reads its
contents or checks project `.env` files through the import request. Other
credential layouts are left to DSH. An available source does not verify
service access. You can still preview local history or start a new chat
through the usual agent menu.

## Agent registrations and upgrades

Run these commands on the execution machine. The first explicitly replaces
a registration with a built-in preset. The second registers an independent
custom executable.

```sh
khor agents add codex-acp @codex-acp
khor agents add my-agent -- /absolute/path/to/agent --acp
```

The built-in IDs are `codex-acp`, `claude-acp` and `dsh`. The first two use
adapters inside the Khor executable. They need the corresponding vendor CLI
and its normal account or model configuration. Khor does not fetch an npm
adapter to start them. DSH uses the locally installed vendor command and
whatever runtime that installation requires. A missing CLI can still allow
local history preview.

Built-ins resolve against the release installed on the execution machine.
Registry registrations retain their recorded command and revision until
explicitly replaced. Khor preserves custom commands and arguments and masks
private arguments in the inventory. Older untagged registrations may be
deliberate pins. They stay unchanged until you choose a replacement. Discovery
and preview of recognized registry npm adapters use offline, no-install mode.
Changing a configuration domain can invalidate an old import binding.

## Retry and verification

The browser persists a token before submitting. The source serializes attempts
and keeps request receipts under `.khor/import-actions`. It reconciles a lost
reply against the published original and the execution record. A confirmed
refusal can be retried after the worker has exited. An uncertain attempt
remains blocked pending reconciliation.

After a host crash, refresh the session list on the execution machine. If the
original session was already published, retrying the import returns that same
entry. Use its recovery action to continue. If the host stopped before
publication, retry the original import with the same token and unchanged
launch settings. Khor can offer this retry for supported native sessions
when it verifies that the host and provider process groups have ended and
the original writer lock is free. An incomplete publication or an unknown
owner still blocks recovery. Do not use a fresh token to bypass this check.

On Windows a normal close waits for the provider's Job to empty. If the host
crashes before it records that exit, a missing process ID alone cannot
confirm that all writers stopped.

IPC and authenticated QUIC route each request to the selected home. Incoming
requests cannot forward themselves to another machine. Mutations never use
0-RTT. The import catalog cache stays local to the execution machine.

For isolated tests, see `crates/acp/tests/session_catalog.rs`, the Node
`session_import` tests and `crates/node/tests/session_import_wire.rs`.
From `apps/gui`, run `npm run session-import-environment` with the frontend
and debug `bridge` and `khor` binaries built. Browser fixtures exercise the
Rust boundary with synthetic profiles. They cannot establish vendor sign-in,
desktop integration, or real-provider writer exclusion.
