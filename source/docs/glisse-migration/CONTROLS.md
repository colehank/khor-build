# Glisse controls boundary

The public Khor facades render Glisse 1.0.2 components. The SDK owns the material, press response, refraction, switch/slider lens and selection springs. Component className/style are for layout. Shared --lg-* theme and app-wide legacy-selector exclusions are coordinator-owned.

## API

- `ui/button`: existing Button variants and sizes, native button ref/props; `icon?: ReactNode`, `loading?: boolean`, `tint?: string`. Primary/filled maps to SDK filled, destructive to SDK destructive, other push actions to SDK glass. Implicit default/icon/auto map to md32 for mouse and lg40 for coarse pointers; explicit sm28/md32/lg40 stay explicit.
- `ui/input`: native input ref/events/validation, SDK `onValueChange(string)`, icon, trailing, clearable and size. `SearchField` adds the existing Khor search glyph. Existing onChange handlers receive the real input event once; SDK clear is enabled only with the public value callback API. Implicit legacy Input/SearchField sizes use md32 for mouse and lg40 for coarse pointers. SDK wrappers carry `.khor-glisse-control`; data-* goes to the real input.
- `settings/Switch`: existing on/label/onToggle contract; SDK Switch owns drag and press. SwitchRow supplies only labels and layout.
- `settings/Slider`: existing numeric range contract and end labels; SDK Slider owns range editing/lens. ticks is retained as metadata, not a second hand-drawn track.
- `ui/segmented-control`: existing value/options/onChange/group mark contract. SDK SegmentedControl owns keyboard and moving lens, md32 for mouse and lg40 for coarse pointers. Groups containing disabled items use SDK RadioGroup, because the SDK lens has no disabled-item API.
- `ui/{checkbox,radio-group,stepper,select,combobox,progress,spinner}`: typed SDK public props and native refs, with the shared adapter markers. Checkbox uses onCheckedChange; choice controls use onValueChange.
- `ChoiceField presentation="plain"`: SDK Combobox for plain entity lists (text labels/terms, one selection). presentation defaults to rich. The explicit choice avoids replacing the input controller as asynchronously fetched preview rows arrive.
- `GlassCircle`, `GlassItem`: real SDK icon Buttons, md for mouse and lg for touch; preserve refs, tooltips and native event payloads.
- `GlassToolbar`: real SDK Toolbar descriptor groups. `GlassCapsule` preserves arbitrary complex children in SDK custom toolbar slots; child SDK controls keep their own material, with no outer glass nested around them.
- Waiting uses SDK Spinner after its existing delay. ProgressLine uses SDK Progress for known/indeterminate OSC progress and the existing semantic status ink through --lg-fill.
- ConfigRows numeric-choice sets use SDK Stepper on choice indices, retaining ordered nonnumeric “off” choices, bounds, persisted backend keys and a separate label readout.

ContentScope’s workspace/browser segmented branch now uses shared SDK SegmentedControl, including its single keyboard/selection controller. Its custom dropdown remains the overlay adapter’s explicit composite.

## Explicit limits and native cases

The launch-command multiline editor uses native textarea on one SDK Glass, sharing the ordinary Input's material variables, inset, single-line height and corner radius. It expands only for additional lines, retaining its native editor and literal/IME/selection behavior. Glisse1.0.2 has no Textarea component; this is an explicit composite, not a claimed SDK field. The focused actual-App field/hover check confirms geometry/material parity and grow/shrink without remounting.

- Button asChild/inline-link compositions retain their native element; they are not styled to impersonate a Glisse push button.
- No active common Input caller supplies native numeric size; its old type remains accepted for native-prop spreads, while actual control geometry uses SDK sizes. Width belongs to layout.
- SDK per-item attributes are not public. SegmentedControl option marks are on label spans, which the SDK copies into aria-hidden lens layers. Interaction checks scope to the actual radio; do not count raw marker copies.
- Rich ChoiceField retains its native accessible listbox controller for literal text, async icon/aside previews, commands and multi-selection. Input and menu surface are SDK Input/Glass. Its multiline case is a native auto-height textarea on SDK Glass because Glisse has no Textarea. Rich popovers portal into the owning native dialog via OverlayPortalContext. This composite does not claim SDK Combobox's opening/selection motion.
- Toolbar arbitrary React children cannot safely be flattened into ToolbarItem descriptors: that would drop refs, Radix trigger attributes and caller event data. Descriptor callsites can use GlassToolbar directly for the one-piece grouped SDK material.
- OS file/color pickers and native Sequoia system-material controls are deliberate native paths owned by coordinator/navigation, not a second optical layer.

