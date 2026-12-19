// Device-local appearance, navigation order and general session notification choices.
import {type ReactNode} from "react";
import {useListReorder} from "@/hooks/use-list-reorder";
import {IconBrowser,IconDevices,IconFiles,IconGrip,IconQuota,IconSessions} from "@/components/icons";
import {Slider} from "@/components/settings/Slider";
import {PopupRow} from "@/components/settings/PopupRow";
import {SwitchRow} from "@/components/settings/SwitchRow";
import {gui} from "@/gen/catalog";
import {useNarrow} from "@/hooks/use-narrow";
import {FINISHED_CHOICES,setFinishedAfter,useFinishedAfter} from "@/lib/finished";
import {lasting} from "@/words";
import {NAV_SHOWN,rememberNavOrder,useNavOrder,type NavKey} from "@/lib/nav-order";
import {UI_STEPS,setTypeSize,useTypeSize} from "@/lib/type-size";
import {cn} from "@/lib/utils";
import {MoreSection} from "@/views/more/MorePage";

const ROW = "flex items-center gap-row px-row py-in";

/** 界面字号: follows the system, or a slider of iOS's seven sizes. */
export function TypeSizeSection() {
  const t = useTypeSize();
  return (
    <MoreSection name="type-size" label={gui.type_size}>
      <SwitchRow
        name="ui-size-system"
        label={gui.size_system}
        on={t.followSystem}
        onToggle={() => setTypeSize({ ...t, followSystem: !t.followSystem })}
      />
      {/* Only while the switch is off (the owner: a control that cannot
          be used now is not drawn, never dimmed). */}
      {!t.followSystem && (
        <div data-setting-row="slider" data-setting-row-name="ui-size" className={ROW}>
          <Slider
            label={gui.ui_size}
            min={0}
            max={UI_STEPS.length - 1}
            value={t.uiStep}
            ticks={UI_STEPS.length}
            onChange={(uiStep) => setTypeSize({ ...t, uiStep })}
            small={<span className="text-caption">A</span>}
            large={<span className="text-title-lg font-body">A</span>}
          />
        </div>
      )}
    </MoreSection>
  );
}

/** 完成通知 — 会话's (UX-16): how long a session must have run before its
    finishing is announced. This face's own setting (`lib/finished`). */
export function FinishedNotifyRow() {
  const finishedAfter = useFinishedAfter();
  return (
    <PopupRow
      name="finished-notify"
      label={gui.finished_notify}
      value={String(finishedAfter)}
      choices={FINISHED_CHOICES.map((n) => ({
        value: String(n),
        label: n === 0 ? gui.finished_notify_off : gui.finished_notify_after(lasting(n * 1000)),
      }))}
      onPick={(n) => setFinishedAfter(Number(n))}
    />
  );
}

const NAV_GLYPH: Record<NavKey, () => ReactNode> = {
  devices: () => <IconDevices />,
  sessions: () => <IconSessions />,
  quota: () => <IconQuota />,
  workspaces: () => <IconFiles />,
  browser: () => <IconBrowser />,
};

const navName = (key: NavKey): string =>
  ({
    devices: gui.devices_tab,
    sessions: gui.sessions_tab,
    quota: gui.accounts_tab,
    workspaces: gui.workspaces_tab,
    browser: gui.browser_tab,
  })[key];


/**
 * 底部导航: the five landings in the bar's order, the first three over a
 * 「更多」 rule and the rest under it. A row is dragged by its grip (a
 * pointer of any kind); the grip also takes ↑ and ↓ from the keyboard.
 * Local rows preview each move; release stores the order and the bar follows (`useNavOrder`).
 */
export function NavOrderSection() {
  const narrow = useNarrow();
  const order = useNavOrder();
  const reorder=useListReorder({ids:order,onReorder:rememberNavOrder});

  return (
    <MoreSection name="nav-order" label={narrow ? gui.nav_order : gui.nav}>
      {/* The sentence and the 更多 rule are about the narrow bar, which
          seats three and folds the rest; the wide strip seats every
          landing, and there the rows only set its order (the owner). */}
      {narrow && (
        <div data-setting-note className="text-callout text-muted-foreground">
          {gui.nav_order_note}
        </div>
      )}
      <div ref={reorder.ref} {...reorder.handlers} data-nav-order className="flex flex-col">
        {reorder.order.map((key, i) => {
          const Glyph = NAV_GLYPH[key];
          return (
            <div key={key} className="flex flex-col">
              {narrow && i === NAV_SHOWN && (
                <div data-nav-order-fold className="flex items-center gap-2.5 px-row pt-in pb-xxs text-caption text-tertiary">
                  <span>{gui.rail_more}</span>
                  <span className="h-px flex-1 bg-border" />
                </div>
              )}
              <div
                data-nav-order-row={key}
                {...reorder.item(key)}
                className={cn(
                  // A row of the card (`app.css` `[data-nav-order-row]`):
                  // its inset and its hairline, so the glyph stands on
                  // the column's line and the line ends on its edge.
                  "flex min-h-touch items-center gap-row [&_svg]:size-nav-glyph",
                )}
              >
                <Glyph />
                <span className="min-w-0 flex-1 text-body">{navName(key)}</span>
                <button
                  type="button"
                  data-nav-grip
                  aria-label={navName(key)}
                  aria-keyshortcuts="ArrowUp ArrowDown"
                  // Round, and its ring drawn inside the row (W-V6): it was
                  // square and cut off by the row's top.
                  className="grid min-h-touch min-w-touch flex-none cursor-grab touch-none place-items-center rounded-full text-tertiary focus-visible:-outline-offset-2 [&_svg]:size-4"
                  {...reorder.grip(key)}
                >
                  <IconGrip />
                </button>
              </div>
            </div>
          );
        })}
      </div>
    </MoreSection>
  );
}

export {TerminalSection} from "./TerminalSettings";
