import { VirtualRows, useVirtualRows } from "@/components/VirtualRows";
import { useStableListOrder } from "@/hooks/use-stable-list-order";
// **The list inside every sidebar — one, for all five** (docs/SHELL.md
// 第四轮 第 1 条:「所有展开的一级侧边栏内容显示逻辑要一致, 都是如session
// 那样, 可以被filter, 置顶的显示也是收起与展开, 形式完全一致, 不必写多份
// 代码, 公用一份即可」).
//
// `ListPane` is the sidebar's shell (ground, head, scroller, seam) and
// this is what goes inside it. Sessions, machines, workspaces, browsing
// tabs and accounts each hand in rows — what the face and its corner
// are, the two lines, the menu past 置顶 and 删除 — and everything a
// person can *learn once* about a sidebar is here and only here:
//
//   filter   one rule: what the box holds, against what each row says it
//            can be found by (`find`);
//   groups   a heading where the group changes between neighbours, and
//            the heading folds its rows away — the pinned group is one of
//            those, which is how every column gets 「置顶的显示也是收起与
//            展开」 without a line of its own;
//   row      a face with its kind mark (`FaceMark`), a title over a
//            subtitle, whatever the column puts at the right end;
//   motion   rows walk to their new places (`useRowFlip`);
//   the old  rows past their time fold behind one line at the foot.
//
// It came out of `SessionsList`, which was the one list that already
// did all of this; the other four had each grown part of it.
import { Fragment, type KeyboardEvent, useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";

import { EmptyState } from "@/components/RegionState";
import { DeleteDialog, type Pending } from "@/components/DeleteDialog";
import { FaceMark, type FaceOf, type KindMark } from "@/components/FaceMark";
import { IconChevronRight } from "@/components/icons";
import { RowMenu, type RowAction } from "@/components/RowMenu";
import { ScrollToTop } from "@/components/ScrollToTop";
import { SwipeRow, useSwipeRows } from "@/components/SwipeRow";
import { useCoarse } from "@/hooks/use-coarse";
import { useNarrow } from "@/hooks/use-narrow";
import { walkList } from "@/lib/shortcuts";
import { cn } from "@/lib/utils";
import { gui } from "@/gen/catalog";
import { useSetting } from "@/settings";

type Data = Record<string, string | number | boolean | null | undefined>;

/** One row, as a column hands it in. */
export type SideRow = {
  /** Stable, and the anchor the row answers to (`data-side-row`). */
  id: string;
  /** The group this row sits under: `""` for none, `"pin"` for the
      pinned group every column has. A column whose groups come from the
      node (sessions' arrangements) hands those keys in as they are. */
  group: string;
  attentionOrder?: number;
  pinned: boolean;
  /** Whose face: a machine's record (`{ machine }`, drawn by `FaceMark`
      at the row's size, the ink of its mark read off the same record),
      or a drawing that is not a face (`{ art }`, already sized — the 额度
      dial), which never carries a mark (`FaceOf`). */
  face: FaceOf;
  /** What kind of thing the row is — drawn on the face or on its corner
      as the 外观 setting says (`FaceMark`, 2026-10-02). Absent draws the
      face alone (the 额度 row's mark opens its title instead,
      2026-09-30). */
  mark?: KindMark;
  /** A session's state ring. */
  halo?: string;
  indicator?: ReactNode;
  title: ReactNode;
  /** **The title line's aside** (UX-15, the owner 2026-10-05): small
      muted words after the name — today a machine's latency (UX-50); once
      a machine's model, an account's kind, a workspace's place — cut
      before the name is (`PageTitleAside`'s rule on the page head). Absent
      draws the name alone. */
  aside?: ReactNode;
  /** **The right two corners** (UX-15: 「左上身份、左下在做什么、右上状态、
      右下状态的时间；空的格子不画」): the state over its time, caption,
      tabular — the session row's right end, one shape for every list. A
      corner with nothing to say is not drawn. */
  corners?: { top?: ReactNode; bottom?: ReactNode };
  /** The row's name as plain text, for the delete window's question
      (「删除 mandala？」) — `title` is a drawing, and may be an editor. */
  name?: string;
  sub?: ReactNode;
  /** The right end of the row, inside what opens it. */
  trailing?: ReactNode;
  /** Beside the row and outside what opens it — a control of its own
      (a tab's ×) or a drawing of state (a workspace's chevron). */
  after?: ReactNode;
  /** Independent inline action beside the title; never covers the face. */
  disclosure?: { expanded: boolean; controls: string; label: string; collapseLabel: string; toggle: () => void };
  /** Expanded content belongs immediately below its row and shares its group. */
  below?: ReactNode;
  /** What the box finds this row by. **What the row says**, and nothing
      it does not: a match on a field nobody can see leaves a person
      looking at a row that has nothing to do with what they typed. */
  find: string;
  selected?: boolean;
  /** Greyed as a whole (a session whose word has gone quiet). */
  dim?: boolean;
  /** Folded behind the line at the foot until asked for. */
  old?: boolean;
  menu: RowAction[];
  /** **The row's trailing swipe** (UX-44 §3): on a finger, a slide left
      shows this one act in red at the row's end, and a full swipe does it
      at once. Given, it is all the slide offers (the menu keeps the
      rest); absent, the slide offers the menu's pin and its destructive
      item and a full swipe only reveals (F7.5). The menu says the same
      act for the mouse. */
  swipe?: RowAction;
  /** Where pressing the row goes; absent leaves it a drawing. */
  onOpen?: () => void;
  /** Anchors a column's older gates still read, on the row and on the
      button that opens it. */
  rowData?: Data;
  openData?: Data;
};

/** How far a row is currently displaced from where it is laid out —
    the translateY of whatever transform it is wearing, mid-animation or
    not. */
function offsetOf(row: HTMLElement): number {
  const t = getComputedStyle(row).transform;
  if (!t || t === "none") return 0;
  try {
    return new DOMMatrixReadOnly(t).m42;
  } catch {
    return 0;
  }
}

/**
 * Rows walk to their new places instead of teleporting there.
 *
 * The list re-sorts under the reader — a session turns 待批 and floats,
 * a pin lands — and on a poll the whole order changes between two
 * frames with nothing to say which row went where. FLIP needs no
 * bookkeeping: measure where every row *was*, let React paint where they
 * now are, put each one back where it started and release it.
 *
 * **`offsetTop`, not `getBoundingClientRect`**: the list is inside a
 * scroller, and a rect would read one pixel of scrolling as every row
 * having moved. **Rows only, never headings**: a heading appears and
 * disappears, it does not move. Under `prefers-reduced-motion` the
 * measurement is skipped, not given a zero duration — that would be a
 * flicker instead of a move.
 */
function useRowFlip(deps: string, extensions: string) {
  const box = useRef<HTMLDivElement>(null);
  const was = useRef(new Map<string, number>());
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const now = new Map<string, number>();
    for (const row of el.querySelectorAll<HTMLElement>("[data-side-row]")) {
      const id = row.dataset.sideRow;
      if (!id) continue;
      const top = row.offsetTop;
      now.set(id, top);
      const before = was.current.get(id);
      if (still || before === undefined || before === top) continue;
      // **Where the row is *seen*, not where it is laid out**: a second
      // reorder can land mid-flight, and starting from the layout
      // position would snap it back first — the jump FLIP exists to
      // remove. The leftover is carried and the transition retargets.
      const carried = offsetOf(row);
      row.style.transition = "none";
      row.style.transform = `translateY(${before - top + carried}px)`;
      requestAnimationFrame(() => {
        row.style.transition = "";
        row.style.transform = "";
      });
    }
    was.current = now;
  }, [deps]);
  // Disclosure content can grow after its network reply. Keep the next
  // reorder anchored to that layout, rather than to the folded list.
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const record = () => { was.current = new Map(Array.from(el.querySelectorAll<HTMLElement>("[data-side-row]"), row => [row.dataset.sideRow!, row.offsetTop])); };
    record();
    const panels = el.querySelectorAll<HTMLElement>("[data-side-extension]");
    if (!panels.length || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(record);
    panels.forEach(panel => observer.observe(panel));
    return () => observer.disconnect();
  }, [deps, extensions]);
  return box;
}

