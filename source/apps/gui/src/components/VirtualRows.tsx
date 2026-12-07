import { Fragment, useCallback, useLayoutEffect, useRef, useState, type Key, type KeyboardEvent, type ReactNode } from "react";
import { defaultRangeExtractor, useVirtualizer } from "@tanstack/react-virtual";

/** The list uses its existing scroll pane, including any header above it. */
type VirtualRowsOptions = {
  retainedKey?: Key;
  scrollSelector?: string;
  enabled?: boolean;
  follow?: boolean;
  positioned?: boolean;
  /** Nested lists join an existing viewport without resetting its position. */
  sharedScroll?: boolean;
};

export function useVirtualRows<T, E extends HTMLElement = HTMLDivElement>(
  items: readonly T[], itemKey: (item: T, index: number) => Key, estimatedHeight: number | ((index: number) => number),
  { retainedKey, scrollSelector, enabled = true, follow, positioned = false, sharedScroll = false }: VirtualRowsOptions = {},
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
  const [geometry, setGeometry] = useState<{ element: HTMLElement | null; margin: number }>({ element: null, margin: 0 });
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
      setGeometry(previous => previous.element === scroll && previous.margin === margin ? previous : { element: scroll, margin });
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
  }, [list, scrollSelector, enabled]);
  const keyOf = useRef(itemKey);
  keyOf.current = itemKey;
  // TanStack owns the native origin and all prepend compensation. Artificial
  // leading rows can become the anchor at an unloaded edge and then vanish.
  const getItemKey = useCallback((index: number) => keyOf.current(items[index],index), [items]);
  const estimateSize = typeof estimatedHeight === 'number' ? () => estimatedHeight : estimatedHeight;
  const keep = [focusedKey, retainedKey].filter(key => key !== undefined)
    .map(key => items.findIndex((item, index) => itemKey(item, index) === key)).filter(index => index >= 0);
  if (focus && focus.index < items.length) keep.push(focus.index);
  const rangeExtractor = useCallback((range: Parameters<typeof defaultRangeExtractor>[0]) =>
    [...new Set([...defaultRangeExtractor(range), ...keep])].sort((a, b) => a - b), [keep[0], keep[1], keep[2]]);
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
    // A chat keeps its keyed reading anchor when follow is paused, too.
    // Switching to start anchoring on an upward gesture disables prepend and
    // trim compensation exactly when a historical reader needs it.
    anchorTo: follow === undefined ? "start" : "end",
    followOnAppend: follow ?? false,
    scrollEndThreshold: follow === false ? -1 : 1,
  });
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
  return { body, setBody, virtualizer, setFocusedKey, setFocus, positioned, preserveReadingRow,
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
