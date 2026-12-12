import { Fragment, useCallback, useLayoutEffect, useRef, useState, type Key, type KeyboardEvent, type ReactNode } from "react";
import { defaultRangeExtractor, useVirtualizer } from "@tanstack/react-virtual";

/** The list uses its existing scroll pane, including any header above it. */
type VirtualRowsOptions = {
  retainedKey?: Key;
  scrollSelector?: string;
  enabled?: boolean;
  follow?: boolean;
  positioned?: boolean;
};

export function useVirtualRows<T, E extends HTMLElement = HTMLDivElement>(
  items: readonly T[], itemKey: (item: T, index: number) => Key, estimatedHeight: number,
  { retainedKey, scrollSelector, enabled = true, follow, positioned = false }: VirtualRowsOptions = {},
) {
  // Below two overscan bands every row can stay mounted. Let native flow
  // lay out long Markdown synchronously, keeping one owner of its position.
  const overscan = 5;
  const flow = positioned && items.length <= overscan * 2 + 1;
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
  // Preserve the old array in TanStack's previous options for prepend anchoring.
  const getItemKey = useCallback((index: number) => keyOf.current(items[index], index), [items]);
  const estimateSize = useCallback(() => estimatedHeight, [estimatedHeight]);
  const keep = [focusedKey, retainedKey].filter(key => key !== undefined)
    .map(key => items.findIndex((item, index) => itemKey(item, index) === key)).filter(index => index >= 0);
  if (focus && focus.index < items.length) keep.push(focus.index);
  const rangeExtractor = useCallback((range: Parameters<typeof defaultRangeExtractor>[0]) =>
    flow ? Array.from({length: range.count}, (_, index) => index) :
    [...new Set([...defaultRangeExtractor(range), ...keep])].sort((a, b) => a - b), [flow, keep[0], keep[1], keep[2]]);
  const virtualizer = useVirtualizer({
    count: items.length,
    enabled,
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
    anchorTo: flow || follow === undefined ? "start" : "end",
    followOnAppend: follow ?? false,
    scrollEndThreshold: follow === false ? -1 : 1,
  });
  useLayoutEffect(() => {
    if (!positioned) return;
    // A prepended ACP page can extend an already measured paragraph above
    // the fold. Keep that delta even during backward reading; growth of a
    // paragraph spanning the viewport belongs below the reader, not above.
    virtualizer.shouldAdjustScrollPositionOnItemSizeChange = (item, _delta, instance) => {
      if (flow) return false;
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
  }, [virtualizer, positioned, flow]);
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
  return { body, setBody, virtualizer, setFocusedKey, setFocus, positioned, flow, preserveReadingRow };
}

export function VirtualRows<T>({ items, rows, children, onKeyDown, rowClassName }: {
  items: readonly T[];
  rows: ReturnType<typeof useVirtualRows<T>>;
  children: (item: T, index: number) => ReactNode;
  rowClassName?: string;
  onKeyDown?: (event: KeyboardEvent<HTMLDivElement>) => void;
}) {
  const { setBody, virtualizer, setFocusedKey, positioned, flow } = rows;
  const mounted = virtualizer.getVirtualItems();
  let end = 0;
  return <div ref={setBody} className="[overflow-anchor:none]" data-virtual-list onKeyDown={onKeyDown}
    style={flow ? { display: "flex", flexDirection: "column", flexShrink: 0 } : positioned ? { height: virtualizer.getTotalSize(), position: "relative", flexShrink: 0 } : undefined}>
    {mounted.map(row => {
      const space = row.start - virtualizer.options.scrollMargin - end;
      end = row.end - virtualizer.options.scrollMargin;
      return <Fragment key={row.key}>
        {!positioned && space > 0 && <div aria-hidden="true" style={{ height: space }} />}
        <div ref={virtualizer.measureElement} data-index={row.index} className={rowClassName ? `flow-root ${rowClassName}` : "flow-root"}
          style={flow ? { flexShrink: 0 } : positioned ? { position: "absolute", top: 0, left: 0, width: "100%", transform: `translateY(${row.start - virtualizer.options.scrollMargin}px)` } : undefined}
          onFocusCapture={() => setFocusedKey(row.key)}
          onBlurCapture={event => {
            if (!event.currentTarget.contains(event.relatedTarget)) setFocusedKey(undefined);
          }}>
          {children(items[row.index], row.index)}
        </div>
      </Fragment>;
    })}
    {!positioned && <div aria-hidden="true" style={{ height: Math.max(0, virtualizer.getTotalSize() - end), flexShrink: 0 }} />}
  </div>;
}