## Validation

Direct `npm run test:types` and complete `npm run test:unit` passed after the controls and composites batches. A shared useSyncExternalStore pointer subscription preserves server rendering and avoids a media-query listener per button. No generate/native/release build hooks ran.

`node scripts/check-glisse-controls.mjs`: actual SDK roots, default-button form behavior, submit, loading/disabled/icon controls, native ref/focus/input/currentTarget/IME, SDK search clear, switch and range/segment keyboard; desktop and touch.

`node scripts/check-glisse-composites.mjs`: checkbox/indeterminate/radio, stepper bounds and single pointer increment, native select, known/unknown progress, spinner, glass buttons/toolbar, plain entity filtering, literal free text, multi/command/multiline choices and owning-dialog portal; desktop and touch.

Artifacts default to `/Volumes/disk0/Khor/caches/tmp/glisse-controls-20261204`. Both suites pass installed Chromium and Playwright WebKit 27.2 (revision 2388), desktop and touch. They also exercise the actual ConfigSections numeric-choice row through a simulated settings backend, including its nonnumeric off endpoint. These isolated checks do not establish final whole-app appearance or real Safari/iOS behavior; those remain integration acceptance.

## Pane search adoption

SideFind and PaneBar’s plain search branch use real SDK SearchField, including its icon, clear control and retained native input ref/focus. PaneBar’s side keyboard hint is SDK trailing content. Custom tokenized Omnibox behavior and the action/filter menu remain their owners’ composites. IME composition and WebKit keyCode229 are checked before Escape/Enter handling.

`node scripts/check-glisse-pane-search.mjs` (also `KHOR_BROWSER=webkit`): actual production SideFind/PaneBar, controlled query, SDK clear preserving input focus, leading and plus actions, IME229/composition, first Escape clearing/second closing with focus return, and Enter dismissing only on coarse pointers. Desktop/touch pass on both engines.

## Caller control cleanup

Removed 74 legacy geometry/material class literals in the delegated business-control files; excluded coordinator-active and navigation-owned files. Public SDK icon props now carry 22 leading icons, so the SDK owns their sizing and icon-only seats. Input monospace text for network endpoints/hex values and terminal search remains a semantic typography exception; state/danger/selected ink uses public tint where converted. SDK GlassCircle/GlassItem now expose the SDK Button props (except their Khor size contract).

History search snippets are explicit native result rows because a wrapped, potentially many-line search result is not a fixed-height push button. History rail bookmark actions are SDK icon buttons. No permission, backend, selection, cancellation or search-controller behavior changed.

Types and composite Chromium/WebKit desktop/touch checks pass. After merging the integration baseline, complete unit execution stops at the navigation px gate (FloatNav/LandingStrip literal control-width values); that unrelated gate was not weakened. All 45 commands after that gate were run separately and passed. Coordinator/navigation own the token correction and full integration rerun. Detailed candidates and removals are in the private controls artifact directory.

## Token and completion composites

Omnibox uses one actual SDK Glass surface around its native token/literal input controller. Token removal and clear-all are native internal actions on that same surface, avoiding nested glass buttons. Clear-all still removes both text and selected filter tokens. No generic Combobox replaces path-prefix, literal text, chip, Tab-completion or Enter-navigation semantics.

OmniMenu’s rich row surface is actual SDK Glass. Ordinary closed menus unmount it. If the retained native presenter keeps rows while the document is hidden, it switches to a bare layout node and restores the SDK material on visibility return. Rows, click release, refs, scroll viewport and the dormant native presenter protocol are preserved.

