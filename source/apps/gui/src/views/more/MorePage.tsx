// Settings keeps the main app Sidebar. Page headers and nested editors share
// the detail area's single title/action seat.
import { createContext, useContext, useLayoutEffect, useRef, useState, type ReactNode } from "react";

import {Toolbar,ToolbarTitle} from "glisse";
import {createPortal} from "react-dom";
import {SettingsChrome,type SettingsLeave} from "./settings-chrome";

import { MidName } from "@/browse/TabStrip";
import { IconBack, IconChevronRight } from "@/components/icons";
import { NarrowHead } from "@/components/SideHead";
import {ScrollArea} from '@/components/ScrollArea';
import {band} from '@/lib/scroll-edge';
import {useNarrow} from '@/hooks/use-narrow';
import { GlassCircle } from "@/components/Glass";
import { cn } from "@/lib/utils";
import {SectionHeading} from "@/components/settings/SectionHeading";
export {SectionHeading as MoreSectionHeading} from "@/components/settings/SectionHeading";
import { config, gui } from "@/gen/catalog";
import { isSettingsPage } from "@/lib/settings-navigation";
import type { MorePage } from "@/lib/more-navigation";
export { morePageOrder, type MorePage } from "@/lib/more-navigation";

/**
 * Which page of 更多 is open. `null` is none — the landing underneath is
 * what shows.
 *
 * The keys are the values of `data-more-page`, so what a gate reaches
 * for and what the shell switches on are one string; 设置's seven are
 * also `khor_node::config::PAGES`, the page each settings row names.
 *
 * UX-16 (the owner, 2026-10-05): 更多 is 我的 khor · 浏览器 · 设置 · 诊断,
 * and 设置 is seven groups — 外观 · 终端 · 会话 · 工作区 · 连接 · 安全 ·
 * 关于. ⚠️ 墓碑: 通用 (`settings`), 网络 (`network`) and 这台机器
 * (`identity`) were pages of their own until then. 存储 (`store`,
 * STORE-BRIEF phase 1, 2026-10-07) joined 更多's own items beside 诊断:
 * received files and where they land (`views/StorePage`).
 */
/** Whether a page is one of 设置's — reached through its list — rather
    than one 更多's menu opens by itself (我的 khor, 存储, 诊断; UX-16). On the
    narrow face the second kind is pushed over the landing it was opened
    from, so its way back is that landing, not 设置's list. */
export const inSettings = isSettingsPage;

/** The section names, in one place, so the list item and the page head
    cannot come to call the same section two things.

    ⚠️ **A function, not a `const`** (批 D3): these are catalog reads,
    and a module-level record would keep whichever language the page
    loaded in for the life of the tab — while the menu that opens these
    pages, one file over, had already changed. */
export const moreName = (page: MorePage): string =>
  ({
    me: gui.my_khor,
    appearance: config.appearance,
    terminal: gui.view_terminal,
    session: config.session,
    workspace: config.workspace,
    connection: config.connection,
    security: gui.security,
    about: gui.settings_about,
    store: gui.settings_store,
    doctor: gui.doctor,
  })[page];

/** The name the page's head says, for the sections inside it: a group
    named the same is the head said twice, and `MoreSection` leaves that
    name off. A context rather than a prop because the sections that can
    echo it are not all spelled on the page — `ConfigSections` draws the
    node's (`khor_node::config::SECTIONS`), and 通用 and 外观 each open on
    a section named after their page. */
const PageName = createContext<string | null>(null);