/** Where the keyboard's focus stops in a list: each row's open button,
    each group's heading, the fold at the foot — in reading order. */
const WALK = "[data-side-open], [data-side-disclosure], [data-side-child-open], [data-side-group], [data-old-fold]";

/** The focus ring on a list's buttons: the brand's ring colour, drawn
    inside the row so the next row does not cover it (README: the ring is
    one of `brand-strong`'s three posts). */
const RING = "rounded-md focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring";

/** Whether a row answers what is typed in the box: a plain substring,
    any case — the reading every box in this app gives a typed word. */
export function finds(query: string, text: string): boolean {
  const q = query.trim().toLowerCase();
  return q === "" || text.toLowerCase().includes(q);
}

export function SideList({
  rows,
  loading = false,
  query = "",
  label,
  empty,
  emptyHow,
  none,
  old,
  virtual = false,
  mark,
  filtered = false,
  headData,
  rest = gui.group_rest,
}: {
  rows: SideRow[];
  /** The column has not been answered yet: a skeleton, not `empty`. */
  loading?: boolean;
  /** What is in the head's box. */
  query?: string;
  /** A group's heading, from its key. */
  label: (group: string) => string;
  /** Drawn when the column has no rows at all. */
  empty?: ReactNode;
  /** **Where the way to fill it lives**, under `empty` (UX-4: one empty
      state, `EmptyState`'s sentence and hint, on every list): 「点击上方的
      ＋…」. Not said under `none` — a filter is undone, not filled. */
  emptyHow?: ReactNode;
  /** Drawn when the box has filtered every row away — a different fact
      from 「there are none」, and the wrong one would be a lie. */
  none?: ReactNode;
  /** The words on the fold at the foot: how many are behind it, and
      the word for putting them back. Absent where a column has no old
      rows to fold. */
  virtual?: boolean;
  old?: { more: (n: number) => string; less: string };
  /** An extra anchor on the list itself, for a column's older gates. */
  mark?: Data;
  /** Whether the column has narrowed the rows by something other than
      the box (sessions' ticked words) — the fold at the foot stands
      aside for that as it does for a query. */
  filtered?: boolean;
  /** Extra anchors on a group's heading, for a column's older gates. */
  headData?: (group: string) => Data;
  /** The heading over the rows in no group, once a group stands above
      them — the column's word for its own order (sessions: 最近). */
  rest?: string;
}) {
  // **No selected row on the narrow face** (2026-10-02, the owner on a
  // phone: going back to a list still showed the row it had opened). A
  // selected row says "this is what is open beside me"; on the narrow
  // face the list and what it opened are never on screen together — the
  // list is one screen, the row's page the next — so coming back, there
  // is nothing beside it to point at. Every landing's list is this one
  // component, so this is the one place. The wide face is unchanged.
  const narrow = useNarrow();
  const orderBox = useRef<HTMLDivElement>(null);
  const matched = rows.filter((r) => finds(query, r.find));
  // Ordinals are assigned by the shared backend policy, not a second state
  // comparator. First visible member ranks each group after local filtering.
  const ranked = matched.every(row => row.attentionOrder !== undefined)
    ? [...matched].sort((a, b) => a.attentionOrder! - b.attentionOrder!) : matched;
  const groups = new Map<string, number>();
  for (const row of ranked) if (!groups.has(row.group)) groups.set(row.group, groups.size);
  const arranged = [...ranked].sort((a, b) => groups.get(a.group)! - groups.get(b.group)!);
  const shown = useStableListOrder(arranged, orderBox, ranked.length > 0 && ranked.every(row => row.attentionOrder !== undefined), query + String(filtered));
  // **A query reads everything**, the fold included: it is the person
  // asking for a row wherever it is. The fold is the untouched view's.
  const searching = query.trim() !== "" || filtered;
  const fresh = searching ? shown : shown.filter((r) => !r.old);
  const aged = searching ? [] : shown.filter((r) => r.old);
  const [showOld, setShowOld] = useState(false);
  const [wasLong, setWasLong] = useState(false);
  /**
   * Groups folded away, by key — so a fold survives a re-poll, a re-sort
   * and a filter that empties the group and then fills it again. **Every
   * group folds**, not only the pinned one: singling it out would be a
   * list of special cases where one rule does. Kept per list: each
   * column remembers its own (「收起状态各列各记」).
   */
  const [shut, setShut] = useState<Set<string>>(() => new Set());
  const shutOf = (group: string) => shut.has(group);
  const toggle = (group: string) =>
    setShut((was) => {
      const next = new Set(was);
      if (!next.delete(group)) next.add(group);
      return next;
    });
  // **删除 asks first, in one window for every column** (第四轮 第 3 条),
  // until 不再提醒 turns `confirm-delete` off. Only an explicit off takes
  // the question away: a setting that has not arrived reads as the
  // default, which asks.
  const asking = useSetting("confirm-delete") !== "off";
  const [pending, setPending] = useState<Pending | null>(null);
  // **The word says whether a question follows** (docs/design-system
  // 「带省略号表示还会再问一次」): 「删除…」 while the window will come
  // up, the plain word once 不再提醒 has taken it away — it is the same
  // press either way, and only one of the two labels is true at a time.
  /** What a slid row offers: its own swipe act (UX-44 §3), else its pin
      and its destructive item as the menu has them, through the same ask
      (F7.5). Narrow only. */
  const swipeOf = (r: SideRow): RowAction[] =>
    !narrow ? [] : r.swipe ? [{ ...r.swipe, destructive: true }] : menuOf(r).filter((a) => a.key === "pin" || a.destructive);
  const menuOf = (r: SideRow): RowAction[] =>
    r.menu.map((a) =>
      a.ask === undefined || !asking
        ? a
        : {
            ...a,
            label: a.askLabel ?? a.label,
            confirm: undefined,
            run: () => setPending({ name: r.name, says: a.ask ?? "", run: a.run }),
          },
    );
  const box = useRowFlip(
    (showOld ? [...fresh, ...aged] : fresh)
      .filter((r) => !shutOf(r.group))
      .map((r) => r.id)
      .join("\n"),
    rows.filter(r => r.below).map(r => r.id).join("\n"),
  );
  // Slide a row left for what it offers (F7.5, UX-44 §3; narrow).
  // On only while the rows are drawn: the loading and empty faces are
  // other elements, and the list box comes and goes with them.
  useSwipeRows(box, narrow && shown.length > 0 && !(loading && rows.length === 0));

  // **What matched is marked in the rows** (the audit fix plan F3.4;
  // N20): every place the typed word stands in a row's title or second
  // line, painted with the CSS highlight registry so no row's drawing has
  // to know about the search (`app.css` `::highlight(khor-find)`).
  useEffect(() => {
    const reg = (CSS as unknown as { highlights?: Map<string, unknown> }).highlights;
    const Mark = (window as unknown as { Highlight?: new (...r: Range[]) => unknown }).Highlight;
    const el = box.current;
    const q = query.trim().toLowerCase();
    if (!reg || !Mark) return;
    if (!el || q === "") {
      reg.delete("khor-find");
      return;
    }
    const ranges: Range[] = [];
    const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT, {
      acceptNode: (n) =>
        n.parentElement?.closest("[data-side-title], [data-side-sub]") ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT,
    });
    for (let n = walk.nextNode(); n; n = walk.nextNode()) {
      const t = (n.textContent ?? "").toLowerCase();
      for (let i = t.indexOf(q); i >= 0; i = t.indexOf(q, i + q.length)) {
        const r = new Range();
        r.setStart(n, i);
        r.setEnd(n, i + q.length);
        ranges.push(r);
      }
    }
    reg.set("khor-find", new Mark(...ranges));
    return () => {
      reg.delete("khor-find");
    };
  });

  if (loading && rows.length === 0) {
    // **One skeleton, shaped like the rows that are coming** (V18): the
    // face's disc in its slot, a title and a second line over the inset
    // hairline — the same x's as a row — on every list.
    return (
      <div data-side-list {...mark} data-loading aria-busy="true" className={narrow ? "pb-in" : "px-in pb-in"}>
        {["w-[56%]", "w-[42%]", "w-[64%]", "w-[48%]"].map((w, i) => (
          <div key={i} data-skeleton className={cn("flex min-h-list-row items-stretch gap-row", narrow ? "ps-group" : "ps-row")}>
            <span className="flex w-list-face flex-none items-center justify-center">
              <span className="size-avatar rounded-full bg-fill" />
            </span>
            <span className={cn("flex min-w-0 flex-1 flex-col justify-center gap-1.5 border-b py-1", narrow ? "pe-group" : "pe-row")}>
              <span className={cn("h-3.5 rounded-full bg-fill", w)} />
              <span className="h-3 w-[30%] rounded-full bg-fill" />
            </span>
          </div>
        ))}
      </div>
    );
  }
  if (shown.length === 0) {
    return (
      <div data-side-list {...mark} data-empty className="flex min-h-0 flex-1 flex-col">
        <EmptyState hint={rows.length === 0 ? emptyHow : undefined}>{rows.length === 0 ? empty : none}</EmptyState>
      </div>
    );
  }

  /** **The list is one Tab stop** (the audit fix plan F3.8; W25): the
      picked row, or the first, takes Tab; the arrows walk the rest
      (`walkList`). ⌥⌘S puts the focus there (`lib/shortcuts`). */
  const visible = (showOld ? [...fresh, ...aged] : fresh).filter((r) => !shutOf(r.group));
  /** **A row's React key: its id, made unique where two rows share one**
      (2026-10-03). Two machines with the same name share one
      conversation (`chat/<name>`, the node's persisted session id), and
      the node lists it once per machine — two rows with one id, which
      React folds together. The id stays what the row is (what it opens,
      selects, pins); only the key gains the occurrence. The sharing itself
      is the node's to settle and waits on the owner. */
  const keyOf = new Map<SideRow, string>();
  {
    const seen = new Map<string, number>();
    for (const r of [...fresh, ...aged]) {
      const n = seen.get(r.id) ?? 0;
      seen.set(r.id, n + 1);
      keyOf.set(r, n === 0 ? r.id : `${r.id}#${n}`);
    }
  }
  const stop = (visible.find((r) => r.selected) ?? visible[0])?.id;
  const one = (r: SideRow) => {
    // **The row of the redesign** (2026-10-02): the face, then the words
    // over an inset hairline that starts where the words do — Apple's
    // lists. `list-row` / `list-face` are the pointer's sizes (68 / 40
    // under a finger, 56 / 32 under a mouse). The hairline is the text
    // block's foot, so a picked row's grey block (wide) hides its own.
    const picked = !narrow && !!r.selected;
    // **Greyed is the face and the name, never the words that say why**
    // (afix-a; the audit's item 9: the whole row at 0.55 left 「离线」
    // 「已暂停」 and their times at 2.4 against the side, under even the
    // `tertiary` exception — and they are the one thing on a greyed row
    // a person has to read). The face fades; the name drops from `ink`
    // to `secondary`, which still passes 4.5 on the side, on `fill` and
    // on the picked block; the corners keep their own inks. A picked row
    // is never greyed (no transparency on the selection, README 颜色).
    const dim = !!r.dim && !picked;
    const disclosure = r.disclosure && <button type="button" data-side-disclosure={r.id} aria-expanded={r.disclosure.expanded}
        aria-controls={r.disclosure.controls} aria-label={r.disclosure.expanded ? r.disclosure.collapseLabel : r.disclosure.label}
        onClick={event=>{event.stopPropagation();r.disclosure?.toggle();}}
        className={cn("pointer-events-auto relative z-10 inline-flex flex-none items-center justify-center gap-xxs rounded-md px-in text-callout font-body text-muted-foreground hover:bg-fill", narrow ? "h-touch min-w-touch" : "h-ctl-md", RING)}>
        <span className="inline-grid">
          <span aria-hidden className="invisible col-start-1 row-start-1">{r.disclosure.label}</span>
          <span className="col-start-1 row-start-1">{r.disclosure.expanded ? r.disclosure.collapseLabel : r.disclosure.label}</span>
        </span>
        <IconChevronRight className={cn("size-affordance flex-none transition-transform", r.disclosure.expanded && "rotate-90")}/>
      </button>;
    const contents = <>
        {/* **One leading slot** (the audit fix plan F2.1): the face's
            width on every list, so the words start on one x whatever the
            face is — a session's, a machine's, the 额度 dial. */}
        <span data-side-face-slot className={cn("flex w-list-face flex-none items-center justify-center", dim && "opacity-55")}>
          {"machine" in r.face ? (
            <FaceMark face={r.face} halo={r.halo} mark={r.mark} indicator={r.indicator} />
          ) : (
            <FaceMark face={r.face} halo={r.halo} indicator={r.indicator} />
          )}
        </span>
        <span
          data-side-text
          className={cn(
            "flex min-w-0 flex-1 items-center gap-row border-b py-1",
            narrow ? "pe-group" : "pe-row",
            picked && "border-transparent",
          )}
        >
        <span className="min-w-0 flex-1">
          {/* **One title**: `headline` (13 / 600 under a mouse, 17 / 600
              under a finger), on every list and whether or not the row
              is the picked one — a picked row shows by its block, never
              by its weight (F2.1; SYS-05, N15, W09). */}
          {r.aside ? (
            <span data-side-title className={cn("flex min-w-0 items-baseline gap-in text-headline", dim && "text-muted-foreground")}>
              <span data-side-name className={cn("max-w-full min-w-0 shrink-0 truncate", r.disclosure && "pointer-events-auto relative z-10")}>
                {r.title}
              </span>
              {/* The name keeps its width (cut only past the whole line);
                  the aside has what is left, to nothing — all of it, so a
                  path cut to fit (`PathCut`) measures the room it has. */}
              <span data-side-aside className="min-w-0 flex-1 truncate text-callout font-body text-muted-foreground">
                {r.aside}
              </span>
              {disclosure}
            </span>
          ) : (
            <span data-side-title className={cn(r.disclosure ? "flex min-w-0 items-center gap-in text-headline" : "block min-w-0 truncate text-headline", dim && "text-muted-foreground")}>
              {r.disclosure ? <><span data-side-name className="pointer-events-auto relative z-10 min-w-0 truncate">{r.title}</span>{disclosure}</> : r.title}
            </span>
          )}
          {/* Always drawn, empty where a row has nothing to say under its
              name — an empty block takes no height, and every row keeps
              one shape. */}
          <span data-side-sub className="block min-w-0 truncate text-callout text-muted-foreground">
            {r.sub}
          </span>
        </span>
        {r.trailing}
        {r.corners && (r.corners.top || r.corners.bottom) && <Corners top={r.corners.top} bottom={r.corners.bottom} />}
        {/* ⚠️ 墓碑 (F2.1 → UX-44 §4, the owner 2026-10-07: 「这个app所有
            的list统一，不要有右侧的">"，WeChat、telegram等app都是没有的」):
            a › at the row's end on the narrow face, saying the row opens a
            page. A content row opens what it names; only a settings row
            keeps its ›. */}
        </span>
      </>;
    const rowClass = cn("flex min-h-list-row min-w-0 flex-1 items-stretch gap-row text-left", narrow ? "ps-group" : "ps-row");
    // A stretched primary button and the independent title action are siblings.
    // Keep real keyboard controls without nesting one button inside another.
    const button = r.disclosure ? <div {...r.openData} tabIndex={-1} className={cn(rowClass,"relative")}
    onFocus={event=>{if(event.target===event.currentTarget)event.currentTarget.querySelector<HTMLButtonElement>('[data-side-open]')?.focus({preventScroll:true});}}
    onClick={event=>{
      event.currentTarget.querySelector<HTMLButtonElement>('[data-side-open]')?.focus({preventScroll:true});r.onOpen?.();
    }}>
      <button type="button" data-side-open tabIndex={r.id === stop ? 0 : -1}
        aria-label={r.name ?? r.find} className={cn("absolute inset-0",RING)}
        onClick={event=>{event.stopPropagation();r.onOpen?.();}}/>
      <div className="pointer-events-none contents">{contents}</div>
    </div> : <button type="button" data-side-open {...r.openData} tabIndex={r.id === stop ? 0 : -1}
      onClick={r.onOpen} className={cn(rowClass,RING)}>{contents}</button>;
    return (
      <>
          <SwipeRow
            actions={swipeOf(r)}
            full={r.swipe !== undefined}
            data-side-row={r.id}
            data-side-pinned={r.pinned}
            data-side-in={r.group}
            data-side-menu={r.menu.length > 0}
            data-selected={picked}
            data-dim={dim || undefined}
            {...r.rowData}
            // **Selected is painted by `app.css`, keyed on
            // `data-selected`** (第十五轮 第 2 条, D6): the brand's solid
            // green with its own ink while the window is in front, grey
            // with the ordinary ink when it is not — two states and an
            // ink that changes with them, which a class here could not
            // say without knowing about the window.
            // A picked row is a rounded grey block on the wide face and
            // nothing on the narrow one, where the list is a screen of its
            // own and the picked thing is the next screen (the redesign).
            className={cn(
              "relative flex w-full items-center",
              !narrow && "rounded-lg",
              !picked && !narrow && "hover:bg-fill",
            )}
          >
            {/* **The menu's trigger is the button, not the strip around
                it**: the trigger carries the long press's
                `onPointerDown`, and a press handler on a bare `<div>` is
                a target only a pointer can find. On the button, focus
                reaches it and the keyboard's Menu key opens it. Slid
                left, the row shows what can be done to it
                (`components/SwipeRow`). */}
            {r.menu.length > 0 ? <RowMenu items={menuOf(r)}>{button}</RowMenu> : button}
            {r.after}
          </SwipeRow>
        {r.below && <div data-side-extension={r.id} className="min-w-0">{r.below}</div>}
      </>
    );
  };
  const heading = (group: string, size: number, open: boolean) => (
    <button
      type="button"
      data-side-group={group}
      data-group={group}
      data-group-open={open}
      {...headData?.(group)}
      aria-expanded={open}
      tabIndex={-1}
      onClick={() => toggle(group)}
      className={cn(
        "flex min-h-touch w-full items-end gap-xxs pt-in pb-xxs text-left text-group text-muted-foreground",
        narrow ? "px-group" : "rounded-md px-row",
        RING,
      )}
    >
      <IconChevronRight className={cn("size-affordance flex-none transition-transform", open && "rotate-90")} />
      <span data-group-label className="min-w-0 truncate">{group === "" ? rest : label(group)}</span>
      {!open && <span data-group-size className="ml-auto flex-none font-body tabular-nums">{size}</span>}
    </button>
  );
  // Each heading is measured under its own key. Its height stays with the
  // group when pinning or filtering changes which row comes first.
  const run = (list: SideRow[], section: "fresh" | "aged") => {
    const size = new Map<string, number>();
    for (const r of list) size.set(r.group, (size.get(r.group) ?? 0) + 1);
    return list.flatMap<SideListEntry>((row, index) => {
      const previous = list[index - 1];
      const open = !shutOf(row.group);
      const entries: SideListEntry[] = [];
      if (row.group !== (previous?.group ?? "")) {
        entries.push({ key: `group:${section}:${row.group}`, node: heading(row.group, size.get(row.group)!, open) });
      }
      if (open) entries.push({ key: `row:${keyOf.get(row)}`, row });
      return entries;
    });
  };
  const fold = old && aged.length > 0 ? (
    <button type="button" data-old-fold data-open={showOld} tabIndex={-1}
      onClick={() => setShowOld(value => !value)}
      className={cn("flex min-h-row-1 w-full items-center text-left text-caption text-tertiary hover:bg-fill",
        narrow ? "px-group" : "rounded-md px-row", RING)}>
      {showOld ? old.less : old.more(aged.length)}
    </button>
  ) : null;
  const entries: SideListEntry[] = [...run(fresh, "fresh"), ...(fold ? [{ key: "old", node: fold }] : []), ...(showOld ? run(aged, "aged") : [])];
  const long = virtual && entries.length > 40;
  // Keep mounted rows and focus when a long list is temporarily narrowed.
  if (long && !wasLong) setWasLong(true);
  const render = (entry: SideListEntry) => "node" in entry ? entry.node : one(entry.row);
  const tabEntry = entries.find(entry => "row" in entry && entry.row.id === stop)?.key;
  return (
    <div
      ref={element => { box.current = element; orderBox.current = element; }}
      data-side-list
      {...mark}
      // ↑ ↓ Home End walk the rows, the headings and the fold; ⏎ / Space
      // open the one with the ring — they are buttons (`lib/shortcuts`).
      onKeyDown={(e) => walkList(e, WALK)}
      className={narrow ? "pb-in" : "px-in pb-in"}
    >
      <DeleteDialog pending={pending} onDone={() => setPending(null)} />
      {virtual && (long || wasLong)
        ? <VirtualSideEntries entries={entries} render={render} tabEntry={tabEntry} />
        : entries.map(entry => <Fragment key={entry.key}>{render(entry)}</Fragment>)}
      <ScrollToTop />
    </div>
  );
}