`node scripts/check-glisse-omnibox.mjs` (also `KHOR_BROWSER=webkit`) passes desktop/touch: no nested glass, token removal and whole-token Backspace, clear-all/focus retention, IME229, Tab completion versus Enter navigation, row release, Escape, hidden bare menu and unmount.

## Final picker and conversation-control audit

Ordinary single text choices now take the real SDK Select path inside PopupButton. This is exercised by the production ConfigSections → PopupRow caller, as well as eligible authentication methods, security/configuration values and agent form enum fields. The adapter keeps native option disabled state, the current persisted key, mouse md32/touch lg40 and onPick. An unknown/empty persisted key is shown as its own disabled current option; it never silently displays the first valid value. The shared browser-gate helpers inspect/select actual native options on this path. Rich cases still use the existing explicit controller when any choice has a preview, short label, note, group or per-item marks, or the caller needs actions, a leading identity, multiple selection or an open-state callback.

The remaining rich ChoiceField callers were reviewed individually:

| Caller | Contract not represented by SDK Combobox/Select |
| --- | --- |
| MachineField | Per-option machine avatar plus connection-status aside |
| ImportMachinePicker | Multiple checked machines, all-scope option, keep-open toggling, identities and status |
| PiAccount credential machine | Per-option machine identity preview |
| PiModelField | Literal/manual model IDs retained on blur/Enter, separate model labels/IDs and capability asides |
| KhorAgentSettings account | Account/home aside plus an add-account action with a separate overlay transition |
| NewSessionPage launch | Multiline literal command, selected command/agent identity and command actions |

Async items alone are **not** an API gap: SDK Combobox exposes inputValue/onInputValueChange and accepts updated items. Provider and draft choices already use it; their mouse/touch field sizes now follow the same md32/lg40 contract. The reason to retain each rich controller is the concrete row rendering or literal/multiple/action contract above. SDK Combobox `leave()` restores the selected label and Enter chooses its active match, which would change manual model-ID semantics; it has no custom option renderer or multiple-value API.

Composer ModeSeat and SessionPreferences model/effort triggers now render actual shared SDK Buttons, including their press response and public icon/tint props. The former native-button CSS height, fill/hover/focus and icon-size overrides were removed. Fixed permission choices remain disabled and permission descriptions remain attached to their radio rows. Their menus retain the rich radio/page controller: SDK Menu has an icon-only trigger and action descriptors, with no current-value trigger, radio/checked item API, groups, submenus, controlled page navigation or caller close/focus callbacks. SDK Select has string-only native options. The retained content uses the common actual SDK Glass adapter; this does not claim native SDK Menu's morphing animation. Explicit exception markers identify the two menu contracts.

AddSeat's settings submenu now uses shared DropdownMenuSubContent (dependency d1aabec2d): its Portal stays in the owning native overlay, with real SDK Glass and MenuViewport. Raw Radix Sub/SubTrigger remain the submenu's accessibility/keyboard controller because SDK Menu has no submenu API.

The remaining raw input inventory contains OS file/color pickers, read-only Markdown task boxes, content-engine fields (PageField/Omnibox) and text-in-place EditableName. None is an ordinary unconverted settings input: inline rename depends on native text geometry/selection, token/address fields have their own literal/chip controller and SDK material, and document task boxes are rendered content. Numeric font/page/network editing already uses SDK Input where incomplete numeric drafts and commit keys must remain editable; the count-like ConfigRows case uses SDK Stepper.

Focused evidence: the committed composites check now exercises a real ConfigSections text choice through SDK Select and preserves an unknown persisted key; Chromium/WebKit mouse+touch pass. Source types and the complete unit suite pass. A private source-Vite probe under `/Volumes/disk0/Khor/caches/tmp/glisse-controls-final-20261204` checks actual ModeSeat/AcpHeader permission, model and effort callbacks, disabled fixed permissions, keyboard return and 32/40 geometry with the real app styles. Whole-App Lab and true Safari composition remain the coordinator's integration acceptance.
