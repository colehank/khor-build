import { Fragment, useCallback, useLayoutEffect, useMemo, useRef, useState, type Key, type KeyboardEvent, type ReactNode } from "react";
import { defaultRangeExtractor, useVirtualizer } from "@tanstack/react-virtual";

/** Let short wheel reversals use the rows we already measured. Keep two
 * neighbours on either side, and refill the usual buffer on larger moves.
 * This only chooses mounted indices. TanStack still owns the exact visible
 * range, live item keys, size corrections and scroll position. */
function chatMountRange() {
  type Range = Parameters<typeof defaultRangeExtractor>[0];
  let buffer: Range | undefined;
  return (visible: Range): Range => {
    const { startIndex, endIndex, count, overscan } = visible;
    const reserve = Math.min(2, overscan);
    if (buffer && buffer.count === count && buffer.overscan === overscan
      && buffer.endIndex - buffer.startIndex <= endIndex - startIndex
      && buffer.startIndex - overscan <= Math.max(0, startIndex - reserve)
      && buffer.endIndex + overscan >= Math.min(count - 1, endIndex + reserve)) {
      return buffer;
    }
    buffer = visible;
    return visible;
  };
}

/** The list uses its existing scroll pane, including any header above it. */
type VirtualKeyIndex = { readonly items: readonly unknown[]; readonly get: (key: Key) => number | undefined };
function virtualKeyIndex<T>(items: readonly T[], itemKey: (item: T, index: number) => Key, key: Key, keyIndex?: VirtualKeyIndex): number {
  const candidate = keyIndex && keyIndex.items === items ? keyIndex.get(key) : undefined;
  if (candidate !== undefined && Number.isInteger(candidate) && candidate >= 0 && candidate < items.length
    && itemKey(items[candidate], candidate) === key) return candidate;
  return items.findIndex((item, index) => itemKey(item, index) === key);
}
type VirtualRowsOptions = {
  retainedKey?: Key;
  /** Optional first-position lookup tied to this exact immutable items array. */
  keyIndex?: VirtualKeyIndex;
  scrollSelector?: string;
  enabled?: boolean;
  follow?: boolean;
  positioned?: boolean;
  /** Nested lists join an existing viewport without resetting its position. */
  sharedScroll?: boolean;
  /** Keyboard list navigation must respect its measured native header/footer. */
  scrollPadding?: boolean;
};

