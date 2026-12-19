import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import { useHistoryTurnDirectory } from "@/hooks/use-history-turn-directory";
import { useHistoryReadingTurn } from "@/hooks/use-history-reading-turn";
import { IconBookmark } from "@/components/icons";
import { Button } from "@/components/ui/button";
import { Popover, PopoverAnchor, PopoverContent } from "@/components/ui/popover";
import { VirtualRows, useVirtualRows } from "@/components/VirtualRows";
import type { HistoryPage } from "@/gen/bindings/HistoryPage";
import { gui, speaking } from "@/gen/catalog";
import { historyApi } from "@/lib/history-api";
import { projectHistory, type HistoryPaintStep } from "@/lib/history-paint";
import { historyTurns, mergeHistoryTurns, enrichHistoryTurns, historyTurnIndex, type TurnLocation, type TurnPreview } from "@/lib/history-turns";
import { EMPTY_HISTORY_WINDOW, historyEntries, historyReferences, receiveHistoryPage, type HistoryWindow } from "@/lib/history-window";

const TICK_HEIGHT = 24;
const RAIL_HEIGHT_PERCENT = 55;
const railWidth = "w-6 shrink-0 md:w-[calc(var(--ctl-md)+var(--gap-in))]";

function turnPage(page: HistoryPage) {
  const window = receiveHistoryPage(EMPTY_HISTORY_WINDOW, page, "tail");
  const projection = projectHistory(historyEntries(window), historyReferences(window));
  return historyTurns(window, projection.steps);
}

function savedTurns(key: string): TurnLocation[] {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(key) ?? "[]");
    return Array.isArray(value) ? value.filter(turn => turn && typeof turn.entry === "string" && typeof turn.before === "string") : [];
  } catch {
    return [];
  }
}

