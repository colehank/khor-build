# State — 2026-12-07

Authorized implementation is active; see PLAN.md. Worktree: `/Volumes/disk0/Khor/worktrees/current/khor-glisse-app`, branch `feat/glisse-app`, baseline `916c158f705592660158b04aa1165775d3a7c6da`. Existing live HMR Lab25000, immutable24998/snapshot services and authorized Aliyun relay are preserved. No main merge or release.

Initial findings: `agent_fleet` has a fixed known-agent table and launch/capability projection; the shared ACP client already supports list/load and a raw capability-qualified session catalog. Provider built-ins currently prefer Khor's `_codexagent`/`_cagent`. The existing GUI has an agent fleet, registered-agent session catalog/import and a capability-aware creation page. Extend these owners rather than introducing a parallel session manager.

Current stage: source/impact analysis and first shared launch/discovery change. No product change or validation claimed yet. No provider process has been started, stopped or prompted.
