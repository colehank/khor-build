# State — 2026-12-07

Authorized implementation is active; see PLAN.md. Worktree: `/Volumes/disk0/Khor/worktrees/current/khor-glisse-app`, branch `feat/glisse-app`, baseline `916c158f705592660158b04aa1165775d3a7c6da`. Existing live HMR Lab25000, immutable24998/snapshot services and authorized Aliyun relay are preserved. No main merge or release.

Initial findings: `agent_fleet` has a fixed known-agent table and launch/capability projection; the shared ACP client already supports list/load and a raw capability-qualified session catalog. Provider built-ins currently prefer Khor's `_codexagent`/`_cagent`. The existing GUI has an agent fleet, registered-agent session catalog/import and a capability-aware creation page. Extend these owners rather than introducing a parallel session manager.

Current stage: implementation and source-pinned focused validation. The user's clarification is binding: read-only is a connection to a session hosted elsewhere, not a separate immutable session class. Observation and subsequent adoption retain the same ACP source identity and Khor observation row. Viewing never grants an execution Journal or downgrades an already adopted connection.

Implemented, awaiting complete validation:
- Detection-only franken-agent-detection0.4.1 adds filesystem traces; actual executable lookup remains the installation proof. No history connector bundle enabled.
- Native ACP/registry launches are preferred, with explicit registrations retained. Codex2.13.0/Claude0.115.0 upstream ACP presets replace the older registry pins. Legacy native readers/shims remain the unavailable-runner fallback.
- Machine-qualified inventory travels the existing authenticated session-import route. The creation UI queries its selected target and offers installed TUI programs independently from GUI support.
- A shared `_session/read` client stages and bounds raw notifications, negotiates read support, reuses idle-limited connections, retries an invalid cursor once and refuses partial/foreign-session success. No new/load/resume/prompt or machine execution capabilities are used by observation.
- Observation history uses the existing rich lazy Journal reader in a distinct cache root. Atomic full replacement, cursor receipts, exact-generation bindings and unchanged-replay detection keep execution ownership separate and preserve the last good view on failure.
- Catalog watching, automatic cached discovery, generic fleet access and GUI watch following are wired. Query failures remain distinct from empty or unsupported catalogs. No real-provider observation has been exercised yet.
- Shared tool projection now carries source line numbers; native Codex history summaries include known command inputs.

Evidence: `caches/tmp/agent-integration-20261207` under `/Volumes/disk0/Khor`. Isolated ACP run47755014197 passes2 read-unit tests,5 real-stdio read tests and5 catalog-wire tests. The first isolated test missed the repository SDK patch; corrected workflow retains it. Mac resolve run47755018652 was refused by its existing50GiB free-space guard; no caches removed. Hosted backend runs47756100424 and47757053205 exposed, respectively, a duplicate localization label and an uncovered response validation match; both source issues are corrected. A new source-pinned backend run is active. Generated TS bindings/catalog and full Node/cache tests are still pending; direct TypeScript currently reports expected stale-generation errors plus one nullable-system argument (corrected).

Outstanding before completion: complete backend tests and binding generation; scoped Lab watch/adoption/new-session checks; qualify read-only real-provider behavior without touching writers; address generation-rebinding reading continuity, bounded cache retention and unsupported source/subagent limits; review and commit only this feature branch. Preserve live25000, fixed24998 and authorized relay. No main merge, signing, release or production session prompt/kill/takeover.