export function HistoryTurnRail({ id, binding, window, steps, scroller, readingRows, onJump }: {
  id: string;
  binding: string;
  window: HistoryWindow;
  steps: readonly HistoryPaintStep[];
  scroller: RefObject<HTMLElement | null>;
  readingRows: readonly (string | undefined)[];
  onJump: (turn: TurnLocation) => void;
}) {
  const storage = `khor.history-turns:${JSON.stringify([id, binding])}`;
  const [favorites, setFavorites] = useState(() => savedTurns(storage));
  const [favoritesOnly, setFavoritesOnly] = useState(false);
  const [observed, setObserved] = useState<TurnPreview[]>([]);
  const [open, setOpen] = useState<string | null>(null);
  const [pointerTurn, setPointerTurn] = useState<string | null>(null);
  const pointerInside = useRef(false);
  const [remote, setRemote] = useState<ReturnType<typeof historyTurns>[number] | null>(null);
  const [previewFailed, setPreviewFailed] = useState(false);
  const closeTimer = useRef<number | undefined>(undefined);
  const favoriteToggle = useRef<HTMLButtonElement>(null);
  const previewSave = useRef<HTMLButtonElement>(null);
  const previewAnchor = useRef<HTMLButtonElement>(null);
  const touchPreview = useRef<string | null>(null);
  const source = useRef<ReturnType<typeof historyApi> | null>(null);
  useEffect(() => {
    const reader = historyApi(id, binding);
    source.current = reader;
    return () => {
      source.current = null;
      globalThis.clearTimeout(closeTimer.current);
      void reader.dispose();
    };
  }, [id, binding]);
  useEffect(() => {
    const restore = (event: StorageEvent) => { if (event.key === storage || event.key === null) setFavorites(savedTurns(storage)); };
    globalThis.addEventListener("storage", restore);
    return () => globalThis.removeEventListener("storage", restore);
  }, [storage]);

  const current = useMemo(() => historyTurns(window, steps), [window, steps]);
  const { directory, busy, failed } = useHistoryTurnDirectory(source, window);
  useEffect(() => {
    if (directory) {
      setObserved(previous => previous.length ? [] : previous);
    } else if (current.length) {
      setObserved(previous => mergeHistoryTurns(previous, current));
    }
  }, [current, directory]);
  const indexed = useMemo(() => directory ? enrichHistoryTurns(directory, current) : observed,
    [directory, current, observed]);
  const previewPositions = useMemo(() => historyTurnIndex(indexed), [indexed]);
  const previewFor = useCallback((entry: string) => {
    const at = previewPositions.get(entry);
    return at === undefined ? undefined : indexed[at];
  }, [indexed, previewPositions]);
  const locations = useMemo(() => favoritesOnly ? favorites.map(turn => previewFor(turn.entry) ?? turn) : indexed,
    [favoritesOnly, favorites, indexed, previewFor]);
  const saved = useMemo(() => new Set(favorites.map(turn => turn.entry)), [favorites]);
  const activeTurn = useHistoryReadingTurn(scroller, readingRows, indexed, window.latest);
  const highlightedTurn = open ?? pointerTurn;
  const positions = useMemo(() => historyTurnIndex(locations), [locations]);
  const keyIndex = useMemo(() => ({items: locations, get: (key: unknown) => typeof key === 'string' ? positions.get(key) : undefined}), [locations, positions]);
  const rows = useVirtualRows(locations, turn => turn.entry, TICK_HEIGHT,
    { retainedKey: highlightedTurn ?? activeTurn ?? undefined, keyIndex, scrollSelector: "[data-turn-index-scroll]" });
  const activeIndex = activeTurn === null ? -1 : positions.get(activeTurn) ?? -1;
  const highlightedIndex = highlightedTurn === null ? -1 : positions.get(highlightedTurn) ?? -1;
  const previewIndex = open === null ? undefined : positions.get(open);
  const previewTurn = open === null || previewFor(open) !== undefined || previewIndex === undefined ? undefined : locations[previewIndex];
  useEffect(() => {
    setRemote(null);
    setPreviewFailed(false);
    if (!previewTurn || !source.current) return;
    const controller = new AbortController();
    // A saved location carries no conversation text. Retrieve the preview
    // only when someone reads that bookmark.
    void source.current.page(previewTurn.before, false, controller.signal).then(page => {
      if (!page || controller.signal.aborted) return;
      const preview = page.reset ? undefined : turnPage(page).find(turn => turn.entry === previewTurn.entry);
      setRemote(preview ?? null);
      setPreviewFailed(!preview);
    }).catch(() => { if (!controller.signal.aborted) setPreviewFailed(true); });
    return () => controller.abort();
  }, [previewTurn]);

  const scroll = rows.virtualizer.scrollElement;
  useLayoutEffect(() => {
    if (!scroll) return;
    if (favoritesOnly) scroll.scrollTop = 0;
  }, [favoritesOnly, scroll, rows.virtualizer]);
  useLayoutEffect(() => {
    if (!scroll || activeIndex < 0 || pointerInside.current) return;
    const mark = rows.virtualizer.measurementsCache[activeIndex];
    if (!mark || scroll.clientHeight <= 0) return;
    const center = mark.start + mark.size / 2;
    if (center < scroll.scrollTop + TICK_HEIGHT || center > scroll.scrollTop + scroll.clientHeight - TICK_HEIGHT)
      rows.virtualizer.scrollToIndex(activeIndex, {align:"center", behavior:"instant"});
  }, [scroll, activeIndex, locations.length, rows.virtualizer, rows.virtualizer.scrollRect?.height]);
  const markEdges = (element: HTMLElement) => {
    element.toggleAttribute("data-cut-top", element.scrollTop > 1);
    element.toggleAttribute("data-cut-bottom", element.scrollHeight - element.clientHeight - element.scrollTop > 1);
  };
  useLayoutEffect(() => {
    if (!scroll) return;
    markEdges(scroll);
    const observer = new ResizeObserver(() => markEdges(scroll));
    observer.observe(scroll);
    return () => observer.disconnect();
  }, [scroll, locations]);

  const dismiss = useCallback(() => {
    globalThis.clearTimeout(closeTimer.current);
    setOpen(null);
  }, []);
  const reveal = (entry: string) => {
    globalThis.clearTimeout(closeTimer.current);
    setOpen(entry);
  };
  const leave = () => {
    globalThis.clearTimeout(closeTimer.current);
    closeTimer.current = globalThis.setTimeout(() => setOpen(null), 180);
  };
  const jump = (turn: TurnLocation) => {
    dismiss();
    onJump(turn);
  };
  const save = (turn: TurnLocation) => {
    const { entry, before, atMs } = turn;
    const removing = saved.has(entry);
    const next = removing ? favorites.filter(item => item.entry !== entry) : [...favorites, { entry, before, atMs }];
    setFavorites(next);
    try { localStorage.setItem(storage, JSON.stringify(next)); } catch { /* The visible bookmark still works for this session. */ }
    if (removing && favoritesOnly) {
      favoriteToggle.current?.focus({ preventScroll: true });
      if (!next.length) setFavoritesOnly(false);
      dismiss();
    }
  };
  const step = (event: KeyboardEvent<HTMLDivElement>) => {
    const target = event.target as HTMLElement;
    const row = target.closest<HTMLElement>("[data-index]");
    if (!row || !target.matches("[data-turn-index-entry]")) return;
    const index = Number(row.dataset.index);
    const next = { ArrowUp: index - 1, ArrowDown: index + 1, Home: 0, End: locations.length - 1 }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    rows.setFocus({ index: Math.max(0, Math.min(next, locations.length - 1)), selector: "[data-turn-index-entry]", last: false });
  };
  // Keep the reading column the same width if a tool-only archive has no
  // prompts. Removing the gutter here rewraps a paragraph under the pointer.
  if (!indexed.length && !busy && !failed && !favorites.length)
    return <div aria-hidden="true" data-band-aside data-turn-index-empty className={railWidth}/>;

  return <nav data-band-aside data-chat-turn-index aria-label={gui.history_turn_index}
    onPointerEnter={() => { pointerInside.current = true; }} onPointerLeave={() => { pointerInside.current = false; }}
    className={`flex flex-col justify-center gap-xxs py-in ${railWidth}`}>
    <Button ref={favoriteToggle} size="icon" variant="ghost" className="self-start"
      aria-label={gui.history_turn_favorites} aria-pressed={favoritesOnly} title={gui.history_turn_favorites}
      data-turn-index-favorites disabled={!favorites.length} onClick={() => { dismiss(); setFavoritesOnly(value => !value); }} icon={<IconBookmark marked={favoritesOnly}/>} />
    {(!locations.length || failed || busy) && <span className="sr-only" role="status">
      {failed ? gui.history_read_failed : busy ? gui.history_searching : gui.history_turn_empty}
    </span>}
    <div data-turn-index-scroll aria-busy={busy} className="min-h-ctl-sm w-full overflow-y-auto overscroll-contain"
      style={{ maxHeight: `${RAIL_HEIGHT_PERCENT}%` }}
      onScroll={event => markEdges(event.currentTarget)} onWheel={event => event.stopPropagation()}>
      <VirtualRows items={locations} rows={rows} onKeyDown={step}>{(turn, index) => {
        const preview = previewFor(turn.entry) ?? (remote?.entry === turn.entry ? remote : undefined);
        const trigger = (event: KeyboardEvent<HTMLButtonElement>) => {
          if ((event.key === "ArrowRight" || (event.key === "Tab" && !event.shiftKey)) && previewSave.current && open === turn.entry) {
            event.preventDefault();
            previewSave.current.focus();
          } else if (event.key === "Escape") dismiss();
        };
        const date = new Date(turn.atMs ?? Number.NaN);
        const pinned = saved.has(turn.entry);
        const active = activeTurn === turn.entry;
        const nearBookmark = !favoritesOnly && [locations[index - 1], locations[index + 1]].some(neighbor => neighbor && saved.has(neighbor.entry));
        const distance = highlightedIndex < 0 ? Infinity : Math.abs(index - highlightedIndex);
        const width = distance === 0 ? (pinned ? "w-5" : "w-6")
          : distance <= 3 ? ["w-6", "w-5", "w-4", "w-3"][distance] : active ? "w-4" : "w-2.5";
        const label = pinned ? gui.history_turn_remove : gui.history_turn_save;
        return <Popover open={open === turn.entry} onOpenChange={value => {
          if (!value) setOpen(active => active === turn.entry ? null : active);
        }}>
          <PopoverAnchor asChild>
            <button ref={open === turn.entry ? previewAnchor : undefined} type="button" data-turn-index-entry={turn.entry} data-bookmarked={pinned ? "" : undefined}
              aria-label={preview?.prompt || gui.history_turn_preview}
              aria-current={active ? "location" : undefined}
              aria-expanded={open === turn.entry}
              className="flex h-6 w-full items-center rounded-sm focus-visible:outline-ring"
              onPointerEnter={event => {
                if (event.pointerType !== "mouse") return;
                setPointerTurn(turn.entry);
                reveal(turn.entry);
              }}
              onPointerLeave={() => {
                setPointerTurn(current => current === turn.entry ? null : current);
                leave();
              }}
              onPointerDown={event => {
                if (event.pointerType !== "mouse") touchPreview.current = open === turn.entry ? null : turn.entry;
              }}
              onFocus={() => reveal(turn.entry)} onBlur={leave}
              onKeyDown={trigger} onClick={() => {
                if (touchPreview.current === turn.entry) {
                  touchPreview.current = null;
                  reveal(turn.entry);
                } else jump(turn);
              }}>
              <span aria-hidden className="grid w-full flex-none place-items-center md:w-ctl-md">
                <span className="flex w-2.5 items-center">
                  <span data-turn-tick={pinned ? "bookmark" : nearBookmark ? "neighbor" : "normal"}
                    data-turn-current={active ? "" : undefined}
                    data-turn-proximity={distance <= 3 ? distance : undefined}
                    className={`h-0.5 ${width} flex-none rounded-full bg-muted-foreground/60 data-[turn-tick=neighbor]:bg-muted-foreground data-[turn-tick=bookmark]:bg-foreground
                      data-[turn-current]:bg-foreground data-[turn-proximity=0]:bg-foreground
                      motion-safe:transition-[width,background-color] motion-safe:duration-(--dur-120) motion-safe:ease-(--ease-out)`}/>
                  {pinned && <span data-turn-bookmark-dot className="ms-0.5 size-0.5 shrink-0 rounded-full bg-foreground"/>}
                </span>
              </span>
            </button>
          </PopoverAnchor>
          <PopoverContent side="right" sideOffset={4} align="center" aria-label={gui.history_turn_preview}
            data-turn-preview={turn.entry} className="w-72 max-w-(--radix-popover-content-available-width) space-y-xxs"
            onPointerEnter={() => reveal(turn.entry)} onPointerLeave={leave}
            onFocusCapture={() => reveal(turn.entry)} onBlurCapture={event => { if (!event.currentTarget.contains(event.relatedTarget)) leave(); }}
            onFocusOutside={event => { if (previewAnchor.current?.contains(event.target as Node)) event.preventDefault(); }}
            onEscapeKeyDown={() => { previewAnchor.current?.focus({ preventScroll: true }); dismiss(); }}
            onOpenAutoFocus={event => event.preventDefault()} onCloseAutoFocus={event => event.preventDefault()}>
            <div className="flex items-center justify-between gap-in">
              <span className="text-caption tabular-nums text-muted-foreground">
                {Number.isFinite(date.getTime()) ? date.toLocaleString(speaking(), { dateStyle: "medium", timeStyle: "short" }) : gui.history_turn_preview}
              </span>
              <Button ref={open === turn.entry ? previewSave : undefined} size="sm" variant="ghost" aria-label={label} title={label} aria-pressed={pinned}
                data-turn-preview-save onClick={() => save(turn)} icon={<IconBookmark marked={pinned}/>} />
            </div>
            {preview ? <button type="button" data-turn-preview-jump
              className="block w-full space-y-xxs rounded-sm text-start focus-visible:outline-ring" onClick={() => jump(turn)}>
              <span className="line-clamp-2 break-words text-callout font-title">{preview.prompt || gui.history_turn_preview}</span>
              {preview.reply && <span className="line-clamp-3 break-words text-callout text-muted-foreground">{preview.reply}</span>}
            </button> : <p role="status" className="text-callout text-muted-foreground">{previewFailed ? gui.history_read_failed : gui.history_searching}</p>}
          </PopoverContent>
        </Popover>;
      }}</VirtualRows>
    </div>
  </nav>;
}
