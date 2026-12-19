import { useCallback, useLayoutEffect, useRef, useState, type MouseEvent } from "react";

import {historyComposerRoom} from '@/lib/history-viewport';

type Anchor = { node: Element; top: number; kind: 'reading' | 'disclosure' };
const SCROLL_IDLE_MS = 200;
// scrollTop is fractional; scrollHeight and clientHeight are rounded. WebKit
// can also report offsets outside the actual scroll range during a bounce.
const BOTTOM_TOLERANCE = 1;
const bottomOf = (el: HTMLDivElement) => Math.max(0, el.scrollHeight - el.clientHeight);
const scrollOffset = (el: HTMLDivElement) => Math.max(0, Math.min(el.scrollTop, bottomOf(el)));
const atBottom = (el: HTMLDivElement) => bottomOf(el) - scrollOffset(el) <= BOTTOM_TOLERANCE;
/** A nested code/output scroller consumes its own wheel, including a contained
 * boundary. Only a wheel that can move this transcript grants its next scroll. */
function wheelMovesTranscript(el: HTMLDivElement, target: Element | null, delta: number) {
  if (!delta) return false;
  for (let node = target; node && node !== el; node = node.parentElement) {
    const style = getComputedStyle(node);
    if (!/^(auto|scroll)$/.test(style.overflowY)) continue;
    if (/^(contain|none)$/.test(style.overscrollBehaviorY)
      || (delta < 0 ? node.scrollTop > 0 : node.scrollTop + node.clientHeight < node.scrollHeight - 1)) return false;
  }
  return delta < 0 ? scrollOffset(el) > 0 : scrollOffset(el) < bottomOf(el);
}

/** Reader intent, end-follow policy, disclosures and viewport changes.
 * TanStack owns virtual row geometry; the nonvirtual face retains a DOM anchor.
 * Layout-driven scroll events must not be mistaken for a reader leaving the tail.
 */