/** The same SDK toolbar labels categories and nested settings on both faces. */
export function SettingsToolbar({title,subtitle,onBack,actions,hideTitle=false,path}: {
  title:string;subtitle?:ReactNode;onBack?:()=>void;actions?:ReactNode;hideTitle?:boolean;path?:string[];
}) {
  return <Toolbar data-settings-toolbar aria-label={title} className="min-w-0 flex-1 gap-row self-stretch"
    items={[
      ...(onBack ? [<GlassCircle key="back" aria-label={gui.back} data-more-back onClick={onBack}><IconBack/></GlassCircle>] : []),
      <ToolbarTitle key="title" title={hideTitle?null:<h1 title={title} className="flex min-w-0 items-center gap-xxs text-title-sm font-title">
        {path&&path.length>1?<><span data-settings-title-ancestors className="min-w-0 truncate font-body text-muted-foreground">{path.slice(0,-1).join(' / ')}</span><span className="flex-none text-muted-foreground">/</span><span data-settings-title-current className="min-w-0 max-w-full flex-none truncate">{path.at(-1)}</span></>:<span className="min-w-0 truncate">{title}</span>}
      </h1>} subtitle={subtitle}/>,
      "spacer",
      ...(actions ? [<div key="actions" data-page-actions className="flex flex-none items-center gap-in">{actions}</div>] : []),
    ]}/>;
}

/** Keep the same responsive head owner for reading and browsing settings. */
export function SettingsHead({title,subtitle,onClose,nested=false,actions,beforeLeave,path}: {
  title:string;subtitle?:ReactNode;onClose:()=>void;nested?:boolean;actions?:ReactNode;beforeLeave?:SettingsLeave;path?:string[];
}) {
  const chrome=useContext(SettingsChrome);
  const narrow=useNarrow();
  const back=nested ? onClose : narrow ? chrome?.exit ?? onClose : undefined;
  const showHeader=narrow||nested||!!actions||!!subtitle;
  useLayoutEffect(()=>chrome?.register(back??chrome.exit,beforeLeave,showHeader),[chrome,back,beforeLeave,showHeader]);
  if(chrome)return chrome.seat ? createPortal(<SettingsToolbar title={title} subtitle={subtitle} onBack={back} actions={actions} hideTitle={!narrow&&!nested} path={path}/>,chrome.seat) : null;
  return <NarrowHead>
    {seated => seated
      ? <SettingsToolbar title={title} onBack={onClose} actions={actions} path={path}/>
      : <header ref={band} data-band data-band-reach={narrow||undefined} data-settings-head className="mx-auto flex min-h-pane-head w-full max-w-[calc(var(--measure)+2*var(--page-inset))] flex-none items-center px-(--page-inset)">
          <SettingsToolbar title={title} subtitle={subtitle} onBack={nested ? onClose : undefined} actions={actions} path={path}/>
        </header>}
  </NarrowHead>;
}

/** Settings retain one Toolbar and reading column; nested pages use the same
 * navigation on both faces. No second Region header or editing overlay. */
export function MoreFrame({
  page,
  onClose,
  actions,
  subtitle,
  detailTitle,
  ancestorTitles=[],
  beforeLeave,
  children,
}: {
  page: MorePage;
  /** Out of the page: back to the landing it was opened over on the
      wide face, one screen back to 更多's list on the narrow one (the
      shell decides which, `App` `leaveMorePage`). */
  onClose: () => void;
  /** Page verbs share the Toolbar's trailing action slot on both faces. */
  actions?: ReactNode;
  /** A known page fact, such as the installed version; wide only. */
  subtitle?: ReactNode;
  /** Name of a detail shown within the selected settings category. */
  detailTitle?: string;
  /** Intermediate settings pages between the category and this editor. */
  ancestorTitles?:string[];
  beforeLeave?: SettingsLeave;
  // ⚠️ 墓碑 (2026-09-28): `bleed` stood here — the body filling the frame
  // instead of a reading column, for the one page that was a picture
  // (网络, 「网络就搞成地图」). 网络 is rows now and the map lives on the
  // machines overview; no page asks for it.
  /** Optional, and it stays optional on purpose: two of these four pages
      are a head and nothing else until their backend lands (batches B
      and C), and a placeholder section saying so would be the 「灰着的
      开关」 docs/MORE.md refuses. */
  children?: ReactNode;
}) {
  const title = detailTitle ?? moreName(page);
  const scrollArea = useRef<HTMLDivElement>(null);
  const nested = detailTitle !== undefined;
  const navigationPath=nested?[moreName(page),...ancestorTitles,title]:[title];
  useLayoutEffect(() => {
    if (scrollArea.current) scrollArea.current.scrollTop = 0;
  }, [detailTitle]);
  return (
    <PageName.Provider value={title}>
      <section
        data-more-page={page}
        aria-label={title}
        // Settings groups are cards on the canvas (components/SettingsGroup),
        // so a page of rows stands on `background`. **The one place the
        // frame reaches into the board** (10-layout's written exception):
        // since 2026-09-30 that reads as paper on the frame — each group a
        // sheet of the board's white / black, the page round them the
        // window's grey, like System Settings.
        className="flex h-full min-h-0 flex-col bg-background"
      >
        <SettingsHead title={navigationPath.join(' / ')} path={navigationPath} subtitle={subtitle} onClose={onClose} nested={nested} actions={actions} beforeLeave={beforeLeave}/>
        <ScrollArea ref={scrollArea} data-settings-scroll data-nav-clear bar="var(--band-h, 0px)" className="min-h-0 flex-1">
          <div className="mx-auto flex w-full max-w-measure flex-col gap-group pt-in">
            {children}
          </div>
        </ScrollArea>
      </section>
    </PageName.Provider>
  );
}

