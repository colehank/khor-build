import type { HistoryPage } from '@/gen/bindings/HistoryPage';
import { historySource } from './history-source';
import { historyPageCache } from './history-page-cache';
import { EMPTY_HISTORY_WINDOW, receiveHistoryPage, type HistoryDirection, type HistoryWindow } from './history-window';
export type HistoryReaderState = {
  window: HistoryWindow;
  loaded: boolean;
  busy: boolean;
  loading?: HistoryDirection;
  warming?: 'older' | 'newer';
  pageLatencyMs?: number;
  error: unknown;
  reset: boolean;
};
type Source = ReturnType<typeof historySource>;
type Clock = {
  schedule: (run: () => void, delay: number) => number;
  cancel: (timer: number) => void;
};
/** A reader has one page operation at a time. Following pauses while reading
 * away from the tail; explicit navigation never races an automatic page merge. */
export function historyReader(source: Source, changed: (state: HistoryReaderState) => void, canFollow: (state:HistoryReaderState) => boolean, clock: Clock, watch = true) {
  let state: HistoryReaderState = { window: EMPTY_HISTORY_WINDOW, loaded: false, busy: false, error: null, reset: false };
  let closed = false;
  let paused = false;
  let pending: AbortController | null = null;
  let timer: number | null = null;
  let failures = 0;
  let catchingUp = false;
  let wakePending = false;
  let failed: {direction:HistoryDirection;before?:string|null;positioned:boolean;beforeCommit?:()=>boolean;context:boolean}|null=null;
  let initialBefore: string | null = null;
  // Retain the last contiguous live window while the reader moves through history.
  let liveWindow: HistoryWindow | null = null;
  // Two wire pages stay outside the rendered window. Prefetch never evicts a
  // paragraph or changes the source cursor until a reader requests that page.
  const adjacent = new Map<string, HistoryPage>();
  const visited = historyPageCache();
  const attempted = new Set<string>();
  let warming: {key:string; controller:AbortController; result:Promise<HistoryPage|null>} | null = null;
  const pageKey = (direction:HistoryDirection, cursor:string|null) => `${direction}:${cursor}`;
  const latency = (started:number) => {
    const elapsed = performance.now() - started;
    state = {...state, pageLatencyMs: state.pageLatencyMs === undefined ? elapsed : state.pageLatencyMs * .75 + elapsed * .25};
  };
  const stopWarming = (clear = false) => {
    warming?.controller.abort();
    warming = null;
    state = {...state, warming:undefined};
    if (clear) { adjacent.clear(); attempted.clear(); }
  };
  const publish = () => {
    if (!closed) changed(state);
  };
  const schedule = () => {
    if (timer !== null)
      clock.cancel(timer);
    if (!closed && !paused && (!state.loaded || watch))
      timer = clock.schedule(() => {
        timer = null;
        if (!pending && !warming && canFollow(state) && (!state.loaded || (watch && (state.window.latest || catchingUp))))
          void load(state.loaded ? 'newer' : 'tail');
        else
          schedule();
      }, Math.min(5000, 700 * 2 ** Math.min(failures, 3)));
  };
  async function load(direction: HistoryDirection, before?: string | null, positioned = false, beforeCommit?: () => boolean, context = false) {
    if (closed || paused)
      return;
    if (pending && direction !== 'tail')
      return;
    const cursor = direction === 'tail' ? before === undefined ? initialBefore : before : direction === 'older' ? state.window.older : state.window.newer;
    if (direction !== 'tail' && cursor === null)
      return;
    if (direction !== 'newer') catchingUp = false;
    const key = pageKey(direction, cursor);
    const prepared = warming?.key === key ? warming : null;
    const cacheable = direction !== 'newer' || !state.window.latest;
    const cached = cacheable ? adjacent.get(key) ?? (cursor !== null ? visited.get(key) ?? (direction === 'tail' ? visited.get(pageKey('older',cursor)) : undefined) : undefined) : undefined;
    if (direction === 'tail') stopWarming(true);
    else if (warming && !prepared) stopWarming();
    pending?.abort();
    const controller = new AbortController();
    pending = controller;
    wakePending = false;
    state = { ...state, busy: true, loading:direction, error: null };
    publish();
    try {
      const cancelPrepared = () => prepared?.controller.abort();
      controller.signal.addEventListener('abort', cancelPrepared, {once:true});
      let page: HistoryPage | null;
      try {
        const started = performance.now();
        page = cached ?? await (prepared?.result ?? source.page(cursor, direction === 'newer', controller.signal));
        if (!cached && !prepared && !closed && pending === controller) latency(started);
      } finally { controller.signal.removeEventListener('abort', cancelPrepared); }
      if (closed || pending !== controller || !page)
        return;
      receiveHistoryPage(EMPTY_HISTORY_WINDOW,page,'tail');
      // Cache immutable backward reads even when the reader changed direction
      // during IO. Live tail/follow reads always ask the owner for fresh data.
      if (page.reset) visited.clear();
      else if (direction !== 'newer') {
        if (cursor !== null) visited.set(key,page);
        visited.set(pageKey('tail',page.newer),page);
      }
      // Explicit navigation prepares the target's following context before
      // replacing the old viewport. Ordinary paging and live polling stay
      // independent; no old visible messages disappear while this is in IO.
      let followingPage: HistoryPage | null = null;
      if (context && !page.reset) {
        followingPage = visited.get(pageKey('newer',page.newer))
          ?? await source.page(page.newer,true,controller.signal);
        if (closed || pending !== controller || !followingPage) return;
      }
      const reset=page.reset||!!followingPage?.reset;
      if(reset)visited.clear();
      if (beforeCommit && !beforeCommit()) return;
      failures = 0;
      failed=null;
      initialBefore = null;
      catchingUp = !beforeCommit && direction === 'newer' && page.has_more;
      let nextWindow = receiveHistoryPage(state.window, page, direction,cursor);
      if (followingPage) nextWindow=receiveHistoryPage(nextWindow,followingPage,'newer',page.newer);
      // The serialized older request proves adjacency. Remember the inverse
      // edge so reversing back into an evicted page does not fetch it again.
      if (direction === 'older' && state.window.pages[0] && !reset)
        visited.set(pageKey('newer',page.newer),{...state.window.pages[0],has_more:true});
      state = { ...state, window: positioned && !reset && !followingPage ? { ...nextWindow, latest: false } : nextWindow, loaded: true,
        reset, error: null };
      if (reset) liveWindow = null;
      if (reset) stopWarming(true);
      if (state.window.latest) liveWindow = state.window;
    }
    catch (error) {
      if (closed || pending !== controller || controller.signal.aborted)
        return;
      failures += 1;
      failed={direction,before,positioned,beforeCommit,context};
      state = { ...state, error };
    }
    finally {
      if (!closed && pending === controller) {
        pending = null;
        state = { ...state, busy: false, loading:undefined };
        publish();
        if (wakePending && state.loaded && !state.error && watch && canFollow(state) && (state.window.latest || catchingUp))
          void load('newer');
        else schedule();
      }
    }
  }
  return {
    start: (before?: string) => {
      initialBefore = before ?? null;
      if (canFollow(state)) return load('tail', before);
      schedule();
    },
    at: (before: string, beforeCommit?: () => boolean) => load('tail', before, true, beforeCommit),
    around: (before: string, beforeCommit?: () => boolean) => load('tail', before, true, beforeCommit,true),
    seek: source.seek,
    retry: () => failed ? load(failed.direction,failed.before,failed.positioned,failed.beforeCommit,failed.context) : load('tail'),
    older: (beforeCommit?: () => boolean) => paused || pending || state.window.older === null ? null : load('older', undefined, false, beforeCommit),
    newer: (beforeCommit?: () => boolean) => paused || pending || state.window.newer === null ? null : load('newer', undefined, false, beforeCommit),
    prefetch(direction:'older'|'newer') {
      const cursor = direction === 'older' ? state.window.older : state.window.latest ? null : state.window.newer;
      if (closed || paused || pending || !state.loaded || state.error || cursor === null) return;
      const key = pageKey(direction, cursor);
      if (adjacent.has(key) || attempted.has(key)) return;
      stopWarming();
      attempted.add(key);
      while (attempted.size > 2) attempted.delete(attempted.values().next().value!);
      const controller = new AbortController(), started = performance.now();
      const cached = visited.get(key);
      const result = cached ? Promise.resolve(cached) : source.page(cursor, direction === 'newer', controller.signal);
      const request = {key, controller, result};
      warming = request;
      state = {...state, warming:direction};
      publish();
      void result.then(page => {
        if (closed || warming !== request || controller.signal.aborted || !page) return;
        latency(started);
        if (page.reset) return;
        receiveHistoryPage(EMPTY_HISTORY_WINDOW, page, 'tail');
        if (direction === 'older') visited.set(key,page);
        adjacent.set(key, page);
        while (adjacent.size > 2) adjacent.delete(adjacent.keys().next().value!);
      }).catch(() => { /* A speculative failure is retried by an ordinary reader request. */ }).finally(() => {
        if (closed || warming !== request) return;
        warming = null;
        state = {...state, warming:undefined};
        publish();
      });
    },
    latest(preferCached = false) {
      if (!preferCached || !liveWindow) return load('tail', null);
      pending?.abort();
      stopWarming(true);
      pending = null;
      failed = null;
      catchingUp = false;
      state = { ...state, window: liveWindow, busy: false, loading:undefined, error: null, reset: false };
      publish();
      schedule();
    },
    record: source.record,
    wake() {
      wakePending = true;
      if (!pending && state.loaded && watch && canFollow(state) && (state.window.latest || catchingUp))
        void load('newer');
    },
    pause() {
      paused = true;
      pending?.abort();
      stopWarming(true);
      pending = null;
      state = { ...state, busy: false, loading:undefined };
      publish();
      schedule();
    },
    resume() {
      paused = false;
      if (!pending && canFollow(state) && (!state.loaded || (watch && (state.window.latest || catchingUp))))
        void load(state.loaded ? 'newer' : 'tail');
    },
    async dispose() {
      closed = true;
      visited.clear();
      pending?.abort();
      stopWarming(true);
      if (timer !== null)
        clock.cancel(timer);
      return source.dispose();
    },
  };
}
