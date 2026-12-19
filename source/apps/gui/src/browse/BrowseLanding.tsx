import {Button as GlassButton} from 'glisse';
import {ScrollArea} from '@/components/ScrollArea';
import {PageHistory,PageReload,usePageSteps} from '@/browse/PageControls';
import {focusPageAddress} from '@/lib/page-address-focus';
import { fileManagerLabel } from "@/lib/file-actions";
// A browsing landing, whole: tabs, an address bar, and whatever the open
// tab is showing.
//
// **One shell, one per landing that browses** (docs/UX.md 浏览型,
// docs/DESIGN.md for what it owns and what a kind must bring).
//
// # The tabs are a column now (docs/SHELL.md 第 2 条, 2026-09-20)
//
// 「浏览器改版为侧边栏. 标签页移动到侧边栏, 参考chrome的最新模式.」— the
// user, with Chrome's vertical tabs as the picture: a column of tabs on
// the left, each a face and a name with a close on it, a 「+」 at the
// foot, the page filling the rest and the address bar above it.
//
// **The 「+」 is at the head now, beside a search box** (docs/SHELL.md
// 第二轮, 2026-09-21): every sidebar has one look, this one included.
//
// ⚠️ **This overturns what this file used to argue, and the old
// argument is worth keeping because it was not wrong about its own
// subject.** It said a browsing landing has no list pane: 会话 and 机器
// are lists a person keeps an eye on, so their list is furniture, while
// a place is not watched but walked — 「which machine」 is a step on the
// way, and a permanent column of machines is a column spent on a
// question the tab answered the moment it opened.
//
// Every word of that is about **a column of machines**, which is what
// the first version of this landing had. A column of **tabs** is not
// that: it is the thing a person keeps an eye on here, exactly the way
// the sessions list is on its own landing — what is open, which one is
// in front, what to close. So the landing did not stop being 浏览型; it
// grew the one list it turns out to have.
//
// **And the column is `TabSwitcher`, the component the narrow face was
// already using.** Chrome's vertical tab is a face, a name, a second
// line and a close — which is the switcher's row, drawn for a phone
// two batches ago. One component, two seats: a pane on the wide face
// and a screen on the narrow one. A second drawing of it would be the
// failure `PaneBar`'s head warns about, one landing over.
//
// **What left with the strip**: `TabStrip` is not drawn here any more,
// and neither is the way into the switcher on the wide face (`onSwitch`,
// `TabCount`) — the column *is* every tab at once, at every number of
// tabs, so the condition the strip's switcher existed for cannot arise.
// The strip is still one component and still has two customers (the
// sessions landing and the workspace's files).
//
// One tab is (a machine, a place). That pair is the tab's whole
// identity, it is what the strip titles, what the address bar draws,
// and what survives a reload (`useBrowseTabs`) — one fact with three
// faces, held in one place so they cannot disagree.
//
// **What is not here is as deliberate as what is.** Nothing in this
// file knows what a place looks like: no slash, no URL, no listing. All
// of that arrives through `kind`, which is what lets the second
// browsing landing be a descriptor rather than a second copy of this.
import { useEffect, useRef, useState, type ReactNode } from "react";

import { onPageWord, openLink, openTab, pageDeck, pageGround, pageStep, recentVisit, reveal, type DeviceRow } from "@/api";
import { revealHere } from "@/views/chat-files";
import { lastPageMachine, PageField, reachable, rememberPageMachine } from "@/browse/PageField";
import { nativeDeckHere, readDeck, seatControl, openDeckOverview } from "@/lib/native-deck";
import { singleExitPages } from "@/lib/here";
import { retargetPageTabs, switchPageExitFor, usePageExit } from "@/lib/page-exit-wiring";
import { pageFail, type PageFail } from "@/browse/page-fail";
import { pageDownload, type PageSaid } from "@/browse/page-download";
import { Tabs } from "@/browse/Tabs";
import type { TabFace } from "@/browse/TabStrip";
import type { BrowseKind, HeldTab } from "@/browse/kind";
import type { BrowseTab, BrowseTabs } from "@/browse/use-browse-tabs";
import { useLoading } from "@/browse/use-loading";
import { IconPlus } from "@/components/icons";
import { GlassCircle } from "@/components/Glass";
import { SideFind } from "@/components/SideFind";
import { BarSeat, SessionScreen } from "@/components/SessionBar";
import { FOLD_AT, foldStep, inkOver, UnfoldHold, type DeckInk, type FoldMemo } from "@/lib/deck-fold";
import { usePageIcons } from '@/hooks/use-page-icons';
import { pageKind } from "@/components/SessionFace";
import { ListPane } from "@/components/ListPane";
import {Region} from '@/components/Region';
import {EmptyState,RegionState} from '@/components/RegionState';
import {Button} from '@/components/ui/button';
import { PaneBar } from "@/components/PaneBar";
import type { RowAction } from "@/components/RowMenu";
import { SideList, type SideRow } from "@/components/SideList";
import type { PaneWidth } from "@/hooks/use-list-width";
import { gui, menu } from "@/gen/catalog";
import { useTabHost } from "@/lib/shortcuts";
import { ago, groupLabel } from "@/words";

/** A page's kind mark, on its machine's face — in the list and on its tab
    (the redesign): the face says which machine, the mark that it is a
    page, the way a session wears its kind. */
/** A page's host, as a person names a site (`www.baidu.com`); the
    address as it stands when it is not a URL. */