export function useVirtualRows<T, E extends HTMLElement = HTMLDivElement>(
  items: readonly T[], itemKey: (item: T, index: number) => Key, estimatedHeight: number | ((index: number) => number),
  { retainedKey, keyIndex, scrollSelector, enabled = true, follow, positioned = false, sharedScroll = false, scrollPadding = false }: VirtualRowsOptions = {},
) {
  // A short chat needs the same keyed and iOS gesture compensation as a
  // long chat. Switching to native flow drops that compensation on prepend.
  const overscan = 5;
  const body = useRef<E>(null);
  const readingRow = useRef<{element: HTMLElement; current: () => boolean} | null>(null);
  const preserveReadingRow = (content: HTMLElement, current: () => boolean) => {
    const element = content.closest<HTMLElement>("[data-index]");
    readingRow.current = element && element.parentElement === body.current ? {element, current} : null;
  };
  const [list, setList] = useState<E | null>(null);
  const setBody = useCallback((element: E | null) => {
    body.current = element;
    setList(element);
  }, []);
  const [geometry, setGeometry] = useState<{ element: HTMLElement | null; margin: number; paddingStart: number; paddingEnd: number }>({ element: null, margin: 0, paddingStart: 0, paddingEnd: 0 });
  const [focusedKey, setFocusedKey] = useState<Key>();
  const [focus, setFocus] = useState<{ index: number; selector: string; last: boolean }>();
  useLayoutEffect(() => {
    if (!list || !enabled) return;
    let element = scrollSelector ? list.closest<HTMLElement>(scrollSelector) : list.parentElement;
    while (!scrollSelector && element && !/auto|scroll/.test(getComputedStyle(element).overflowY)) element = element.parentElement;
    if (!element) return;
    const scroll = element;
    const update = () => {
      const margin = Math.round(list.getBoundingClientRect().top - scroll.getBoundingClientRect().top + scroll.scrollTop - scroll.clientTop);
      // CSS scroll-padding describes the same measured header/footer used by
      // native scrollIntoView. Cache it with geometry rather than reading style
      // on each virtualizer scroll render; only side-list navigation opts in.
      const padding = scrollPadding ? getComputedStyle(scroll) : null;
      const paddingStart = Number.parseFloat(padding?.scrollPaddingTop ?? "") || 0;
      const paddingEnd = Number.parseFloat(padding?.scrollPaddingBottom ?? "") || 0;
      setGeometry(previous => previous.element === scroll && previous.margin === margin && previous.paddingStart === paddingStart && previous.paddingEnd === paddingEnd
        ? previous : { element: scroll, margin, paddingStart, paddingEnd });
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(scroll);
    observer.observe(list);
    // Notices and controls above the list can change its origin.
    const watchPreceding = () => {
      for (let node: HTMLElement | null = list; node && node !== scroll; node = node.parentElement) {
        for (let before = node.previousElementSibling; before; before = before.previousElementSibling) observer.observe(before);
      }
    };
    watchPreceding();
    const mutation = new MutationObserver(() => { watchPreceding(); update(); });
    for (let node = list.parentElement; node; node = node.parentElement) {
      mutation.observe(node, { childList: true });
      if (node === scroll) break;
    }
    return () => { observer.disconnect(); mutation.disconnect(); };
  }, [list, scrollSelector, enabled, scrollPadding]);
  const keyOf = useRef(itemKey);
  keyOf.current = itemKey;
  // TanStack owns the native origin and all prepend compensation. Artificial
  // leading rows can become the anchor at an unloaded edge and then vanish.
  const getItemKey = useCallback((index: number) => keyOf.current(items[index],index), [items]);
  const estimateSize = typeof estimatedHeight === 'number' ? () => estimatedHeight : estimatedHeight;
  const keep = [focusedKey, retainedKey].filter(key => key !== undefined)
    .map(key => virtualKeyIndex(items, itemKey, key, keyIndex)).filter(index => index >= 0);
  if (focus && focus.index < items.length) keep.push(focus.index);
  const bufferedRange = useMemo(() => positioned ? chatMountRange() : null, [positioned]);
  const rangeExtractor = useCallback((range: Parameters<typeof defaultRangeExtractor>[0]) =>
    [...new Set([...defaultRangeExtractor(bufferedRange ? bufferedRange(range) : range), ...keep])].sort((a, b) => a - b), [bufferedRange, keep[0], keep[1], keep[2]]);
  const virtualizer = useVirtualizer({
    count: items.length,
    // TanStack writes initialOffset when attaching its scroll element. A
    // nested directory must wait for that element, then join its live offset;
    // caching the default zero before attachment resets the whole chat.
    enabled: enabled && (!sharedScroll || geometry.element !== null),
    initialOffset: sharedScroll ? () => geometry.element?.scrollTop ?? 0 : undefined,
    getScrollElement: () => geometry.element,
    getItemKey,
    estimateSize,
    useAnimationFrameWithResizeObserver: true,
    overscan,
    rangeExtractor,
    scrollMargin: geometry.margin,
    scrollPaddingStart: geometry.paddingStart,
    scrollPaddingEnd: geometry.paddingEnd,
    // A chat keeps its keyed reading anchor when follow is paused, too.
    // Switching to start anchoring on an upward gesture disables prepend and
    // trim compensation exactly when a historical reader needs it.
    anchorTo: follow === undefined ? "start" : "end",
    followOnAppend: follow ?? false,
    scrollEndThreshold: follow === false ? -1 : 1,
  });
  /** A checkpoint needs both the measured row and its settled scroll origin.
   * A short estimated list is bottom-aligned by the chat column; measuring a
   * tall first row moves that origin. Restoring before that shift loses it. */
  const readingRowReady = (content: HTMLElement) => {
    const row=content.closest<HTMLElement>('[data-index]'), list=body.current, scroll=geometry.element;
    if(!row||row.parentElement!==list||!list||!scroll)return false;
    const item=virtualizer.getVirtualItems().find(item=>item.index===Number(row.dataset.index));
    if(!item||!virtualizer.itemSizeCache.has(item.key))return false;
    const bounds=list.getBoundingClientRect(), view=scroll.getBoundingClientRect();
    return Math.abs((virtualizer.scrollOffset??0)-scroll.scrollTop)<=1
      && Math.abs(row.getBoundingClientRect().height-item.size)<=1
      && Math.abs(bounds.height-virtualizer.getTotalSize())<=1
      && Math.round(bounds.top-view.top+scroll.scrollTop-scroll.clientTop)===virtualizer.options.scrollMargin;
  };
  useLayoutEffect(() => {
    if (!positioned) return;
    // A prepended ACP page can extend an already measured paragraph above
    // the fold. Keep that delta even during backward reading; growth of a
    // paragraph spanning the viewport belongs below the reader, not above.
    virtualizer.shouldAdjustScrollPositionOnItemSizeChange = (item, _delta, instance) => {
      const offset = instance.scrollOffset ?? 0;
      // A previous row's bottom padding can still cross the fold when the
      // first visible message is already the next one. Resizing above that
      // message must move the viewport by the same delta, including during
      // WebKit's deferred wheel writes. TanStack owns that compensation.
      const anchor = readingRow.current;
      if (anchor) {
        if (anchor.element.parentElement === body.current && anchor.current())
          return item.index < Number(anchor.element.dataset.index);
        readingRow.current = null;
      }
      return instance.itemSizeCache.has(item.key) ? item.end <= offset : item.start < offset;
    };
    return () => { virtualizer.shouldAdjustScrollPositionOnItemSizeChange = undefined; };
  }, [virtualizer, positioned]);
  useLayoutEffect(() => {
    if (!focus || !body.current) return;
    const element = body.current.querySelector(`:scope > [data-index="${focus.index}"]`);
    const candidates = element?.querySelectorAll<HTMLElement>(focus.selector);
    const target = candidates?.[focus.last ? candidates.length - 1 : 0];
    if (!target) return;
    virtualizer.scrollToIndex(focus.index, { align: "auto" });
    target.focus({ preventScroll: true });
    setFocus(undefined);
  });
  return { body, setBody, virtualizer, setFocusedKey, setFocus, positioned, preserveReadingRow, readingRowReady,
    indexOfItem: (index: number) => index };
}

export function VirtualRows<T>({ items, rows, children, onKeyDown, rowClassName, rowAttributes }: {
  items: readonly T[];
  rows: ReturnType<typeof useVirtualRows<T>>;
  children: (item: T, index: number) => ReactNode;
  rowClassName?: string | ((item: T) => string);
  rowAttributes?: (item: T, index: number) => Record<`data-${string}`, string|number|undefined>;
  onKeyDown?: (event: KeyboardEvent<HTMLDivElement>) => void;
}) {
  const { setBody, virtualizer, setFocusedKey, positioned } = rows;
  const mounted = virtualizer.getVirtualItems();
  let end = 0;
  return <div ref={setBody} className="[overflow-anchor:none]" data-virtual-list onKeyDown={onKeyDown}
    style={positioned ? { height: virtualizer.getTotalSize(), position: "relative", flexShrink: 0 } : undefined}>
    {mounted.map(row => {
      const space = row.start - virtualizer.options.scrollMargin - end;
      end = row.end - virtualizer.options.scrollMargin;
      const index = row.index;
      const className = typeof rowClassName === "function" ? rowClassName(items[index]) : rowClassName;
      return <Fragment key={row.key}>
        {!positioned && space > 0 && <div aria-hidden="true" style={{ height: space }} />}
        <div {...rowAttributes?.(items[index],index)} ref={virtualizer.measureElement} data-index={row.index} className={className ? `flow-root ${className}` : "flow-root"}
          style={positioned ? { position: "absolute", top: 0, left: 0, width: "100%", transform: `translateY(${row.start - virtualizer.options.scrollMargin}px)` } : undefined}
          onFocusCapture={() => setFocusedKey(row.key)}
          onBlurCapture={event => {
            if (!event.currentTarget.contains(event.relatedTarget)) setFocusedKey(undefined);
          }}>
          {children(items[index], index)}
        </div>
      </Fragment>;
    })}
    {!positioned && <div aria-hidden="true" style={{ height: Math.max(0, virtualizer.getTotalSize() - end), flexShrink: 0 }} />}
  </div>;
}