type SideListEntry =
  | { key: string; row: SideRow }
  | { key: string; node: ReactNode };

function VirtualSideEntries({ entries, render, tabEntry }: {
  entries: SideListEntry[];
  render: (entry: SideListEntry) => ReactNode;
  tabEntry?: string;
}) {
  const coarse = useCoarse();
  const [estimatedHeight, setEstimatedHeight] = useState(64);
  useLayoutEffect(() => {
    const height = Number.parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--list-row"));
    if (height > 0) setEstimatedHeight(height);
  }, [coarse]);
  const committed = useRef<{ entries: SideListEntry[]; scroller: HTMLElement | null; list: HTMLDivElement | null }>(null);
  const previous = committed.current;
  const changedOrder = previous && (previous.entries.length !== entries.length ||
    previous.entries.some((entry, index) => {
      const next = entries[index];
      return entry.key !== next.key || ("row" in entry && "row" in next && entry.row.group !== next.row.group);
    }));
  const scroller = changedOrder ? previous?.scroller : null;
  let anchor: { index: number; top: number } | undefined;
  if (previous?.list && scroller && scroller.scrollTop > 0) {
    const indexes = new Map(entries.map((entry, index) => [entry.key, index]));
    const viewport = scroller.getBoundingClientRect();
    for (const item of previous.list.querySelectorAll<HTMLElement>(":scope > [data-index]")) {
      const rect = item.getBoundingClientRect();
      if (rect.top >= viewport.bottom) break;
      if (rect.bottom <= viewport.top) continue;
      // A filter with no surviving visible rows starts at its first result.
      anchor ??= { index: 0, top: 0 };
      const before = previous.entries[Number(item.dataset.index)];
      const index = indexes.get(before.key);
      if (index === undefined) continue;
      const after = entries[index];
      // Keep a neighbour in place when the row itself moves to another group.
      if ("row" in before && "row" in after && before.row.group !== after.row.group) continue;
      anchor = { index, top: rect.top - viewport.top };
      break;
    }
  }
  const rows = useVirtualRows(entries, entry => entry.key, estimatedHeight, {retainedKey: tabEntry});
  useLayoutEffect(() => {
    const { body, virtualizer } = rows;
    const scroller = virtualizer.scrollElement;
    const list = body.current;
    committed.current = { entries, scroller, list };
    if (!anchor || !scroller || !list) return;
    const rendered = list.querySelector(`:scope > [data-index="${anchor.index}"]`);
    const start = rendered
      ? scroller.scrollTop + rendered.getBoundingClientRect().top - scroller.getBoundingClientRect().top
      : virtualizer.measurementsCache[anchor.index]?.start;
    if (start !== undefined) virtualizer.scrollToOffset(Math.max(0, start - anchor.top), { behavior: "instant" });
  });
  const navigate = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.altKey || event.metaKey || event.ctrlKey || event.shiftKey) return;
    const active = document.activeElement;
    if (!(active instanceof HTMLElement) || !active.matches(WALK)) return;
    const row = active.closest<HTMLElement>("[data-index]");
    if (!row || row.parentElement !== event.currentTarget) return;
    const index = Number(row.dataset.index);
    const backwards = event.key === "ArrowUp" || event.key === "End";
    const stops = [...row.querySelectorAll<HTMLElement>(WALK)];
    const at = stops.indexOf(active);
    const adjacent = event.key === "ArrowUp" ? stops[at - 1] : stops[at + 1];
    let next = index;
    switch (event.key) {
      case "Home": next = 0; break;
      case "End": next = entries.length - 1; break;
      case "ArrowUp": if (!adjacent) next--; break;
      case "ArrowDown": if (!adjacent) next++; break;
      default: return;
    }
    event.preventDefault();
    event.stopPropagation();
    if (adjacent && next === index && (event.key === "ArrowUp" || event.key === "ArrowDown")) {
      adjacent.focus();
      adjacent.scrollIntoView({ block: "nearest" });
    } else if (next >= 0 && next < entries.length) rows.setFocus({ index: next, selector: WALK, last: backwards });
  };
  return <VirtualRows items={entries} rows={rows} onKeyDown={navigate}>{render}</VirtualRows>;
}

