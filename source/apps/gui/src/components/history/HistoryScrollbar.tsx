import { useLayoutEffect, useMemo, useRef, useState, type RefObject } from "react";
import { gui } from "@/gen/catalog";
import type { HistoryItem } from "@/lib/history-paint";
import type { HistoryWindow } from "@/lib/history-window";

const clamp = (value: number) => Math.min(1, Math.max(0, value));

export function HistoryScrollbar({ scroller, controls, history, items, total, seek }: {
  scroller: RefObject<HTMLDivElement | null>;
  controls: string;
  history: HistoryWindow;
  items: HistoryItem[];
  total: number;
  seek: (fraction: number) => Promise<void>;
}) {
  const track = useRef<HTMLDivElement>(null);
  const thumb = useRef<HTMLSpanElement>(null);
  const drag = useRef<{ pointer: number; offset: number } | null>(null);
  const intent = useRef(0);
  const [preview, setPreview] = useState<number | null>(null);
  const [bar, setBar] = useState({ position: 1, height: 0, travel: 0 });
  const ranges = useMemo(() => {
    const result = new Map<string, [number, number]>();
    for (const item of items) {
      const records = item.historyRecords.flatMap(({ record }) => record ? [record] : []);
      if (records.length) result.set(item.displayKey ?? item.historyKey, [records[0].start, records.at(-1)!.end]);
    }
    return result;
  }, [items]);

  useLayoutEffect(() => {
    const view = scroller.current, rail = track.current;
    if (!view || !rail || !thumb.current) return;
    const minHeight = parseFloat(getComputedStyle(thumb.current).minHeight);
    const records = history.pages.flatMap(page =>
      [...page.references, ...page.entries.flatMap(entry => entry.record ? [entry.record] : [])]);
    const start = records.length ? Math.min(...records.map(record => record.start)) : 0;
    const end = records.length ? Math.max(...records.map(record => record.end)) : start;
    const update = () => {
      const viewport = view.getBoundingClientRect();
      // Locate the first and last visible part of a projected message. Large
      // tool records and virtual padding have no pixel-to-byte correspondence.
      let first: number | undefined, last: number | undefined;
      for (const node of view.querySelectorAll<HTMLElement>('[data-history-key]')) {
        const range = ranges.get(node.dataset.historyKey!);
        if (!range) continue;
        const row = node.getBoundingClientRect();
        if (!row.height || row.top >= viewport.bottom || row.bottom <= viewport.top) continue;
        const at = (y: number) => range[0] + (range[1] - range[0]) * clamp((y - row.top) / row.height);
        first ??= at(viewport.top);
        last = at(viewport.bottom);
      }
      const pixelHeight = Math.max(1, view.scrollHeight);
      const from = first ?? start + clamp(view.scrollTop / pixelHeight) * (end - start);
      const to = last ?? start + clamp((view.scrollTop + view.clientHeight) / pixelHeight) * (end - start);
      const span = Math.max(0, to - from);
      const height = Math.min(rail.clientHeight, Math.max(minHeight, rail.clientHeight * clamp(span / total)));
      const position = clamp(from / Math.max(1, total - span));
      let edge: number | null = null;
      if (!history.older && view.scrollTop <= 1) edge = 0;
      if (history.latest && pixelHeight - view.scrollTop - view.clientHeight <= 1) edge = 1;
      setBar(old => {
        const next = edge ?? (records.length ? position : old.position);
        const travel = rail.clientHeight - height;
        return old.position === next && old.height === height && old.travel === travel
          ? old : { position: next, height, travel };
      });
    };
    let frame = 0;
    const schedule = () => { if (!frame) frame = requestAnimationFrame(() => { frame = 0; update(); }); };
    update();
    const observer = new ResizeObserver(schedule);
    observer.observe(view);
    if (view.firstElementChild) observer.observe(view.firstElementChild);
    view.addEventListener('scroll', schedule, { passive: true });
    return () => { cancelAnimationFrame(frame); observer.disconnect(); view.removeEventListener('scroll', schedule); };
  }, [scroller, ranges, total, history]);

  const position = preview ?? bar.position;
  const fraction = (y: number, offset: number) =>
    clamp((y - track.current!.getBoundingClientRect().top - offset) / Math.max(1, bar.travel));
  const navigate = async (target: number) => {
    const revision = ++intent.current;
    setPreview(target);
    try { await seek(target); }
    finally {
      requestAnimationFrame(() => { if (intent.current === revision) setPreview(null); });
    }
  };
  const scrollBy = (delta: number) => {
    const view = scroller.current;
    if (!view || !delta) return;
    view.dispatchEvent(new WheelEvent('wheel', { deltaY: delta }));
    view.scrollBy(0, delta);
  };
  return <div ref={track} data-history-scrollbar="" data-dragging={preview !== null || undefined}
    role="scrollbar" tabIndex={0} aria-controls={controls} aria-label={gui.history_scroll_position}
    aria-orientation="vertical" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(position * 100)}
    onPointerDown={event => {
      if (event.button !== 0 || !event.isPrimary || !bar.travel) return;
      event.preventDefault();
      const el = event.currentTarget;
      el.focus({ preventScroll: true });
      el.setPointerCapture(event.pointerId);
      intent.current++;
      const y = event.clientY - el.getBoundingClientRect().top, thumb = bar.position * bar.travel;
      const offset = y >= thumb && y <= thumb + bar.height ? y - thumb : bar.height / 2;
      drag.current = { pointer: event.pointerId, offset };
      setPreview(fraction(event.clientY, offset));
    }}
    onPointerMove={event => {
      if (drag.current?.pointer === event.pointerId) setPreview(fraction(event.clientY, drag.current.offset));
    }}
    onPointerUp={event => {
      if (drag.current?.pointer !== event.pointerId) return;
      const target = fraction(event.clientY, drag.current.offset);
      drag.current = null;
      if (Math.abs(target - bar.position) > 0.000001) void navigate(target);
      else setPreview(null);
    }}
    onLostPointerCapture={() => { if (drag.current) { drag.current = null; setPreview(null); } }}
    onKeyDown={event => {
      const view = scroller.current;
      if (!view) return;
      if (event.key === 'Home' || event.key === 'End') void navigate(event.key === 'Home' ? 0 : 1);
      else if (['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown'].includes(event.key)) {
        const direction = event.key.endsWith('Up') ? -1 : 1;
        const distance = event.key.startsWith('Page') ? view.clientHeight : 40;
        // The same wheel admission lets keyboard steps cross a retained edge.
        scrollBy(direction * distance);
      } else return;
      event.preventDefault();
    }}
    onWheel={event => {
      const view = scroller.current;
      if (!view) return;
      scrollBy(event.deltaY * (event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? view.clientHeight : 1));
    }}>
    <span ref={thumb} data-history-thumb="" style={{ height: bar.height, transform: `translateY(${position * bar.travel}px)` }} />
  </div>;
}
