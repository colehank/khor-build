# State — 2026-12-07

Authorized implementation is active; see PLAN.md. Worktree: `/Volumes/disk0/Khor/worktrees/current/khor-glisse-app`, branch `feat/glisse-app`, baseline `916c158f705592660158b04aa1165775d3a7c6da`. Live HMR Lab25000, immutable24998/snapshot services and the authorized Aliyun relay are preserved. No main merge or release.

The user's clarification is binding: read-only describes the current connection to a session hosted elsewhere. Watching and subsequent adoption retain provider/native identity and the Khor observation row. Watching does not grant an execution Journal; a pending handoff is an intention, not execution ownership.

Implemented:
- Detection-only `franken-agent-detection=0.4.1` adds filesystem traces without its transcript connector bundle. Actual executable lookup remains installation proof. Unknown traces do not invent GUI capabilities.
- Installed native ACP and registry launches extend the existing directory; explicit registrations win. Codex2.13.0 and Claude0.115.0 use upstream adapters, preferring the locally installed native CLI. Default npm package caches are isolated under Khor; explicit cache/native executable environment overrides are respected. Legacy readers/shims remain fallback paths.
- Machine-qualified inventory uses the existing authenticated session-import route. Creation follows the selected target, offers installed TUI programs independently from GUI support, and passes argv through the existing target-shell quoting owner.
- The capability-qualified `_session/read` client shares idle-limited adapter connections and stages raw notifications in anonymous temporary files (512MiB/1,000,000 notifications per batch). It retries invalid cursors once and rejects partial/foreign-session success. Watching never calls new/load/resume/prompt or advertises execution/subagent capabilities.
- Observation reuses the rich lazy Journal reader in a separate cache root. Full replays publish atomically; cursor receipts, exact-generation bindings and unchanged-replay deduplication preserve the last good view and ordinary append continuity. Production writer ownership is independent.
- Cached background discovery, common catalog watch/adopt/fork actions and GUI following are wired. Failures, unsupported capabilities and empty lists remain distinct. A watched GUI keeps the normal conversation layout and omits writable controls based on connection permissions.
- Live/history tool projections preserve source titles, kind/status, diffs/resources and source line numbers. Legacy Codex command summaries name recognized command inputs. Existing rich media, plan and permission components are reused.

Validation evidence lives at `/Volumes/disk0/Khor/caches/tmp/agent-integration-20261207`:
- Hosted run47764611588 (source `f63751d3efa50b4fc1395b526fa75f72be5d6c3d`) passes ACP2 unit+6 stdio read+5 catalog tests, Node7 import+1 ownership/cache+6 fleet+9 activity tests and core11 agent tests. The 80MiB read fixture passes without collecting its history in memory. Command parity exposed an existing iOS-only pasteboard command (browser uses Clipboard API), then a missing native `history_activity` registration. The former has a documented platform exception; the latter is wired to the same shared history owner. Source-pinned follow-up47765873867 (source `62f75f3c7a58af77015c098b730005f02618400c`) passes4 command-registration tests and all13 protocol tests; unchanged Node/core compilation was not repeated.
- Generated TS bindings/catalog came from the hosted Rust generator. Direct app TypeScript and Lab TypeScript (ES2023 lib override for the existing toSorted use) pass. New-session choice tests pass.
- Six Chromium Lab checks pass at1200/390px: selected-target inventory/late-response isolation, actual argv-based TUI creation, watching/following and import/explicit fork, always with `data=fixture`. No production session mutations.
- Real local Codex/Claude adapters pass initialize/list/read/start+cursor-only probes using isolated task package caches and installed CLIs. Codex first page25 (paginated), Claude2; both cursors yield an empty unchanged suffix. Raw histories were not saved. No provider session was created, resumed, prompted, stopped or taken over.
- The shared Mac builder declined under its existing50GiB free-space guard; no build caches removed. Focused Linux hosted compilation is used; no local Rust/native build and no full native release matrix.