export function useChatScroll(revision: unknown, virtual = false, latest = true) {
  const scroller = useRef<HTMLDivElement>(null), column = useRef<HTMLDivElement>(null);
  const latestNow = useRef(latest); latestNow.current = latest;
  const following = useRef(true), readingLatest = useRef(true), anchor = useRef<Anchor | null>(null);
  const layoutFrame = useRef(0), readerUntil = useRef(0), positionRevision = useRef(0);
  const layoutUntil = useRef(0);
  const readerFrame = useRef(0);
  const pendingWheel = useRef<{top: number; direction: number} | null>(null);
  const nativeReading = useRef(false), pointerHeld = useRef(false);
  const deferredLayout = useRef(false);
  const composerHadFocus = useRef(false);
  const viewportReading = useRef<{top: number; until: number} | null>(null);
  const position = useRef({ top: 0, height: 0, viewport: 0 });
  const [away, setAway] = useState(false), [fresh, setFresh] = useState(false);
  const [showReturn, setShowReturn] = useState(false);
  const updateReturnControl = useCallback((el: HTMLDivElement) => {
    const gap = bottomOf(el) - scrollOffset(el);
    // Reader intent pauses immediately; the control waits for a meaningful
    // distance. Separate show/hide thresholds avoid flicker around one edge.
    setShowReturn(shown => !latestNow.current || gap > Math.max(BOTTOM_TOLERANCE, Math.max(1,el.clientHeight-historyComposerRoom(el)) * (shown ? 0.2 : 0.6)));
  }, []);
  const [replyComplete, setReplyComplete] = useState(false);
  const remember = useCallback(() => {
    // TanStack owns keyed row anchoring and dynamic measurements. A second
    // DOM-row correction here would apply the same movement twice. Explicit
    // disclosure anchors and within-paragraph page restoration remain local.
    if (virtual) { anchor.current = null; return; }
    const el = scroller.current, body = column.current;
    if (!el || !body) return;
    const top = el.getBoundingClientRect().top;
    const nodes = body.children;
    const node = [...nodes].find(child => child.getBoundingClientRect().bottom > top);
    anchor.current = node ? { node, top: node.getBoundingClientRect().top - top, kind: 'reading' } : null;
  }, [virtual]);
  const releaseLayout = useCallback(() => {
    cancelAnimationFrame(layoutFrame.current);
    layoutFrame.current = 0;
    layoutUntil.current = 0;
  }, []);
  const releaseReader = useCallback(() => {
    cancelAnimationFrame(readerFrame.current);
    readerFrame.current = 0;
    readerUntil.current = 0;
    pendingWheel.current = null;
    nativeReading.current = false;
    deferredLayout.current = false;
    pointerHeld.current = false;
  }, []);
  const readPosition = useCallback(() => {
    const el = scroller.current;
    if (!el) return;
    positionRevision.current++;
    const top = scrollOffset(el);
    deferredLayout.current = false;
    // A real upward gesture can start with a single pixel before the rest of
    // the scroll arrives. Clamping the offset preserves that direction while
    // making a bounce beyond the bottom read as no movement.
    // The end of a retained historical page is not the conversation's end.
    // Loading the next page must preserve reading, not follow its last row.
    const near = latestNow.current && top >= position.current.top && atBottom(el);
    following.current = near;
    readingLatest.current = near;
    setAway(!near);
    updateReturnControl(el);
    if (near) { anchor.current = null; setFresh(false); setReplyComplete(false); }
    else remember();
    position.current = { top, height: el.scrollHeight, viewport: el.clientHeight };
  }, [remember, updateReturnControl]);
  const acceptReaderScroll = useCallback(() => {
    const el = scroller.current;
    if (!el) return false;
    const top = scrollOffset(el), wheel = pendingWheel.current;
    const wheelMoved = wheel && (top - wheel.top) * wheel.direction > 0.5;
    if ((pendingWheel.current && !wheelMoved)
      || (!wheelMoved && !nativeReading.current && !pointerHeld.current && !readerFrame.current && performance.now() > readerUntil.current)
      || Math.abs(top - position.current.top) < 0.5) return false;
    pendingWheel.current = null;
    nativeReading.current = 'onscrollend' in el;
    // Inertia extends ownership; an input that never scrolls expires on its own.
    cancelAnimationFrame(readerFrame.current);
    readerFrame.current = 0;
    readerUntil.current = performance.now() + SCROLL_IDLE_MS;
    releaseLayout();
    readPosition();
    return true;
  }, [readPosition, releaseLayout]);
  const sync = useCallback(function sync() {
    const el = scroller.current;
    if (!el || el.clientHeight === 0) return;
    if (acceptReaderScroll()) return;
    if (nativeReading.current) deferredLayout.current = true;
    // Input owns the interval before the compositor moves, as well as its
    // momentum. A layout write in either interval cancels native WebKit wheel
    // scrolling. scrollend retires that ownership; old engines use idle time.
    if (pendingWheel.current || nativeReading.current || pointerHeld.current) return;
    const resized = el.scrollHeight !== position.current.height || el.clientHeight !== position.current.viewport;
    // Native offset restoration may arrive after the observer's follow-up
    // frame. Keep that layout ownership until it settles; real input above
    // always wins immediately and clears this lease.
    if (resized) layoutUntil.current = performance.now() + SCROLL_IDLE_MS;
    if (resized && !layoutFrame.current) {
      // Caret/layout scroll restoration can arrive after ResizeObserver.
      layoutFrame.current = requestAnimationFrame(() => {
        layoutFrame.current = 0;
        sync();
      });
    }
    if (following.current) {
      const bottom = bottomOf(el);
      if (bottom - scrollOffset(el) > 0.5) el.scrollTop = bottom;
    }
    else if (viewportReading.current && performance.now() <= viewportReading.current.until) {
      const target = Math.min(viewportReading.current.top, bottomOf(el));
      if (Math.abs(scrollOffset(el) - target) > 0.5) el.scrollTop = target;
    }
    else if (anchor.current?.node.isConnected) {
      const { node, top } = anchor.current;
      const delta = node.getBoundingClientRect().top - el.getBoundingClientRect().top - top;
      if (Math.abs(delta) > 0.5) el.scrollTop += delta;
    }
    if (!following.current) setAway(!latestNow.current || !atBottom(el));
    updateReturnControl(el);
    position.current = { top: scrollOffset(el), height: el.scrollHeight, viewport: el.clientHeight };
  }, [acceptReaderScroll, updateReturnControl]);
  useLayoutEffect(() => {
    const el = scroller.current, body = column.current;
    if (!el || !body) return;
    const observer = new ResizeObserver(sync);
    observer.observe(el); observer.observe(body);
    let touchY: number | null = null;
    const touchStart = (event: TouchEvent) => { touchY = event.touches[0]?.clientY ?? null; };
    const touchEnd = () => { touchY = null; };
    const pointerEnd = () => { pointerHeld.current = false; };
    const scrollEnd = () => {
      if (!nativeReading.current) return;
      nativeReading.current = false;
      readerUntil.current = 0;
      // readPosition already captured this pan. Virtual rows have their own
      // anchor. Measuring them again here forces layout of newly mounted rows
      // before the browser has painted. A resize or revision that arrived
      // after the last scroll still needs its deferred sync.
      const settle = deferredLayout.current;
      deferredLayout.current = false;
      if (virtual && !following.current && !settle && !viewportReading.current && !anchor.current) return;
      remember();
      sync();
    };
    const readerInput = (event: Event) => {
      const target = event.target instanceof Element ? event.target : null;
      let delta = 0;
      if (event instanceof KeyboardEvent) {
        if (!/^(ArrowUp|ArrowDown|PageUp|PageDown|Home|End| )$/.test(event.key)
          || target?.closest("input, textarea, select, [contenteditable]")) return;
        if (event.key === " " && target?.closest("button, [role=button]")) return;
        delta = /^(ArrowUp|PageUp|Home)$/.test(event.key) || (event.key === ' ' && event.shiftKey) ? -1 : 1;
      }
      if (event instanceof PointerEvent) {
        if (event.type === "pointermove" && event.buttons === 0) return;
        // Activating a control may shrink its card and clamp scrollTop. That
        // is layout, not a request to pause canonical reading. Wheel/touch
        // gestures over the same control still take ownership below.
        if (target?.closest("button, [role=button], a, input, textarea, select, [contenteditable=true]")) return;
        pointerHeld.current = event.buttons !== 0;
      }
      if (event instanceof WheelEvent) delta = event.deltaY;
      if (event.type === 'touchmove') {
        const y = (event as TouchEvent).touches[0]?.clientY;
        if (y !== undefined && touchY !== null) delta = touchY - y;
        touchY = y ?? null;
      }
      // Browser/compositor delivery can outlast the inertia idle interval.
      // Keep one directional movement grant, rather than extending a timer.
      // A wheel past the end or consumed by a nested scroller gets no grant.
      if (delta) {
        if (!wheelMovesTranscript(el, target, delta)) return;
        pendingWheel.current = {top: scrollOffset(el), direction: Math.sign(delta)};
        // Pause before default scrolling, including when a resize is delivered
        // first. Do not retain a DOM anchor from before the new gesture.
        following.current = false;
        readingLatest.current = false;
        anchor.current = null;
        setAway(true);
      } else if (!(event instanceof PointerEvent)) return;
      viewportReading.current = null;
      positionRevision.current++;
      readerUntil.current = performance.now() + SCROLL_IDLE_MS;
      cancelAnimationFrame(readerFrame.current);
      // Start idle time after the browser can apply this input, even after a busy handler.
      readerFrame.current = requestAnimationFrame(() => {
        readerFrame.current = 0;
        readerUntil.current = performance.now() + SCROLL_IDLE_MS;
      });
      releaseLayout();
    };
    const focusChanged = () => {
      composerHadFocus.current = document.activeElement?.matches("[data-composer-text]") ?? false;
      if (document.activeElement !== document.body && !composerHadFocus.current) pendingWheel.current = null;
    };
    const viewportChanged = () => {
      const now = performance.now();
      if (virtual && composerHadFocus.current && !following.current && now > readerUntil.current) {
        // A focused composer can make the browser reset its sibling scroll
        // pane during keyboard layout. Keep the pre-resize reading offset.
        const prior = viewportReading.current;
        viewportReading.current = {top: prior && prior.until >= now ? prior.top : position.current.top, until: now + SCROLL_IDLE_MS};
      }
      if (layoutFrame.current) return;
      layoutFrame.current = requestAnimationFrame(() => {
        layoutFrame.current = 0;
        sync();
      });
    };
    focusChanged();
    document.addEventListener("focusin", focusChanged);
    document.addEventListener('pointerup', pointerEnd);
    document.addEventListener('pointercancel', pointerEnd);
    el.addEventListener('touchstart', touchStart, {passive: true});
    el.addEventListener('touchend', touchEnd, {passive: true});
    el.addEventListener('touchcancel', touchEnd, {passive: true});
    el.addEventListener('scrollend', scrollEnd);
    window.addEventListener("resize", viewportChanged);
    window.visualViewport?.addEventListener("resize", viewportChanged);
    const inputs = ["wheel", "touchmove", "pointerdown", "pointermove", "keydown"] as const;
    // A passive WebKit wheel may scroll before delivering its input intent.
    for (const input of inputs) el.addEventListener(input, readerInput, { passive: input !== "wheel" });
    sync();
    return () => {
      observer.disconnect();
      document.removeEventListener("focusin", focusChanged);
      document.removeEventListener('pointerup', pointerEnd);
      document.removeEventListener('pointercancel', pointerEnd);
      el.removeEventListener('touchstart', touchStart);
      el.removeEventListener('touchend', touchEnd);
      el.removeEventListener('touchcancel', touchEnd);
      el.removeEventListener('scrollend', scrollEnd);
      window.removeEventListener("resize", viewportChanged);
      window.visualViewport?.removeEventListener("resize", viewportChanged);
      releaseLayout();
      releaseReader();
      for (const input of inputs) el.removeEventListener(input, readerInput);
    };
  }, [sync, releaseLayout, releaseReader, remember, virtual]);
  // Draft and control renders can change the live viewport without changing
  // the transcript revision. History scrolling owns its position until the
  // browser delivers its scroll event; unrelated renders must not restore it.
  useLayoutEffect(() => { if (following.current) sync(); });
  useLayoutEffect(() => {
    if (following.current) return;
    sync();
    if (!following.current) setFresh(true);
  }, [revision, sync]);

  const capturePositionTicket = useCallback(() => positionRevision.current, []);
  // The page is about to replace DOM in this task. Snapshot any compositor
  // movement and retire the old input lease before the new layout can clamp
  // scrollTop. Subsequent user input still invalidates the returned ticket.
  const beginPageLayout = useCallback(() => {
    const el = scroller.current;
    releaseReader();
    releaseLayout();
    viewportReading.current = null;
    if (el) position.current = { top: scrollOffset(el), height: el.scrollHeight, viewport: el.clientHeight };
    return positionRevision.current;
  }, [releaseReader, releaseLayout]);
  /** A late page may restore only the position it captured. The guard runs
   * before moving anything or retiring reader ownership; newer input wins. */
  const acceptRestoredPosition = useCallback((ticket: number, restore: () => void) => {
    const el = scroller.current;
    if (!el || ticket !== positionRevision.current) return false;
    releaseReader();
    releaseLayout();
    viewportReading.current = null;
    restore();
    remember();
    position.current = { top: scrollOffset(el), height: el.scrollHeight, viewport: el.clientHeight };
    return true;
  }, [releaseLayout, releaseReader, remember]);
  const onScroll = () => {
    const el = scroller.current;
    if (!el || el.clientHeight === 0 || acceptReaderScroll()) return;
    if (pendingWheel.current || nativeReading.current || pointerHeld.current) return;
    // An inspected disclosure keeps geometry ownership until reader input
    // retires it. A delayed native/virtualizer write is layout, even when it
    // reaches the bottom after the ordinary resize lease has expired.
    if (anchor.current?.kind === 'disclosure' && anchor.current.node.isConnected) { sync(); return; }
    const focus = document.activeElement;
    const composerOwnsLayout = focus?.matches("[data-composer-text]")
      || (composerHadFocus.current && (focus === document.body || !document.hasFocus()));
    const resized = el.scrollHeight !== position.current.height || el.clientHeight !== position.current.viewport;
    // A virtual layout can compensate to the current bottom while a seek is
    // filling its destination. That write must not retire the seek's ticket.
    if (virtual && !resized && !following.current && !composerOwnsLayout && !layoutFrame.current
      && performance.now() >= layoutUntil.current && atBottom(el) && scrollOffset(el) > position.current.top) {
      releaseLayout();
      readPosition();
      return;
    }
    // Native caret restoration can outlive composer focus; BODY is not a reader action.
    if (following.current || composerOwnsLayout || layoutFrame.current || (virtual && performance.now() < layoutUntil.current) || resized) {
      sync();
      return;
    }
    if (Math.abs(scrollOffset(el) - position.current.top) >= 0.5) readPosition();
  };
  const captureDisclosure = (event: MouseEvent<HTMLDivElement>) => {
    if (!(event.target instanceof Element)) return;
    const button = event.target.closest('[data-slot="trace-collapsible-trigger"], [data-diff-expand], [data-chat-older-tools], [data-message-attachment-preview]');
    const el = scroller.current;
    if (!button || !el) return;
    const node = button.matches("[data-diff-expand]")
      ? button.closest("[data-chat-tool]")?.querySelector("[data-tool-toggle]") ?? button
      : button;
    positionRevision.current++;
    releaseReader();
    releaseLayout();
    anchor.current = { node, top: node.getBoundingClientRect().top - el.getBoundingClientRect().top, kind: 'disclosure' };
    // Inspecting a disclosure pins its geometry. It does not say the reader
    // left latest; only a real reader scroll or explicit history navigation does.
    following.current = false;
    setAway(!latestNow.current || el.scrollHeight > el.clientHeight);
    updateReturnControl(el);
  };
  const toBottom = () => {
    positionRevision.current++;
    releaseReader();
    releaseLayout();
    viewportReading.current = null;
    following.current = true; readingLatest.current = true; anchor.current = null;
    setAway(false); setShowReturn(false); setFresh(false); setReplyComplete(false); sync();
  };
  const markReplyComplete = useCallback(() => {
    const el = scroller.current;
    if (!readingLatest.current || (el && !atBottom(el))) setReplyComplete(true);
  }, []);
  return { scroller, column, following, readingLatest, onScroll, captureDisclosure, toBottom,
    capturePositionTicket, beginPageLayout, acceptRestoredPosition, away, showReturn, fresh, replyComplete, markReplyComplete };
}