/**
 * **The right corners give way before the name** (「优先折叠 branch 名,保留
 * 工作区名」, the workspace row's rule since 2026-09; every list's since
 * UX-15). As wide as the state wants, but never more than what the row has
 * left once the name is whole — and never less than the time under it,
 * which is not cut (an 「ago」 missing its tail is a different amount of
 * time), nor than a part of the state that says it is kept whole
 * (`data-corner-keep`: a workspace's git counts, UX-48 — its branch is cut
 * first). Measured, because what the name needs is its own text's width,
 * which no flex rule can hand a sibling. The title's aside is not counted:
 * it is cut first, to nothing.
 */
/**
 * **How wide a name's words are as laid out**, cut or not — never its
 * box. A title with no aside is a block (`data-side-title`), which the
 * row stretches to its whole column, so the box's width (and its
 * `scrollWidth`) is whatever the corners left it: measured that way the
 * corners' room was their own width rounded down, and a state with a
 * fractional width ("39%" beside its ring) lost the fraction (UX-48,
 * the face gate's `corners` c). Text runs are measured instead: a range
 * over a text node is as wide as its glyphs, overflow included.
 */
function wordsWidth(el: HTMLElement): number {
  const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
  const range = document.createRange();
  let left = Infinity;
  let right = -Infinity;
  for (let n = walk.nextNode(); n; n = walk.nextNode()) {
    range.selectNodeContents(n);
    const b = range.getBoundingClientRect();
    if (b.width === 0) continue;
    left = Math.min(left, b.left);
    right = Math.max(right, b.right);
  }
  return right > left ? right - left : 0;
}