Implementation and focused validation are complete on the feature branch. Generated artifacts, frontend types, focused UI verification, formatting and source review are complete. The graph was consulted first but is stale at902104a11103; changed/new-source review supplied the missing coverage. The live frontend is HMR; the newly compiled Rust backend has not been installed into the local running app.

Explicit limits: list/read/control depend on each adapter's advertised capabilities. Generic external TTY attachment requires an actual attachable host. Standard ACP subagent routing is deliberately not advertised yet; Khor's existing delegated-child display remains. Source compaction that changes a full replay creates a new generation and can reset reading state. Old exact bindings retain their generations; observation-cache generation garbage collection is deferred rather than invalidating open readers. No main integration, signing or production release.


## Private native snapshot acceptance

The owner additionally requested two real terminal-session snapshots in the existing Lab. Immutable JSONL prefixes and their SHA256 receipts remain outside Git at `caches/tmp/agent-integration-20261207/real-snapshots` under Khor. The original writers continue untouched. Personal transcript payloads were not sent to the build service.

`apps/gui/core/src/bin/lab_history.rs` exposes only the shared history read operations, including the current activity API, over stdio. It requires sealed input and an isolated store, preserves the full native identity, and uses the existing native parsers, paging, projections and deferred tool reads. Hosted macOS ARM64 build47768977908 is pinned to source snapshota34113103b73a7b74c2e7c4094ee1ba827ea1488. The archive digest was verified before use. The normal artifact CDN stalled locally; verified artifact transport47771581301 used an isolated builder artifact branch instead.

Two snapshots (about582MB Codex and1.29GB Claude) pass actual wide/narrow page, tool activity, tool-body and readonly checks. The temporary staging endpoint was used before updating live25000. This is a private Lab data addition; the product daemon, main branch, immutable24998 and existing older snapshot readers are preserved.


## Readonly composer and media ownership (2026-12-07)

Observed history, frozen snapshots, delegated readers and unavailable/ended GUI conversations share the normal composer's glass and reading measure. Recovery owns its existing actions and publishes conversation connection/adoption state into that surface; a writable draft also shows a recovery notice inside its composer. The active terminal's recovery presentation remains on its terminal path. Source/capture/follow explanations no longer occupy a transcript header. Readonly presentation never mounts a writable field or grants control. Connection retry takes precedence over a second source retry; secondary history search and parent navigation remain available. Narrow presentation uses the existing stacked layout, so status text cannot fall into the attachment icon's grid column.

Tool-call images/resources remain attached to their call and are fetched only after disclosure. Removed the separate automatic tool-media promotion directory. ACL2027's three message images now render once each by default; repeated source bytes that were also exposed by tools no longer create extra main-flow images. An explicit tool expansion can still show its own source image. Source records and deliberate repeated messages are retained; no global content-hash deduplication is introduced.