function hostOf(path: string): string {
  try {
    return new URL(path).host || path;
  } catch {
    return path.replace(/^https?:\/\//i, "").replace(/\/.*$/, "");
  }
}

/** **The pill's word for a page** (UX-35 §4, the owner 2026-10-06: iOS
    Safari's compact bar): the host alone — no scheme, no `www.`, no path
    — with its port kept (`localhost:5467`). `""` for a place that is not
    an http(s) page, which keeps its leaf (`tabLabel`). An address typed
    without its scheme reads as the http one it opens. */
function pillHost(path: string): string {
  const at = /^[a-z][a-z0-9+.-]*:\/\//i.test(path) ? path : /^[\w.-]+(?::\d+)?(?:[/?#]|$)/.test(path) ? `http://${path}` : "";
  try {
    const u = new URL(at);
    return u.protocol === "http:" || u.protocol === "https:" ? u.host.replace(/^www\./i, "") : "";
  } catch {
    return "";
  }
}

/** **The site's icon, where there is one** (UX-22, the owner 2026-10-05:
    every row wore khor's browser glyph): the mark on the machine's face is
    the page's favicon once it has been fetched — this window, or any
    time before (the node keeps them, `favicons.json`) — and the browser's
    mark only before or without one. The mark itself is the assembly's
    (`pageKind`, UX-32). ⚠️ 墓碑 (2026-10-02 → UX-22): the browser's mark
    on every row. */
const markOf = pageKind;

/** What a tab calls itself: the way a browser tab wears a page's title
    rather than its URL. A machine with nothing open on it wears its own
    name; a tab pointed nowhere wears the word for what it is. */
function tabLabel(kind: BrowseKind, place: string, machine: DeviceRow | null): string {
  if (!machine) return gui.new_tab;
  if (!place) return machine.name;
  return kind.leafOf(place);
}

/** The stand-in for a kind that holds nothing, so the shell calls one
    hook either way (`BrowseKind.useHeld`). It takes the list it is not
    going to read, because a signature that differed would let the two
    drift. */
function holdsNothing(_open: readonly HeldTab[]): void {}

export function BrowseLanding({
  kind,
  devices,
  tabs,
  narrow,
  pane,
  caption,
  screen = "list",
  onOpen,
  onBack,
  bare,
  homeOf,
}: {
  /**
   * **Drawn inside the session's 附栏** (UX-37 §6, UX-39 §3, UX-40,
   * narrow only): the list is the tabs opened from `here` (a session's
   * id) under the 附栏's one head and its find row — this session's pages,
   * ＋ a new page that is this session's (UX-40 §1). A page wears the main
   * area's narrow deck at the 附栏's foot: ‹ · ← → host ↻ · the tabs
   * circle with this session's pages, no native deck (the session's deck
   * is away while the sheet is up; UX-40 §4), folding as the main area's
   * does (UX-43 §4). ⚠️ 墓碑 (UX-37 §6 → UX-40 §4): ‹ and the host in a
   * head at the page's top. ⚠️ 墓碑 (UX-40 §4 → UX-43 §4): never folded
   * in the 附栏 — the lead's default, not the owner's.
   * ⚠️ 墓碑 (UX-37 §1 → UX-39 §3): ‹ from the slice to every tab (`here:
   * null`, 全部网页).
   */
  bare?: { here: string };
  /** A session's machine, by name: the first of the address editor's
      machine chips (UX-42 row 13). */
  homeOf?: (session: string) => string | null;
  /** Narrow only: which of the pair is up — the tabs or the page — and
      the shell's two moves between them. */
  screen?: "list" | "detail";
  onOpen?: () => void;
  onBack?: () => void;
  /** 过期 / 离线: the shell's one line for R0's right end, after the
      address bar (`Region caption`; components/RegionState). */
  caption?: ReactNode;
  /**
   * Which kind of browsing this is.
   *
   * **Must not change under a mounted landing** — `kind.useSecond` is a
   * hook, so a swap would change which hooks run. `App.tsx` keys this
   * on `kind.kind`, which makes a swap a remount instead.
   */
  kind: BrowseKind;
  devices: DeviceRow[];
  tabs: BrowseTabs;
  narrow: boolean;
  /**
   * The tab column's width, **the shell's own** (`components/ListPane`,
   * docs/SHELL.md 第 6 条).
   *
   * It is the same object the rail toggles, which is what makes 「再按
   * 一次收起」 work here too (第 4 条) — this was the one landing left
   * out of that rule, and it was left out because it had no column to
   * put away rather than by anybody's decision. `null` on the narrow
   * face, where there is one screen and nothing beside it.
   */
  pane: PaneWidth | null;
}) {
  const exitState = usePageExit();
  /**
   * Whether the switcher's **screen** is up. Narrow only, and this time
   * that really is a fact about the face rather than a condition read
   * as one.
   *
   * ⚠️ **It was on both faces for two batches, and the reason it is not
   * any more is the tabs moving into a column** (第 2 条). The wide
   * face's switcher existed because the strip stopped showing every tab
   * as soon as it scrolled (tokens.css `--tab-w`: fixed stubs, so it
   * scrolls rather than shrinks) — a switcher was the answer to 「too
   * many to find one in」, which is a question about the number of tabs
   * and not about the width of the window. A column scrolls **down**
   * and shows every tab at every number of them, so the question cannot
   * arise there and a second way in would be clutter over something
   * that is not hidden. That was this file's original judgment, and it
   * is true again for a reason it was not true for before.
   */
  /** Narrow: the list was chosen from, or ＋ was pressed — the page is
      the next screen (the shell's list ⇄ detail pair). */
  const opened = () => onOpen?.();
  // ⌘W, ⌃⇥ / ⌃⇧⇥ on this landing's tabs (`lib/shortcuts`, 2026-09-28): the
  // tab in front closes through the same node action as its row menu;
  // the steps walk the column's order.
  useTabHost(
    tabs.ready
      ? {
          count: tabs.tabs.length,
          front: true,
          close: () => {
            tabs.close(tabs.current.id).catch(() => {});
          },
          step: (by) => {
            const at = tabs.tabs.findIndex((t) => t.id === tabs.current.id);
            const next = tabs.tabs[(at + by + tabs.tabs.length) % tabs.tabs.length];
            if (next !== undefined) tabs.focus(next.id);
          },
        }
      : null,
  );
  /** What the column's search box holds (docs/SHELL.md 第二轮). This
      screen's, like every other pane's query — a filter over rows that
      are already here, not a question for the node. */
  const [query, setQuery] = useState("");
  /** A row action the node refused, in its own sentence, by tab and
      action — `RowMenu`'s `note`: it outlives one opening of the menu,
      so it is kept here and not there. The one a person meets is
      「删除」 on a pinned tab (`khor_node::tabs::close`). */
  const [refused, setRefused] = useState<Map<string, string>>(new Map());
  // ⚠️ 墓碑 (the redesign, 2026-10-02): each row's mark was its site's
  // favicon, fetched and kept (`pageIcon`, `fetchPageIcons`). A row's face
  // is the machine the page goes through now, and its mark the browser's
  // kind, the way a session row carries its kind (the owner: 「现在完全不
  // 知道是在那台机器」).
  /** Which tabs are loading, for the breath on their rows (docs/SHELL.md
      第十二轮). Kept by the landing rather than by the body, because the
      body is only ever mounted for the tab in front and a tab loading
      behind one has to breathe too. */
  const load = useLoading(tabs.tabs.map(tab => tab.id), tabs.current.id);
  const pageIcons = usePageIcons();
  const iconOf = (t: {path: string}) => pageIcons.iconOf(t.path);
  // An element, never a call — see `BrowseKind.Body`.
  const Body = kind.Body;
  // What the kind is holding on the machines the tabs name, so it can
  // give back what nothing points at any more (`BrowseKind.useHeld`).
  // A kind that holds nothing gets a hook that does nothing, rather than
  // a call the shell makes only half the time: `kind` is one object for
  // the life of this landing (`PAGES`, `FILES` are module constants),
  // which is what lets either be called unconditionally here.
  const useHeld = kind.useHeld ?? holdsNothing;
  useHeld(
    tabs.tabs
      .filter((t): t is BrowseTab & { device: string } => t.device !== null)
      .map((t) => ({ id: t.id, device: t.device })),
  );

  const deviceOf = (id: string | null) => (id ? (devices.find((d) => d.id === id) ?? null) : null);
  // Desktop/iOS let each tab carry its own exit. On Android's process-wide
  // proxy there is one exit for the whole face; the broker owns it and every
  // tab follows it. While switching, no machine is offered, so no body opens
  // on the outgoing proxy.
  const machine = deviceOf(singleExitPages ? exitState.exit?.deviceId ?? null : tabs.current.device);

  useEffect(() => {
    if (!singleExitPages || !tabs.ready || exitState.switching) return;
    if (exitState.exit) {
      // A tab written by another process (CLI, another window) may still name
      // an old device. Bring it to the settled exit before anyone opens it.
      if (tabs.tabs.some((t) => t.device !== exitState.exit!.deviceId)) {
        void retargetPageTabs(exitState.exit).catch(() => {});
      }
      return;
    }
    if (exitState.error) return;
    const here = tabs.current.device ? deviceOf(tabs.current.device) : null;
    const avail = reachable(devices);
    const last = lastPageMachine();
    const lastRow = last ? deviceOf(last) : null;
    // On a cold start the device table can arrive before the hop probe fills
    // in (`hop === null`). Falling back to this phone at that instant would
    // silently retarget every host-lab tab to direct and persist that choice.
    // Wait for the probe when the exit we are about to use is only unknown;
    // a genuinely quiet/paused row still falls back as before.
    if (here && !here.me && !here.paused && here.hop === null) return;
    if (!here && lastRow && !lastRow.me && !lastRow.paused && lastRow.hop === null) return;
    const pick = (here && avail.some((d) => d.id === here.id) ? here : undefined)
      ?? avail.find((d) => d.id === last)
      ?? avail.find((d) => d.me)
      ?? avail[0];
    if (pick) void switchPageExitFor(pick).catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tabs.ready, tabs.tabs, tabs.current.device, devices, exitState.exit, exitState.switching, exitState.error]);

  /** Choosing a machine. Desktop/iOS point this tab; the single-exit face
   * first closes every page and retargets every persisted tab, and only then
   * lets the caller point the current tab. A refused switch leaves the old
   * tabs untouched. */
  const chooseExit = async (d: DeviceRow, place: string, title = "") => {
    if (!singleExitPages) {
      tabs.goTo(d.id, place, title);
      return;
    }
    try {
      await switchPageExitFor(d);
    } catch {
      return;
    }
    tabs.goTo(d.id, place, title);
  };

  // Native pages may report title and went in either order within one frame.
  // Each callback reads the other field from this optimistic route rather than
  // from the last React render, so a late title cannot put the old path back.
  const route = useRef({ id: tabs.current.id, path: tabs.current.path, title: tabs.current.title });
  useEffect(() => {
    route.current = { id: tabs.current.id, path: tabs.current.path, title: tabs.current.title };
  }, [tabs.current.id, tabs.current.path, tabs.current.title]);
  const routePlace = (place: string) => {
    if (!machine) return;
    const same = route.current.id === tabs.current.id;
    const title = same ? route.current.title : tabs.current.title;
    if (same) route.current.path = place;
    tabs.goTo(machine.id, place, title);
  };
  const routeTitle = (title: string) => {
    if (!machine) return;
    const same = route.current.id === tabs.current.id;
    const path = same ? route.current.path : tabs.current.path;
    if (same) route.current.title = title;
    tabs.goTo(machine.id, path, title);
  };

  // Page rows share the other lists' pin and delete actions. Deleting a
  // pinned page is one close request; the node updates the ledger atomically.
  const menuOf = (t: BrowseTab): RowAction[] => {
    const k = (action: string) => `${t.id}:${action}`;
    const answered = (action: string) => (p: Promise<void>) =>
      p.then(
        () =>
          setRefused((m) => {
            if (!m.has(k(action))) return m;
            const next = new Map(m);
            next.delete(k(action));
            return next;
          }),
        (e: unknown) => {
          setRefused((m) => new Map(m).set(k(action), String(e instanceof Error ? e.message : e)));
          // Rejecting is how an action says it did not happen (`RowMenu`).
          throw e;
        },
      );
    return [
      {
        key: "pin",
        // What pressing it does, so the opposite of the tab's state —
        // every row's pin says it this way.
        label: t.pinned ? gui.unpin : gui.pin,
        note: refused.get(k("pin")),
        run: () => answered("pin")(tabs.pin(t.id, !t.pinned)),
      },
      // A tab pointed nowhere has nothing to copy, and an item that
      // would put an empty string on the clipboard is not offered.
      ...(t.path
        ? [{ key: "copy-place", label: kind.words.copy, run: () => navigator.clipboard.writeText(t.path) }]
        : []),
      // **Only on a tab that goes out of this machine**: a borrowed page
      // handed to the system browser would leave through a different
      // network, and that is a different page (`open_link`).
      ...(t.path && deviceOf(t.device)?.me
        ? [{ key: "open-outside", label: gui.open_in_browser, run: () => openLink(t.path).then(() => {}) }]
        : []),
      // 删除 last, behind a line (2026-09-28 audit 第 16 条, Apple HIG).
      {
        key: "close",
        label: kind.kind === "page" ? gui.delete : gui.close,
        destructive: kind.kind === "page",
        note: refused.get(k("close")),
        run: () => answered("close")(tabs.close(t.id)),
      },
    ];
  };

  /**
   * Every tab as a row of the one sidebar list (`SideList`, docs/SHELL.md
   * 第四轮): the column on the wide face, the screen on the narrow one.
   * The pinned group, its fold and the box's rule are that list's.
   */
  const side: SideRow[] = tabs.tabs.map((t) => {
    const d = deviceOf(t.device);
    const label = tabLabel(kind, t.path, d);
    const on = t.id === tabs.current.id;
    // 「标题是网页的标题而非网址, 副标题是现在的网址, 但不用显示http(s)://」
    // (docs/SHELL.md 第四轮, Chrome's own arrangement): the page's own
    // title when it has said one, else the bare address, else what a tab
    // pointed nowhere is called.
    // A site's root reads as its host, the way Chrome prints it.
    const host = hostOf(t.path);
    return {
      id: t.id,
      group: t.pinned ? "pin" : "",
      pinned: t.pinned,
      face: { machine: d?.face ?? null },
      // **The same ring a 忙碌 session wears** (docs/SHELL.md 第十二轮:
      // 「用同一个光晕…不新造一种转圈」) — one state word, one look,
      // and the reduced-motion guard comes with it (`app.css`). Only
      // this row: the strip's own tab is 80 wide and has no room for a
      // ring around its face (第十二轮 第 3 条).
      halo: load.busy(t.id) ? "busy" : undefined,
      // The machine's face with the site's icon on it, as a session row
      // wears its kind (`FaceMark`, on the face or its corner by 外观).
      mark: markOf(iconOf(t)),
      // **The page's title over its host** (F2.4; N16, W22): one line
      // where the two would say the same thing.
      title: (
        <span data-tab-label data-tab-name className="block truncate">
          {t.title || host || label}
        </span>
      ),
      name: t.title || host || label,
      // **UX-48** (the owner 2026-10-07): bottom-left where it is — the
      // address without its scheme (第四轮); no state on the right;
      // bottom-right how long ago it was last opened.
      // ⚠️ 墓碑 (F2.4): the host alone, and only where the title differs.
      sub: t.path ? (
        <span data-tab-where className="block min-w-0 truncate">
          {t.path.replace(/^https?:\/\//i, "")}
        </span>
      ) : undefined,
      corners: { bottom: t.touched > 0 ? <span data-tab-opened>{ago(t.touched)}</span> : undefined },
      // What the row shows — its name and its place — and nothing else.
      find: `${label} ${t.title} ${t.path}`,
      selected: on,
      menu: menuOf(t),
      // Page swipes use the menu's pin/delete pair in both list hosts.
      swipe: bare && kind.kind !== "page" ? { key: "close", label: gui.close, run: () => tabs.close(t.id) } : undefined,
      onOpen: () => {
        tabs.focus(t.id);
        opened();
      },
      // ⚠️ 墓碑 (the redesign, 2026-10-02, the owner: one act, one home):
      // an unpinned row carried a ×, a pinned one an empty seat. Closing a
      // page is the row's menu's 删除 — right-click, or a long press —
      // like every other list's row acts.
      rowData: { "data-switch-tab": t.id, "data-on": on, "data-pinned": t.pinned },
      openData: { "data-switch-open": t.id },
    };
  });

  /** The open page's machine: chosen first, then the address (the
      owner: 「点击框，弹出可选机器，选择一个机器…然后，用户再输入地址」).
      Choosing another on an open page reloads the same address through
      it — the body is keyed by the machine, so it opens again. */
  const field = (
    <PageField
      key={tabs.current.id}
      tab={tabs.current.id}
      machine={machine}
      devices={devices}
      at={tabs.current.path}
      onGo={(place, d) => { void chooseExit(d, place); }}
      onMachine={(d) => { void chooseExit(d, tabs.current.path, tabs.current.title); }}
      // A blank tab is somewhere to type an address (UX-45 §2).
      autoFocus={!tabs.current.path}
    />
  );

  const steps=usePageSteps(tabs.current.id,narrow);
  /** **The row folds while the page is read** (round UX-3 §3): down past
      the fold's threshold folds it, a scroll up by a hand's width or the
      top of the page brings it back — the phone page's `page:scroll`. */
  const [folded, setFolded] = useState(false);
  /** The strip pressed holds the deck through the flick (`UnfoldHold`). */
  const hold = useRef(new UnfoldHold());
  const pageLoading = load.busy(tabs.current.id);
  const pageShare = load.share(tabs.current.id);
  const pageState = load.state(tabs.current.id);
  /** **Why the page could not be opened** (UX-22), until the next load
      starts: said in the pill (narrow) or the caption (wide), with 重试. */
  const failed: PageFail | null = pageState?.phase === "failed" ? pageFail(pageState.error) : null;
  /** **What the page's download did** (UX-42 §16): never silent — said
      where the caption stands until the next load or the next word. */
  const [said, setSaid] = useState<PageSaid | null>(null);
  const [finder, setFinder] = useState(false);
  useEffect(() => void revealHere().then(setFinder), []);
  /** **The folded capsule's ink, from the page's own ground** (UX-29):
      the phone's native page is asked what it paints under the capsule
      (`pageGround`, as the fold happens and a few times a second as the
      page scrolls on) and answers `page:ground`; the DOM cannot see into
      it. Dark ink until the page says otherwise (a white page). */
  const [ink, setInk] = useState<DeckInk>("dark");
  const askedAt = useRef(0);
  const askGround = () => {
    const bar = document.querySelector<HTMLElement>("[data-session-bar][data-native-deck]");
    const cap = bar?.querySelector<HTMLElement>("[data-deck-strip]");
    if (!bar || !cap) return;
    const c = cap.getBoundingClientRect();
    void pageGround(tabs.current.id, bar.getBoundingClientRect().bottom - (c.top + c.height / 2)).catch(() => {});
  };
  useEffect(() => {
    setFolded(false);
    setSaid(null);
    setInk("dark");
    const id = tabs.current.id;
    // The one deck rule (UX-13, `lib/deck-fold`): a page rests at its top,
    // and the top's first hand's width still counts as rest.
    const memo: FoldMemo = { turned: null };
    const offScroll = onPageWord("page:scroll", id, (t) => {
      const [y, way] = t.split(",");
      const at = Number(y);
      if (!Number.isFinite(at)) return;
      const next = foldStep(memo, at, way === "down", FOLD_AT);
      if (!hold.current.allows() && next === true) return;
      if (next !== null) setFolded(next);
      const now = performance.now();
      if (now - askedAt.current > 250) {
        askedAt.current = now;
        // After the fold's own render, so the capsule is there to measure.
        requestAnimationFrame(askGround);
      }
    });
    const offGround = onPageWord("page:ground", id, (t) => setInk(inkOver(t)));
    const offDown = onPageWord("page:download", id, (t) => setSaid(pageDownload(t)));
    return () => {
      offScroll();
      offGround();
      offDown();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tabs.current.id]);
  useEffect(() => {
    if (!pageState) return;
    if (pageState.phase === "opening" || pageState.phase === "started") {
      setSaid(null); setFolded(false);
    }
  }, [pageState?.view, pageState?.navigation, pageState?.phase, pageState?.error]);

  /** Whether this tab has somewhere to be: its ← → and reload are drawn
      then, and the editor is not needed to start. */
  const somewhere = !!(machine && tabs.current.device && tabs.current.path);
  /** The failure, where the caption stands — the pill's end narrow, the
      tabs row's end wide — never silence (UX-22). 重试 goes where the load
      failed to go. */
  const failedWord = failed && (
    <span data-page-failed className="flex min-w-0 items-center gap-in">
      <span data-page-failed-word title={failed.detail || failed.url || undefined} className="min-w-0 truncate text-caption text-muted-foreground">
        {/* The phone's pill has room for the reason and 重试, not the
            whole sentence (measured: 「打不开：连接被拒绝」 is cut to
            「打不开：…」 there). */}
        {narrow ? failed.reason : gui.page_failed(failed.reason)}
      </span>
      {/* An untrusted certificate is passed, not retried (UX-42 §14):
          the same seat, so the phone's native deck draws and presses it
          as 重试 (`native-deck` SEATS). */}
      <GlassButton size="sm" data-khor-glisse="page-retry"
        type="button"
        data-page-retry
        data-page-pass={failed.pass ? "" : undefined}
        onClick={() => {
          void pageStep(tabs.current.id, failed.pass ? "pass" : "retry").catch(() => {});
        }}
      >
        {failed.pass ? gui.page_pass : gui.region_retry}
      </GlassButton>
    </span>
  );
  /** The download's sentence, in the same seat (UX-42 §16); 在访达中显示
      where Finder is in front of the person. */
  const saidWord = said && (
    <span data-page-said className="flex min-w-0 items-center gap-in">
      <span data-page-said-word title={said.reveal} className="min-w-0 truncate text-caption text-muted-foreground">
        {said.text}
      </span>
      {said.reveal && finder && (
        <GlassButton size="sm" data-khor-glisse="page-reveal"
          type="button"
          data-page-reveal
          onClick={() => void reveal(said.reveal ?? "").catch(() => {})}
        >
          {fileManagerLabel()}
        </GlassButton>
      )}
    </span>
  );
  /** **The pill is the address editor** (UX-18, the owner 2026-10-05:
      one deck, no second row): a tap on the pill turns it into the
      machine's face and the address, Go on the keyboard, 取消 beside it.
      A fresh tab opens with the pill already editing. */
  const [editing, setEditing] = useState(!somewhere);
  const addressSurface=useRef<HTMLElement>(null);
  useEffect(() => setEditing(!somewhere), [tabs.current.id]); // eslint-disable-line react-hooks/exhaustive-deps
  /** **The machine defaults to the last one used** (UX-18): a fresh tab
      with no machine takes it, once, if it is still reachable. */
  const defaulted = useRef<string | null>(null);
  useEffect(() => {
    if (singleExitPages || !narrow || !tabs.ready || tabs.current.device || defaulted.current === tabs.current.id) return;
    defaulted.current = tabs.current.id;
    const last = lastPageMachine();
    if (last && reachable(devices).some((d) => d.id === last)) tabs.goTo(last, "", "");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [narrow, tabs.ready, tabs.current.id, tabs.current.device]);
  /** **On an iPhone the deck is drawn natively over the page** (UX-13,
      `lib/native-deck`): read from the DOM deck after every change to it
      and handed to the page, put away while the pill edits the address
      (the DOM deck is the deck then) or where there is no page. A press
      on it comes back as the DOM control it stands for. */
  const native = nativeDeckHere && narrow && tabs.ready && somewhere && !editing && !bare;
  const nativeTab = tabs.current.id;
  /** **The DOM deck's own layout is read again when it changes** (UX-38
      §4): 取消 put the editor away while the keyboard was still up, the
      deck was `display: none` under it (`app.css`, the deck steps aside
      for the keyboard), the reading came back empty, and nothing read it
      again when the keyboard went — the native deck was gone. Any change
      of the deck's box is a reading now. */
  const [laid, setLaid] = useState(0);
  useEffect(() => {
    if (!native) return;
    const bar = document.querySelector<HTMLElement>("[data-session-bar]");
    const deck = bar?.querySelector<HTMLElement>("[data-session-deck]");
    if (!bar) return;
    let first = true;
    const ro = new ResizeObserver(() => {
      // The observer's first call is the box as it already is.
      if (first) first = false;
      else setLaid((n) => n + 1);
    });
    ro.observe(bar);
    if (deck) ro.observe(deck);
    return () => ro.disconnect();
  }, [native, nativeTab]);
  const nativeKey = `${folded}|${ink}|${pageLoading}|${pageShare ?? ""}|${failed?.reason ?? ""}|${said?.text ?? ""}|${JSON.stringify(steps)}|${tabs.current.title}|${tabs.current.path}|${tabs.tabs.length}|${laid}`;
  useEffect(() => {
    if (!nativeDeckHere || !narrow) return;
    if (!native) {
      void pageDeck(nativeTab, null).catch(() => {});
      return;
    }
    let gone = false;
    // After the layout this render made, and after the face's own glyphs
    // have their size.
    const frame = requestAnimationFrame(() => {
      const screen = document.querySelector<HTMLElement>("[data-session-screen]");
      if (!screen) return;
      void readDeck(screen).then((d) => {
        if (!gone && d) void pageDeck(nativeTab, d).catch(() => {});
      });
    });
    return () => {
      gone = true;
      cancelAnimationFrame(frame);
    };
  }, [native, nativeTab, nativeKey, narrow]);
  useEffect(() => {
    if (!native) return;
    return onPageWord("page:deck", nativeTab, (t) => {
      const screen = document.querySelector<HTMLElement>("[data-session-screen]");
      if (!screen) return;
      if (t === "overview") { openDeckOverview(screen); return; }
      if (t.startsWith("swipe:")) {
        // The tabs are a ring, as the DOM band's (UX-49 §2): past the
        // last is the first. One tab: nothing to go to.
        const by = Number(t.slice("swipe:".length));
        const n = tabs.tabs.length;
        const at = tabs.tabs.findIndex((x) => x.id === nativeTab);
        const next = at < 0 || n < 2 ? undefined : tabs.tabs[(at + by + n) % n];
        if (next) tabs.focus(next.id);
        return;
      }
      seatControl(screen, Number(t))?.click();
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [native, nativeTab]);
  /** Where the deck's field draws its list (`pillList` below). */
  const [listSeat, setListSeat] = useState<HTMLElement | null>(null);
  const pickMachine = (d: DeviceRow) => {
    rememberPageMachine(d.id);
    void chooseExit(d, tabs.current.path, tabs.current.title);
  };
  const pillEditor = (
    <PageField
      key={tabs.current.id}
      tab={tabs.current.id}
      machine={machine}
      devices={devices}
      at={tabs.current.path}
      steps={false}
      inPill
      autoFocus={editing}
      // The keyboard put away with the caret out of the field ends the
      // editing, as Safari's does (the face and the list keep the caret).
      onLeave={() =>
        window.setTimeout(() => {
          if (document.activeElement?.closest("[data-deck-editing]")) return;
          setEditing(false);
        }, 150)
      }
      onGo={(place, d) => {
        setEditing(false);
        void chooseExit(d, place);
      }}
      onMachine={pickMachine}
      listSeat={listSeat}
      first={homeOf?.(bare?.here ?? tabs.current.session ?? "") ?? null}
    />
  );
  /** **The field's list over the deck** (sb-a, the lab's phone): the
      machines, then the machine's recent addresses, in the flow so the
      page gives way to it. ⚠️ 墓碑 (UX-42 row 13): a row of machine chips
      here, the face out of the field. */
  const pillList = <div ref={setListSeat} data-page-list-seat />;

  const content =
    machine && tabs.current.device && tabs.current.path ? (
      <div
        // Keyed by the tab, not by where the tab is: a tab that moves is
        // the same tab, and re-keying on the place would throw away the
        // scroll position on every step. Keyed by *machine* too, because
        // an address from one machine means nothing on another and the
        // body must not carry one across.
        key={`${tabs.current.id}:${tabs.current.device}`}
        className="h-full min-h-0"
      >
        <Body
          tab={tabs.current.id}
          machine={machine}
          place={tabs.current.path}
          narrow={narrow}
          // The title the tab already has rides along: the page names
          // itself on its own beat (`onTitle`), and a move that cleared it
          // would leave the row on its bare address until the next word.
          onPlace={routePlace}
          onTitle={routeTitle}
          onIcon={pageIcons.record}
          // What khor itself has out for this tab. Whether that is what
          // the row breathes on is `use-loading`'s call: in the app the
          // page's own report wins, and this only lights it.
          onBusy={(busy) => load.errand(tabs.current.id, busy)}
          // A new tab beside this one, on the same machine — `open`
          // rather than `goTo`, which is the whole difference the shell
          // draws between the two (`BrowseTabs`) — and in this one's
          // session, so it is in the same 附栏 slice (UX-42 §15).
          onPopup={(place) => tabs.open(machine.id, place, { session: tabs.current.session, after: tabs.current.id })}
          onLanded={(place) => {
            // **The visit is recorded here, once, for every kind.** The
            // ledger is the node's (`khor_sync::recents`); fire and forget.
            // A tab opened from a session carries it into the record, so
            // the page is in that session's 附栏 slice (UX-37 §1).
            recentVisit(kind.kind, machine.name, place, tabs.current.session || undefined).catch(() => {});
          }}
        />
      </div>
    ) : (
      // ⚠️ 墓碑 (the redesign): a page with no address showed the new-tab
      // page — the places visited and the machines to start on. The
      // machine is chosen in the field now, the one way in; the page is
      // empty until there is something to show.
      <div data-page-empty className="h-full" />
    );

  const tabList = (
    <ScrollArea bar="var(--band-h)" data-khor-glisse="tabs-scroll" data-tab-switcher className="h-full min-h-0">
      <SideList
        rows={side}
        query={query}
        label={groupLabel}
        // **Nothing open is a state of its own** (the redesign: no page is
        // made for an empty landing any more, `useBrowseTabs`): one quiet
        // sentence, and where the way to start is — the ＋ above, as the
        // sessions' and the workspaces' columns say it.
        empty={<span data-page-none>{gui.page_none}</span>}
        emptyHow={gui.page_none_how}
        none={gui.no_matches}
      />
    </ScrollArea>
  );

  /**
   * **The column's head, the one every sidebar wears** (docs/SHELL.md
   * 第二轮): the landing's name, ＋ for a new page, and search.
   */
  const head = (
    <PaneBar
      seat="side"
      title={gui.browser_tab}
      // ⌘T: a new page is a new tab (`lib/shortcuts`).
      newIsTab
      searchLabel={kind.words.search}
      query={query}
      onQuery={setQuery}
      create={{
        label: gui.new_tab,
        onSelect: () => {
          tabs.add();
          // A tab that did not match would open behind the box that
          // hid it; clearing it is what makes the new row visible.
          setQuery("");
          opened();
        },
      }}
    />
  );

  /** **The tabs as the session page draws them** (the owner: 「浏览器页做
      成标签页逻辑算了，挪用 session 的即可」): a page is one more kind of tab
      face — its machine's face with the browser's mark. */
  const faces: TabFace[] = tabs.tabs.map((t) => {
    const d = deviceOf(t.device);
    return {
      id: t.id,
      // **The pill writes the host** (UX-35 §4), on the phone's deck and
      // the wide strip alike — one pill, one word; the page's own title
      // is the tabs sheet's row and the hover title (`title`). The
      // address editor still opens on the whole address (UX-18). ⚠️ 墓碑:
      // the title, else the address without its scheme.
      label: pillHost(t.path) || tabLabel(kind, t.path, d),
      title: t.title || undefined,
      face: d?.face ?? null,
      path: t.path,
      machine: d?.shown ?? null,
      mark: markOf(iconOf(t)),
      menu: menuOf(t),
      // **The third seat** (UX-33): reload, or × while the page loads.
      act: load.busy(t.id)
        ? { kind: "stop" as const, label: gui.page_stop, onPress: () => void pageStep(t.id, "stop").catch(() => {}) }
        : { kind: "reload" as const, label: gui.page_reload, onPress: () => void pageStep(t.id, "reload").catch(() => {}) },
      // Native pages supply an actual share; Khor errands keep the row
      // busy without manufacturing a looping page-progress line.
      loading: false,
      share: load.share(t.id),
    };
  });

  // **Nothing is drawn against the stand-in tab** (`useBrowseTabs`'s
  // `ready`): everything here is keyed by the open tab's id, and a face
  // built over the stand-in would be torn down when the real one lands.
  const body = tabs.ready ? content : <div data-browse-waiting className="h-full" />;

  // **Narrow: the session page's layout** — the list is the first screen;
  // a page is the next, its content over the whole top, and at its foot
  // the session bar: ‹, the tabs, the count; under them the address
  // field, in the seat a conversation's box takes, riding the keyboard.
  // The last page closed under the page screen (from the terminal, or
  // another window, between two beats): back to the list, which says so.
  // Only on the way from some to none — ＋ on an empty list opens the
  // page screen a round trip before its page exists.
  const had = useRef(false);
  const count = tabs.tabs.length;
  useEffect(() => {
    if (count > 0) {
      had.current = true;
      return;
    }
    if (!tabs.empty || !had.current) return;
    had.current = false;
    if (narrow && screen === "detail") onBack?.();
  }, [count, tabs.empty, narrow, screen, onBack]);
  /** In the 附栏: this session's pages (`bare.here`), and a new page is
      this session's, its address field up at once (UX-40 §1). */
  const mine = bare ? new Set(tabs.tabs.filter((t) => t.session === bare.here).map((t) => t.id)) : null;
  const newHere = () => {
    if (!bare) {
      tabs.add();
      opened();
      return;
    }
    void openTab(kind.kind, machine?.id ?? "", "", bare.here)
      .then((id) => {
        setQuery("");
        tabs.focus(id);
        setEditing(true);
        opened();
      })
      .catch(() => {});
  };
  if (narrow && mine && !(screen === "detail" && !tabs.empty)) {
    return (
      <section data-browse-tabs data-browse-bare="here" className="flex h-full min-h-0 flex-col">
        {/* The 附栏's head is the seat's title (`SideBody`); this list has
            none of its own, only the find row (UX-40 §1). ⚠️ 墓碑 (UX-37
            §1 → UX-39 §3): ‹ to 全部网页. */}
        <SideFind
          label={gui.search_tabs}
          query={query}
          onQuery={setQuery}
          plus={
            <GlassCircle aria-label={gui.new_tab} data-side-new onClick={newHere}>
              <IconPlus />
            </GlassCircle>
          }
        />
        <ScrollArea bar="var(--band-h)" data-khor-glisse="tabs-scroll" data-tab-switcher data-nav-clear className="min-h-0 flex-1">
          <SideList
            query={query}
            rows={side.filter((r) => mine.has(r.id))}
            label={groupLabel}
            empty={<span data-page-none>{gui.side_pages_here_none}</span>}
            none={gui.no_matches}
          />
        </ScrollArea>
      </section>
    );
  }
  if (narrow) {
    // **A page in the 附栏 wears the main area's deck** (UX-40 §4, the
    // owner 2026-10-07 02:10): the narrow screen below, its tabs this
    // session's, folding as the main area's does (UX-43 §4).
    return screen === "detail" && !tabs.empty ? (
      <SessionScreen
        faces={mine ? faces.filter((f) => mine.has(f.id)) : faces}
        active={tabs.current.id}
        onFocus={(id) => tabs.focus(id)}
        onClose={(id) => {
          if (tabs.tabs.length === 1) onBack?.();
          void tabs.close(id).catch(() => {});
        }}
        // ＋ in the tabs sheet: a new page, as the list's ＋ opens one.
        onNew={newHere}
        onBack={() => onBack?.()}
        onTitle={() => focusPageAddress(()=>setEditing(true),addressSurface.current?.closest('[data-session-screen]')??null)}
        caption={failedWord || saidWord || caption}
        editor={tabs.ready && editing ? pillEditor : undefined}
        editorAbove={pillList}
        nativeDeck={native}
        // The page is a native view the capsule cannot float over: it
        // keeps its own room under the page (UX-29); on the phone the
        // native deck draws it over the page from this layout.
        foldOver={false}
        ink={native ? ink : undefined}
        onEditCancel={() => setEditing(false)}
        folded={folded && !editing}
        onUnfold={() => {
          hold.current.asked();
          setFolded(false);
        }}
        loading={pageLoading || pageShare !== undefined}
        loadingShare={pageShare ?? null}
      >
        <section ref={addressSurface} data-browse-landing={kind.kind} data-browse-bare={bare ? "page" : undefined} className="flex h-full min-h-0 flex-col">
          <div data-nav-clear={bare ? true : undefined} className="min-h-0 flex-1 overflow-hidden">
            {body}
          </div>
          {/* **The page's own things are the pill's** (round UX-3): ← → at
              its left, reload at its right; the address is edited under
              the deck only when asked for (the title pressed, or a page
              with nowhere to be yet), riding the keyboard. */}
          {tabs.ready && somewhere && (
            <>
              <BarSeat at="pill">
                {/* **← grey when there is nowhere back, → only when there is
                    somewhere ahead** (round UX-3: the one agreed exception to
                    「不灰显」, so the pair never jumps sideways when the first
                    step back is taken). */}
                <PageHistory tab={tabs.current.id} steps={steps}/>
              </BarSeat>
              <BarSeat at="lead">
                <PageReload tab={tabs.current.id}/>
              </BarSeat>
            </>
          )}
        </section>
      </SessionScreen>
    ) : (
      <ListPane mark="data-browse-tabs" name={kind.words.segment} pane={null} narrow seat="side" head={head} scroll={false}>
        {tabList}
      </ListPane>
    );
  }

  // **Wide: the session landing's arrangement** — the list column, and
  // over the content the tabs capsule; under it one row with the address
  // field, then the page.
  return (
    <section data-browse-landing={kind.kind} className="flex h-full min-h-0 min-w-0 flex-col">
      <ListPane
        mark="data-browse-tabs"
        name={kind.words.segment}
        pane={pane}
        narrow={false}
        seam={{ "data-list-seam": "" }}
        seat="side"
        head={head}
        scroll={false}
      >
        {tabList}
      </ListPane>
      {tabs.ready ? (
        <Tabs
          faces={faces}
          active={tabs.current.id}
          onFocus={(id) => tabs.focus(id)}
          onClose={(id) => void tabs.close(id).catch(() => {})}
          // ＋ after the last tab: a blank tab, its address field taking
          // the caret at once (UX-45 §2).
          onNew={newHere}
          stripData={{ "data-page-tabs": "" }}
          caption={failedWord || saidWord || caption}
          bodyClass="flex flex-col"
        >
          <div data-page-field-seat className="mx-auto flex w-full max-w-[calc(var(--measure)+2*var(--page-inset))] flex-none px-page pt-xxs pb-in">
            {field}
          </div>
          <div className="min-h-0 flex-1 overflow-hidden">{body}</div>
        </Tabs>
      ) : (
        // The shared region keeps the content toolbar and sidebar trigger
        // present even before the first page, or while tabs are loading.
        <Region kind="tabs">
          {tabs.empty?<EmptyState data-page-none-body data-browse-empty headline={gui.page_none}
            action={pane?.collapsed?<Button data-browse-empty-open onClick={pane.expand}>{menu.show_sidebar}</Button>:undefined}>
            {pane?.collapsed?gui.sidebar_empty_hint:gui.page_none_how}
          </EmptyState>:<RegionState state="loading-never"/>}
        </Region>
      )}
    </section>
  );
}