function Corners({ top, bottom }: { top?: ReactNode; bottom?: ReactNode }) {
  const box = useRef<HTMLSpanElement | null>(null);
  const fit = useCallback(() => {
    const el = box.current;
    const text = el?.closest<HTMLElement>("[data-side-text]");
    const name = text?.querySelector<HTMLElement>("[data-side-name]") ?? text?.querySelector<HTMLElement>("[data-side-title]");
    if (!el || !text || !name) return;
    const cs = getComputedStyle(text);
    const room =
      text.clientWidth -
      Number.parseFloat(cs.paddingLeft) -
      Number.parseFloat(cs.paddingRight) -
      Number.parseFloat(cs.columnGap || "0") -
      // The name's own text: a row's title cuts itself (`truncate` on
      // its own box), so the outer box only reports what it was given.
      Math.ceil(wordsWidth(name));
    const time = el.querySelector<HTMLElement>('[data-corner="bottom"]')?.scrollWidth ?? 0;
    const keep = el.querySelector<HTMLElement>("[data-corner-keep]")?.scrollWidth ?? 0;
    el.style.maxWidth = `${Math.max(time, keep, room)}px`;
  }, []);
  // Every render: a rename or a new state changes what the two need.
  useLayoutEffect(fit);
  useLayoutEffect(() => {
    const text = box.current?.closest<HTMLElement>("[data-side-text]");
    if (!text) return;
    const watch = new ResizeObserver(fit);
    watch.observe(text);
    return () => watch.disconnect();
  }, [fit]);
  return (
    <span
      ref={box}
      data-side-corners
      className="flex min-w-0 flex-none flex-col items-end gap-xxs text-caption tabular-nums text-muted-foreground"
    >
      {top && (
        // A flex row: its words are a flex item, which keeps its width
        // unless told it may shrink (`min-w-0`) — the branch would spill
        // past the corner instead of being cut.
        <span data-corner="top" className="flex max-w-full min-w-0 items-center gap-xxs overflow-hidden [&>*]:min-w-0">
          {top}
        </span>
      )}
      {bottom && (
        <span data-corner="bottom" className="whitespace-nowrap">
          {bottom}
        </span>
      )}
    </span>
  );
}
