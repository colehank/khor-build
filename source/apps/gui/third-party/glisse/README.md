# Glisse

- Package: `glisse@1.0.2`, pinned in package-lock.json.
- Source: https://github.com/0kzh/glisse
- Skill: https://github.com/0kzh/glisse/tree/main/skills/glisse
- License: MIT; built assets include `licenses/glisse/LICENSE`.

Khor uses the published `Glass` and `Button` components for the floating conversation controls. Glisse owns material, refraction, rim drawing and optical lifecycle. There is no shader fork or additional Khor snapshot/render engine. The existing scrolling viewport is marked `data-glisse-backdrop` before the controls mount; media remains same-origin through Khor's existing attachment paths.

Khor supplies shared type/accent tokens and accessible foreground/fill mappings through public material properties. The custom multiline editor remains Khor's (Glisse does not provide a textarea). The back button retains the terminal deck's token-based geometry; its material and press feedback come from Glisse. The full control and domain-ownership inventory is in `docs/glisse-migration/COVERAGE.md`.

Glisse selects native filtering or WebGL by browser and backdrop. It still performs its own drawing and caching. Browser timings are measured observations, not physical-device GPU/frame-rate or energy guarantees.

The Sidebar adapter keeps material in its decorative backing, separate from the reading viewport. Its header, backing and controls inherit the global refraction policy; they must never turn refraction on beneath the native-frosting policy. Collapsed panels and the native Sequoia material path retain their local off switch. The public Sidebar inset is bound to Khor's shared gap token, including native titlebar geometry.

## Shared Combobox extension (2026-12-09)

`combobox.js` is adapted from the pinned Glisse1.0.2 Combobox and spring source, under the included MIT license. Its typed application boundary is `src/components/ui/combobox.tsx`; all ChoiceField entities, machine/launch/model choices, directory completions, SSH suggestions and content-address machine choices use that one implementation. It imports public SDK Input/Glass, so material/refraction remain with the installed package. It does not duplicate the optical renderer or add a dependency patch/install hook.

The public1.0.2 API has string items only and resets nonmatching text on blur. The additive extension supplies a rich content slot while preserving a string label for filtering, explicit literal text, checked multiple selections, independent action rows, a trailing accessory, an opening side, and a native textarea field for multiline commands. Caller-owned selection/text stays with its original controller. Keyboard handling, top-layer placement, hover plate and opening/closing spring curves derive from upstream. Private speculative warmup is omitted; closed lists have no animation loop. Native icons remain upstream artwork.

Before upgrading Glisse, compare the component and spring against upstream again and run the scoped `node scripts/check-glisse-composites.mjs`, `new-session-sidebar`, `choice-presentation-ui` and `content-path-combobox` checks. The application wrapper's material tokens, accessible relation and typed input/selection contract must remain intact; do not restore a second rich/path popup controller.

The exit phase retains the last filtered candidate rows until the upstream spring finishes. Committing a value resets the field query, but must not expand the departing surface back to the full catalog. Stable option IDs use item values across caller rerenders. `quota-register-ui` exercises the filtered provider exit and immediate Menu-to-Combobox focus transition.

`embedded` is the single-line field mode for an existing address capsule. It keeps the same native input ref, events, ARIA relation, completions and menu controller, but does not mount a second SDK Input/Glass surface. The parent owns material and height; the portaled menu still owns its SDK Glass. PathField's inPill and the corresponding machine selector use this mode. Standalone fields retain the default SDK Input. `embedded-path-ui` checks both materials and interactions in the actual App; `content-path-combobox` retains the isolated candidate ownership check.

## Context menu long press

With Glisse 1.0.2 a long press can end on the menu portal. Its trigger then swallows the next deliberate tap on the same row for up to 1.5 seconds. The shared Vite configuration clears that stale guard at the next primary pointer down. This in-memory change is restricted to the SHA-256 of the pinned ESM entry and leaves the installed package and renderer untouched.

When upgrading, retest a real touch hold, copy, and immediate tap of the original session and workspace rows with the Lab `menu-activation` check. Remove the transform and its optimizer exclusion when upstream handles both the release and the new press.