/**
 * One section of one page: a heading and what stands under it.
 *
 * `name` is the stable key and `label` the word, the split `FaceSettings`
 * already makes on its axes and for the same reason — verification that
 * had to find a section by its translated text would be reading the
 * catalog to check the catalog.
 */
export function MoreSection({
  name,
  label,
  mark,
  children,
}: {
  name: string;
  /** The group's name over its card. **Absent for a page's first group
      when the page's own name already says it** (System Settings' top
      group has none either) — a heading that repeats R0 is the second
      title the Toolbar rule refuses. A name equal to the page's is
      dropped here whoever passed it (`check-face` 4I). */
  label?: string;
  /** Extra anchors on the card — a page's older gates find its rows by
      the list they sit in. */
  mark?: Record<string, string>;
  children: ReactNode;
}) {
  const page = useContext(PageName);
  const shown = label && label !== page ? label : undefined;
  return (
    // components/SettingsGroup: the name above the card and outside it
    // (one peer title, padded to the row text), the card `card` on the
    // page's `canvas` at `radius-lg`, one hairline between rows starting
    // where the text does. `app.css` `[data-settings-card]` draws the
    // lines and pads whatever in it is not a settings row.
    <section data-more-section={name} className="flex min-w-0 flex-col gap-xxs">
      {shown && <SectionHeading className="px-row">{shown}</SectionHeading>}
      <div data-settings-card {...mark} className="flex min-w-0 flex-col">
        {children}
      </div>
    </section>
  );
}

/**
 * A section that is folded away until somebody asks for it.
 *
 * 「不是所有的设置都要去铺在界面上, 显得非常杂乱」 — the user,
 * 2026-09-20. **Closed on arrival, always**, and the state is not
 * stored: a fold that remembered would be a page that is a different
 * height on two machines for a reason nobody can see, and the whole
 * point of folding is that the page has one shape when you open it.
 *
 * It is a `<details>` rather than a button and a conditional render,
 * because the browser already gives that element the open/closed
 * semantics a reader needs — a screen reader announces it, and the
 * summary is a real focus stop with no `aria-expanded` for this file to
 * keep in step with its own state.
 */
