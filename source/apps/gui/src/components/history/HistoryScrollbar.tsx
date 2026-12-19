import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import { gui } from "@/gen/catalog";
import type { HistoryWindow } from "@/lib/history-window";
import {historyViewport, historyViewportFrame} from '@/lib/history-viewport';

const clamp = (value: number) => Math.min(1, Math.max(0, value));

export function HistoryScrollbar({ scroller, controls, history, entries, total, seek }: {
  scroller: RefObject<HTMLDivElement | null>;
  controls: string;
  history: HistoryWindow;
  entries: readonly (string | undefined)[];
  total: number;
  seek: (fraction: number) => Promise<void>;
}) {
  const track = useRef<HTMLDivElement>(null);
  const thumb = useRef<HTMLSpanElement>(null);
  const drag = useRef<{ pointer: number; offset: number } | null>(null);
  const intent = useRef(0);
  const [preview, setPreview] = useState<number | null>(null);
  const [bar, setBar] = useState({ position: 1, height: 0, travel: 0 });
  const older = !!history.older, latest = history.latest;
  const reading = useRef({ older, latest, entries, total });
  // A pending concurrent render may never commit. Native listeners should
  // sample the source that owns the mounted DOM until the next commit.
  useLayoutEffect(() => {
    reading.current = { older, latest, entries, total };
  }, [older, latest, entries, total]);
  const refresh = useRef(() => {});

  useLayoutEffect(() => {
    const view = scroller.current, rail = track.current;
    if (!view || !rail || !thumb.current) return;
    let minHeight = 0, styleDirty = true, input = reading.current;
    let child = view.firstElementChild;
    const update = ({from, to, tail}: ReturnType<typeof historyViewport>) => {
      if (styleDirty) {
        minHeight = parseFloat(getComputedStyle(thumb.current!).minHeight);
        styleDirty = false;
      }
      if (child !== view.firstElementChild) {
        if (child) observer.unobserve(child);
        child = view.firstElementChild;
        if (child) observer.observe(child);
      }
      const {total, older} = reading.current;
      const span = from===undefined||to===undefined?0:Math.max(0, to - from);
      const railHeight = rail.clientHeight;
      const height = Math.min(railHeight, Math.max(minHeight, railHeight * clamp(span / total)));
      const position = from===undefined?undefined:clamp(from / Math.max(1, total - span));
      let edge: number | null = null;
      if (!older && view.scrollTop <= 1) edge = 0;
      if (tail) edge = 1;
      setBar(old => {
        const next = edge ?? position ?? old.position;
        const travel = railHeight - height;
        return old.position === next && old.height === height && old.travel === travel
          ? old : { position: next, height, travel };
      });
    };
    const {schedule, cancel} = historyViewportFrame(view, read => update(read(reading.current.latest, reading.current.entries)));
    const observer = new ResizeObserver(() => { styleDirty = true; schedule(); });
    observer.observe(view);
    observer.observe(rail);
    if (child) observer.observe(child);
    // The initial thumb is positioned before paint. Later page commits join
    // the turn rail's shared RAF instead of forcing layout in each commit.
    update(historyViewport(view, reading.current.latest, reading.current.entries));
    const changed = () => {
      if (input === reading.current) return;
      input = reading.current;
      styleDirty = true;
      schedule();
    };
    refresh.current = changed;
    view.addEventListener('scroll', schedule, { passive: true });
    return () => {
      if (refresh.current === changed) refresh.current = () => {};
      cancel(); observer.disconnect(); view.removeEventListener('scroll', schedule);
    };
  }, [scroller]);
  useLayoutEffect(() => { refresh.current(); }, [scroller, total, entries, older, latest]);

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