The authoritative [ACP v1 tool-call contract](https://agentclientprotocol.com/protocol/v1/tool-calls) keys updates by toolCallId and replaces the content array when supplied. [Content blocks](https://agentclientprotocol.com/protocol/v1/content) can occur in messages or tool results; image URI is optional and annotations may guide presentation. ACP does not require promoting tool images into messages or specify automatic cross-message image deduplication. Collapsed, lazy tool media is Khor's presentation policy.

Focused evidence stays in caches/tmp/agent-integration-20261207: app TypeScript, 19 observation callback checks, 38 recovery-relationship checks, Chromium tool-media disclosure/cache verification at1100/390px, four actual App watch/import checks, two real-component connection-retry/status checks at1200/390px, and actual Codex/Claude snapshot reading/tool details at1200/390px. Final ACL default-media checks see three unique main-flow images, zero promoted tool images and a94px stacked readonly surface in both widths. The narrow snapshot rerun follows a corrected stacked layout. Original sessions were neither prompted nor taken over. Live25000 uses HMR; no backend rebuild, main integration or release.

Validation limits: the broader check-ai-elements runner still fails while waiting for a flat tool row; current source-backed activity is grouped. Its exploratory disclosure adjustment exposed another old preview assertion and was reverted rather than counted as passing. The Playwright WebKit executable is absent, so this round does not claim WebKit/Safari automation. Native release validation remains separate.


## Earlier readonly configuration display correction (superseded below)

The previous readonly-composer change removed the old configuration entry without replacing its visible facts. Restored non-interactive model/effort and permission summaries inside the same composer row, reusing the normal preference labels. When a mounted live view retains settings during a disconnection, those values remain visible. A new observation mount still needs its own configuration metadata. Absent values explicitly say unknown; read access never implies a permission mode or a model default.

This is a presentation correction, not completed metadata hydration: watched `_session/read` histories and the two private native snapshots do not currently populate ChatView's configuration state. Extracting session-qualified native configuration or optional adapter metadata remains needed before those exact sources can show real values. Do not call an unknown value an ACP capability limit, and do not substitute machine defaults.

App TypeScript and the focused Chromium history-tool checks pass at1100/390px, including unknown model/permission summaries inside the readonly box. Known-value component verification covers model, effort and permission facts without setting controls; the recovery actions retain their existing owner. No backend build or provider mutation.


## Session configuration hydration (2026-12-07)

The owner selected ACP-first configuration with explicitly sourced native-record fallback. This supersedes the earlier presentation-only limitation above. All new/load/resume/fork opening paths now retain raw ACP configuration before the pinned SDK can discard legacy model fields. Shared Settings normalization prefers categorized configOptions, then legacy models, then modelId metadata; subsequent updates and confirmed setting responses pass through the same owner. No machine default is substituted.

Read-only responses may carry configuration separately from history; qualified config updates are retained with the published observation receipt. Native transcript facts fill only missing model/mode/effort fields and are marked “记录” in the normal readonly composer. The native reader matches provider/native identity, ignores sidechains/foreign identities/synthetic models and reads at most16MiB on demand. A32-entry file-version cache parses complete appended records, checks a prefix anchor and resets on replacement/truncation. This work adds no discovery-time transcript scan.

The official pinned Codex2.13.0 and Claude0.115.0 _session/read extensions do not currently report the root session configuration. Optional future ACP response fields are supported; current missing fields use the approved recorded fallback. Recorded values describe the source record, not an assertion about the external host’s present controls. Unknown values remain unknown. Watched metadata refreshes independently of new body chunks, retains the same reading binding and preserves the last good result on failure. Frozen snapshots do not acquire a follow timer.

The private Lab helper adds an exact-binding session_configuration read. Both frozen histories remain outside Git, and the frontend obtains their facts from the helper rather than fixture constants. Original session writers are never resumed, prompted or taken over during validation.

Validation: final hosted run47788749950 passes64 focused protocol/backend/core tests, including12 opening/adoption wire scenarios inside the configuration fixture and5 native cache/identity tests. Source snapshot052364412258a21fec4831d5e7581badc19bc373 includes the notification-only settings filter, avoiding extra serialization of ordinary text/image updates. Generated SessionContent came from the hosted generator; direct app TypeScript,21 observation callback checks,38 recovery-relationship checks, mixed-provenance readonly components and lazy tool media at desktop/touch widths pass.

Private helper build47787101631 is pinned to818011f4ea4d765b2f04167d9943a33a8c2d3aca; artifact16045123476 and the executable SHA256 were verified before replacing only the private snapshot readers. The later source pin adds the owned-host notification filter and formatting/docs; the helper’s configuration reader is the validated implementation. Actual frozen-source probes return model/mode for both snapshots and explicit effort for Codex. Warm requests take about0.3–0.4ms on this machine; cold figures include reader startup and are not a general performance benchmark.

Live25000 now uses the verified helper plus HMR frontend. Both snapshots pass actual App model/permission/provenance, readonly, paging and tool-detail checks at1200/390px, with no page errors or failed private history responses. The existing authenticated Aliyun entry still returns200. Source-mark layout also covers320px; mixed sources retain per-field attribution, while a model/effort pair from the same recorded source shares one compact mark. No full native release matrix or WebKit automation is claimed. No main integration or release is authorized.


## Media authorship and quiet readonly facts (2026-12-07)

User review identified a real user-supplied JPEG shown on the agent side. ACP message resources now retain their sender from the update kind; audience annotations never determine authorship. Image-only user messages also establish user boundaries for reply/process grouping and reused tool IDs. The shared resource renderer uses the normal user bubble for user media, covering both live delivery and hydrated history.

The native Claude reader had a second leak: tool_result media already retained in its tool update was emitted again as standalone agent content. Remove that additional emission while preserving actual top-level user and agent images and all tool media inside the original call. Native projection caches move to native-turns-v2 because the old message slots must not survive the parser change. Existing source files and old caches are retained.

The owner additionally removed visible “记录” provenance badges and the search action from the readonly composer. Known model/effort/permission facts and their source metadata remain. The history search implementation is unchanged.

Frontend regression evidence: the new author test first fails on a missing user author, then passes user/agent/tool distinctions, audience semantics, echo suppression and image-only turn grouping. Existing78 history checks and direct app types pass; focused Chromium tool-media disclosure stays lazy at1100/390px. Real ACL source-image identity is checked at1200/390px; only aggregate metadata and private screenshots are recorded. Hosted helper run47793867629 passes4 native media/status tests and compiles the private reader from e934097e6d5da494478e8e44805f2fe4c7450388. Artifact16047014583 is digest/source verified. Only the ACL snapshot worker is updated at this point; the Codex worker retains its prior binary until the separate title correction. Actual App checks at1200/390px locate the original user JPEG by its data fingerprint, see one user-owned main-flow image in the checked recent section, no agent/tool copy, no promoted media, no readonly provenance badges/search button and no page errors. The earlier three-image tail sample had missed the user original and counted tool-derived copies; this source-identity acceptance supersedes that inference.


## Native Codex exec labels

The real Codex snapshot stores custom_tool_call envelopes named exec, with JavaScript source in input rather than the command/title object recognized by the older fallback. A bounded passive source reader extracts literal first arguments of tools.exec_command and otherwise retains the actual called tool name. It skips quoted text/comments/templates, stops at ambiguous regex/division syntax, caps input at64KiB and produces at most240 title characters. It never evaluates code, classifies shell text or replaces the underlying source tool ID/name/raw input. Existing explicit descriptions still win. Unknown/dynamic calls retain a generic source name.

Focused hosted verification uses source96935f11308a6950196f31f3c2a404cdf3ea5985 / run47797294262:4 native media/status tests,3 exec-source tests and1 native Codex replay test pass. The source tool name, ID and raw input are preserved. All first-party Rust formatting ran remotely; only the returned intended patch is applied locally. Artifact16050901514 is digest/source verified and both private readers now use it. Codex’s first native-v2 index therefore contains the new titles. Main and provider writers remain untouched.

The actual Codex App reproduction initially fails with8/8 identical exec titles. After the verified reader update, the same1200px check sees8 rows,0 generic exec labels,6 distinct labels and8 command-bearing rows;390px sees3 rows,0 generic labels and3 distinct commands, with no page errors. ACL source-identity acceptance also passes with the media fix. User media fills the normal user bubble and aligns at its right edge at1200/390px; its shared preview opens and closes on the narrow screen. Provenance/search remain absent from the readonly composer. No full native release matrix or main merge is claimed.


## Shared reading surface and restored outputs (2026-12-07)

The owner's correction supersedes the earlier default-media acceptance above: observation and control use the same transcript, image outputs, tool disclosure and return navigation. Only composer/control capabilities differ. Removing the entire public tool-result gallery had hidden ACL agent output and the existing Khor conversation snapshot image; a one-user-image-only tail sample was insufficient acceptance.

Restore the shared public result gallery using the existing media-only directory, visibility gating and bounded media cache. Public/legacy tool results remain visible beside the answer without opening process details; explicitly assistant-only previews remain inside their tool. Direct message resources retain their sender. Keep the native duplicate-emission fix: a tool result is not emitted again as an independent agent message. No source rewrite or global cross-message hash deduplication is added. The same public-result selection is used in delegated/live AgentTranscript rendering.

Readonly/ended conversations now pass the normal return control through the same composer's floating slot and placement as writable conversations. The existing show/hide thresholds and actual jumpLatest handler are shared. The button remains above the input glass and clickable instead of being covered behind it.

Focused validation: direct app TypeScript and message-author/public-audience checks pass. Chromium source-backed history fixtures at1100/390px pass public-result visibility, unrelated-body laziness, tool-detail/cache revisits and return-button threshold/anchor/hit-testing/actual-bottom assertions. Actual Lab at1200/390px shows ACL's three unique agent output images plus the original user JPEG while paging; the original's exact source identity and user-side label are preserved. The Khor snapshot's output image is visible. Both actual snapshots' return controls are clickable above the composer and reach bottom gap0 with no page errors. Evidence: private shared-chat-offset-v2, shared-chat-results and real-snapshots/shared-chat-surface.json / acl-image-author-restored-results.json under caches/tmp/agent-integration-20261207.

Frontend-only correction, live through25000 HMR and the existing authorized relay. No backend rebuild, original session mutation, main merge, release or new WebKit automation claim.


## User message attachment grouping and direct preview (2026-12-07)

The ACL source record contains user text and an image in the same content array. Khor's flattened display had rendered two user articles. The following image-source-path text is a separate source record and remains separate. No transcript bytes or native parser/cache generation are changed.

The shared message-attachment presentation groups only user parts with a matching explicit message ID or a complete matching physical source record. Fully hydrated canonical single-record projections can use that record scope. Different explicit IDs, incomplete slices, unknown adjacency and intervening agent content do not establish ownership. ACP resources retain their optional message ID. ChatView, hydrated history records and AgentTranscript reuse the same grouping and UserChatMessage attachment surface; source entries, raw resources and search/turn row ownership remain retained.

Sent paths and embedded resources share the existing attachment pile. One sent attachment opens its preview directly; multiple attachments first open the list. Draft management retains its existing disclosure. Image resources reuse the same wide modal / narrow fullscreen ImagePreview, including annotation; no second viewer is introduced. Resource previews retain the selected item through the close animation.

Validation: the real ACL same-message assertion first failed with two separate articles, then passes at1200/390px with the exact original source image, user words, one attached item, direct preview and Escape close. The focused message-attachments-ui runner passes12 production-component scenarios across1200/390px: single embedded image, single path, multiple resources, multiple paths, mixed inputs and explicit-ID ACP transcript grouping, with no page errors. Message-author/attachment identity checks and direct app TypeScript pass. The actual shared-chat-surface check preserves ACL's three public agent outputs and Khor's one snapshot output, with the return control clickable above the composer and bottom gap0 in both widths. The Khor frozen snapshot check explicitly uses the fixture catalog (data=fixture); the default real-data catalog need not contain that old frozen row.

Existing global check limitations were compared against HEAD: check-px reports14 pre-existing lines and check-gates reports the pre-existing unregistered check-deck-flow/glisse-inventory scripts. This correction adds no failures to those checks. No full native matrix or Safari automation is claimed. Private evidence remains under caches/tmp/agent-integration-20261207/message-attachments-ui-final and real-snapshots/user-attachment-results.json / shared-chat-surface.json. Frontend HMR only; no backend build, original session mutation, main merge or release.


## Attachment picker column alignment (2026-12-07)

GUI and Khor conversation pickers now align to their actual composer column instead of the entire session viewport. A separate optional alignment ref controls horizontal bounds, while the original viewport continues to own terminal height/keyboard placement. The common picker observes both bounds and does not add a second horizontal inset when aligned to the input. Header, local file/folder entries, other-device list and destination row share the same left/right edges.

The actual Claude Lab check first fails at1200px with composer width764 versus picker width852. After correction, Claude and Khor at1200/900/390px have identical composer/picker/content/destination edges; desktop live resizing from1200 to900 also follows the input. The existing attachment-draft Lab helper now checks the GUI input box as its width owner. Direct app TypeScript and diff checks pass. Evidence: private attachment-alignment-results.json and screenshots under caches/tmp/agent-integration-20261207. Frontend HMR, no backend build, source-session mutation or main merge.


## Shared attachment canvas (2026-12-07)

Equal color tokens were insufficient: the GUI picker repainted an opaque rectangle over the composer's lower shadow, producing a visible flat seam. GUI pickers now leave the shared conversation canvas unpainted. Terminal overlays retain their existing covering surface. The existing attachment-draft helper asserts the transparent GUI background.

Actual light/dark Lab checks pass with no page errors and unchanged aligned geometry. Before correction, three light-theme samples at the picker top were244/244/239 while the unobstructed canvas/shadow was234/234/230. After correction, all three samples match the unobstructed underlay in both themes. Direct TypeScript and diff checks pass. Evidence stays in private attachment-canvas-before.json, attachment-canvas-results.json and screenshots under caches/tmp/agent-integration-20261207. Live HMR only; no backend or main changes.


## Attachment-only messages are content (2026-12-07)

The owner clarified the earlier single-item rule: a user message containing just one attachment must display that content directly. It no longer produces an empty text bubble with a floating attachment chip. Embedded image/audio/video resources reuse ResourceContent; a known image file uses the same MessageImage presentation, while other/unavailable file previews retain a full source-qualified file card. Image-only provider slot labels are treated as metadata only when one actual image resource is present. Text-plus-attachment messages retain the existing pile/direct-click behavior, and multiple files retain their disclosure. Source records and authorship are unchanged.

File facts now fall back to the existing exact-file metadata operation when a parent directory listing omits a known file, such as a truncated/stale listing. The previous thumbnail size/cache limits remain in force. Arbitrary binary uploads are not persisted by the isolated Lab fixture; full-App sending acceptance therefore uses an existing fixture image and the actual composer/send path rather than pretending a new mock upload is a real file.

The new attachment-only UI assertion first fails on the old chip, then the focused runner passes22 cases at1200/390px covering embedded media, path images, normal files, marker-only input, missing directory rows, text-plus-file and multiple-file cases. Actual Claude and Khor App sends of the known fixture image pass at both widths with inline content, no empty bubble and no page errors. Direct app TypeScript and diff checks pass. Evidence: private attachment-only-accepted/results.json and attachment-only-app-results.json under caches/tmp/agent-integration-20261207. The live Lab is HMR; no backend rebuild, provider prompt, original-session mutation, main merge or release.

## ACP v1 runtime input (2026-12-08)

The owner approved completing runtime input/configuration on v1 while leaving v2 opt-in work deferred. Initialize metadata is retained; documented steering idle-fallback compatibility and a correlated client-core/host probe gate live input. Runtime text/image/document payloads share normal prompt construction and sliced transport. The host owns bounded end-of-turn FIFO delivery, edit/cancel, pending-interaction isolation, stop/abnormal-end cancellation and unknown-receipt retention. Queue snapshots survive view switches without claiming crash durability or retargeting a new host. The native and HTTP entry points carry the same delivery value.

Composer controls show Send with new runtime input, its adjacent Glisse delivery selector, and Stop without input. Pending permissions retain their questions plus a text area; new input queues without answering them. Settings remain independent of foreground work and settle from correlated complete results, including effective values different from the request. Follow-up user content comes from ACP echo or normal journal insertion, avoiding optimistic duplicates.

Focused evidence remains private in caches/tmp/acp-runtime-config-review-20261208. Initial actual App checks caught queued Edit leaving a recoverable card instead of restoring the editor; that is fixed and its red result retained. Chromium1200/390 passes runtime configuration, canonical clamping, steering, slash queue, edit/cancel, switching tabs, dispatch and unknown delivery. Pending-input/legacy-host checks also pass both widths. The maintained acp-running helper adds320 and coarse touch. Real provider sessions were neither prompted nor adopted.

The first broad gui_host test attempt lacked the required Python path; the next32 host checks passed but its separate64MiB long-load worker still exited before its first checkpoint. That broader fixture is not claimed green; its failure logs are retained. Final scoped acceptance uses explicit runtime host/core wire, queue, setting and sliced-transport tests; full native/Safari/provider and broad history acceptance remain deferred. No main merge, release, installed-App restart or new relay.