export function MoreFold({
  name,
  label,
  children,
}: {
  name: string;
  label: string;
  children: ReactNode;
}) {
  // **The body is not in the document while the fold is shut.** A
  // `<details>` keeps its children and hides them, which for a section
  // that fetches on mount would mean khor dialling on behalf of a
  // control nobody opened — and a probe that only ever runs invisibly is
  // one nothing on screen can report the failure of.
  const [open, setOpen] = useState(false);
  return (
    <details
      data-more-fold={name}
      open={open}
      onToggle={(e) => setOpen((e.currentTarget as HTMLDetailsElement).open)}
      className="group flex min-w-0 flex-col"
    >
      <summary
        data-more-fold-open
        // The finger floor on both axes: 「高级」 is two characters, and
        // the marker beside them does not make a target (`MoreSwitch`'s
        // own measurement).
        // In by the row's inset, so the chevron stands on the column's
        // line with the rows' words (F2.7; W08).
        className="flex min-h-touch list-none items-center gap-in ps-row text-callout font-label text-muted-foreground [&::-webkit-details-marker]:hidden"
      >
        {/* Its ink on the section's left line (F2.7: the arrow drew at
            42 against 36) — the glyph's own box is wider than its ink. */}
        <IconChevronRight className="-ms-1.5 size-affordance flex-none transition-transform group-open:rotate-90" />
        {label}
      </summary>
      {open && <div className="flex min-w-0 flex-col gap-group pt-2">{children}</div>}
    </details>
  );
}

// ⚠️ 墓碑 (第十七轮): `MoreSwitch` — a `Button` wearing its own on/off
// state, one per choice in a ladder — stood here. Every setting is one of
// the four rows in `components/settings` now (SwitchRow, PopupRow,
// NavRow, ActionRow), and a ladder of buttons was the shape they replace.
//
// ⚠️ 墓碑 (2026-09-27): `NavRow` was written with those three and never
// had a caller — no setting on these pages opens a page of its own, and
// a row kind with no row is a promise. It went; the fourth kind stays in
// the spec (components/SettingsGroup `nav`) for the first setting that
// genuinely has a sub-page, which is when it should be written again.

/**
 * A fact with a name: the left half names it, the right half is the
 * value. Used wherever one of these pages states something rather than
 * offering a control — an id, a version, a path.
 *
 * The value keeps its own element and its own mark, so a gate reads the
 * value and never the label plus the value run together.
 */
export function MoreFact({
  name,
  label,
  children,
  note,
}: {
  name: string;
  label: string;
  children: ReactNode;
  /** **A sentence about the row, on its own line under the label**
      (UX-4, decided): left-aligned and muted, like a session row's second
      line. A long one (a connection's last error) beside the value wrapped
      into a ragged right column. */
  note?: ReactNode;
}) {
  // **Side by side when both fit whole, the value under the label when
  // they do not** (afix-a; the audit's D1: on a phone the label kept its
  // line and the value was squeezed beside it — 「测不到往返」 one
  // character a line, a relay's host broken in the middle). A wrapping
  // row decides by the two widths: neither is ever squeezed beside the
  // other. The label is whole or cut in the middle when it alone is
  // wider than the row (a relay's host, a machine's name; `MidName`); the
  // value is never cut — it is what people copy — and wraps only on a
  // line of its own.
  //
  // ⚠️ 墓碑: the label `flex-1 whitespace-nowrap` and the value
  // `min-w-0` beside it, which kept a store path from crushing its label
  // (docs/IOS.md) by crushing the value instead.
  const row = (
    <>
      <span data-more-label className="flex min-w-0 max-w-full flex-auto">
        <MidName text={label} even />
      </span>
      <span data-more-fact={name} data-setting-trail data-selectable className="ms-auto min-w-0 max-w-full [overflow-wrap:anywhere] text-right text-muted-foreground">
        {children}
      </span>
    </>
  );
  const line = "flex min-w-0 flex-wrap content-center items-center gap-x-row gap-y-xxs";
  if (!note) {
    return (
      // `data-more-row`: a row of a settings card like the four kinds —
      // their height, their trailing edge (app.css, `check-face` 4I).
      <div data-more-row className={cn(line, "text-body")}>
        {row}
      </div>
    );
  }
  return (
    <div data-more-row className="flex min-w-0 flex-col justify-center text-body">
      <div className={line}>{row}</div>
      <span data-more-note={name} data-selectable className="min-w-0 text-left text-callout text-muted-foreground [overflow-wrap:anywhere]">
        {note}
      </span>
    </div>
  );
}
