# Whole-app Glisse migration

User authorized implementation on 2026-12-04 after reviewing assessment and multi-agent plan. Scope includes all applicable Glisse components AND their interactions/motion, across App, sessions, terminal surroundings, files, machines, workspaces, browser and settings. This is not limited to decorative glass backgrounds. Base5818c891a. Integration branch feat/glisse-app; no main merge/release authorization implied. User-approved four concurrent agents: coordinator +3 workers.

## Shared contract

- Glisse1.0.2 already installed. Use its real components and public props/--lg-* API; do not implement another renderer, snapshot queue, spring engine or generic UI framework.
- A small compatibility facade may preserve Khor call-site APIs, but must render the actual SDK component and delegate its motion. Retain labels, refs, callbacks, form/keyboard/IME semantics. Document gaps rather than hiding a native control behind a `glass` class.
- SDK control sizes are sm28/md32/lg40. Map legacy public sizes to these, adjust caller/layout as needed. No blanket CSS override of SDK heights, glass background, borders, shadows or icon sizes. Existing app brand/type identities remain; public theme maps owned centrally.
- Add data-khor-glisse to SDK roots created by adapters; keep stable product attributes where meaningful. This identifies SDK motion owners so old CSS press/hover transforms can be retired.
- Global theme: balanced single tint light white.3675/dark neutral40 .42, blur6; edge light.36/dark.18, existing green brand. Normal SDK press/stretch/motion is enabled on ordinary controls. Dedicated long-press/navigation gestures retain their business owners where necessary, with an explicit exception ledger.
- Do not put Glass around controls that are already glass. Use Button/Toolbar/etc before standalone Glass. No new icon family. Keep content engines (TanStack, xterm, CodeMirror, media/diff) and bind actual scroll elements.
- Native Sequoia transparent-window compatibility remains capability-based. Overlays use SDK top-layer/portals; preserve business cancellation, focus return, nested choices, keyboard and safe-area policy.
- Unit/type/browser checks must exercise production controls. Mac is SOURCE ONLY: do not run npm test/build/prehooks/gen/Cargo. Direct npm run test:types/test:unit and source-only Vite builds are allowed. Shared node_modules is a symlink; do not install/update dependencies or mutate it. Use private report/out/cache dirs under /Volumes/disk0/Khor/caches/tmp.
- Never remove/relax unrelated gates to get green. Document legitimate old visual expectations superseded by user-approved SDK migration and replace with meaningful checks.

## Ownership

| Worker | Owns |
|---|---|
| controls | components/ui/button.tsx,input.tsx,choice-field.tsx,segmented-control.tsx; components/settings/{Switch,SwitchRow,Slider,PopupRow}.tsx; components/Glass.tsx; new base control facades; RegionState/DoingLine status components; focused control checks |
| overlays | components/ui/{dialog,dropdown-menu,context-menu,popup-button,menu-viewport,popover}.tsx; overlay-policy/use-task-overlay/use-sheet-pan only as necessary; menu/dialog business call sites outside navigation ownership; focused overlay checks |
| navigation | App.tsx shell, FloatNav/LandingStrip/NavigationGlass/NavigationOverflow, ListPane/SideHead/Region, browse/{TabStrip,BrowseLanding,PageField}, SessionBar/DeckBand/ContentToolbar/ContentDeck/HistoryDeck/DeckExplore, navigation/scroll/motion checks |
| coordinator | global tokens/styles/theme and docs/inventory ledger; remaining business raw controls; integration and broad verification/deployment |

Workers use separate worktrees and commits. Do not edit another owner's files; send precise API/change requests to the coordinator/owner. Request missing ownership when needed. No subagents beyond the three workers.

## Work and completion

1. Establish theme/API contracts, persistent ledger and isolated worktrees.
2. Parallel real SDK controls, overlays and navigation/scroll; commit reviewable batches with evidence and explicit unsupported cases.
3. Integrate; migrate remaining business controls and align motion owners. Remove superseded CSS/hand-rolled interactions only once callers migrated.
4. Verify actual App flows: settings, session operations, attachments/model/permissions, menus/dialogs, file/workspace/browser, keyboard/IME, pointer/touch/cancel, focus return, scroll anchors, reduced motion/transparency, light/dark and native capability fallback. Benchmark visible surfaces/open/idle/scroll/memory.
5. Commit/push isolated feature branch, publish current real App Lab for review, record what remains and platform evidence. Do not call partial material coverage a complete migration. Native builds run through existing remote infrastructure; user-device-only checks reported accurately.

## Sources

- /Users/zgh/Desktop/working/khor/.agents/skills/glisse/{SKILL.md,components.md,theming.md,rules/}
- docs/design-system/README.md and linked guidelines
- Private full assessment + AST inventory: /Volumes/disk0/Khor/caches/tmp/selected-session-lab.nZtO1K/glisse-app-assessment/
