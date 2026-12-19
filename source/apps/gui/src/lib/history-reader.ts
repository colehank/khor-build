import {measureRead,readPerformance} from './read-performance';
import type { HistoryPage } from '@/gen/bindings/HistoryPage';
import { readHistoryWithRetry,retryableHistoryRead,historyReadAuthorityChanged } from './history-read-retry';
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
  errorDirection?: HistoryDirection;
  authorityChanged?:boolean;
  reset: boolean;
};
type Source = ReturnType<typeof historySource>&{cacheKey?:string};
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
  let authorityRetired=false;
  let pending: AbortController | null = null;
  let quietPending: AbortController | null = null;
  let timer: number | null = null;
  let failures = 0;
  let catchingUp = false;
  let wakePending = false;
  let failed: {direction:HistoryDirection;before?:string|null;positioned:boolean;beforeCommit?:()=>boolean;context:boolean;error:unknown}|null=null;
  let initialBefore: string | null = null;
  // Retain the last contiguous live window while the reader moves through history.
  let liveWindow: HistoryWindow | null = null;
  // Two wire pages stay outside the rendered window. Prefetch never evicts a
  // paragraph or changes the source cursor until a reader requests that page.
  const adjacent = new Map<string, HistoryPage>();
  const visited = historyPageCache(source.cacheKey);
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
  const recoverable = () => failed !== null && failed.direction !== 'tail' && retryableHistoryRead(failed.error);
  const automaticAllowed = () => state.error == null || retryableHistoryRead(state.error);
  const invalidate=(error:unknown)=>{
    if(closed||authorityRetired)return;
    authorityRetired=true;paused=true;pending?.abort();pending=null;quietPending=null;
    stopWarming(true);visited.clear();liveWindow=null;failed=null;catchingUp=false;
    if(timer!==null){clock.cancel(timer);timer=null;}
    state={...state,window:EMPTY_HISTORY_WINDOW,loaded:false,busy:false,loading:undefined,
      error,authorityChanged:true,reset:true};
    void source.dispose();publish();
  };
  const schedule = () => {
    if (timer !== null) {
      clock.cancel(timer);
      timer = null;
    }
    if (!closed && !paused && automaticAllowed() && (!state.loaded || watch || recoverable()))
      timer = clock.schedule(() => {
        timer = null;
        // A missing historical side is already demanded. Its bounded retry
        // must not depend on permission to follow the conversation's tail.
        if (!pending && !warming && recoverable() && failed)
          void load(failed.direction,failed.before,failed.positioned,failed.beforeCommit,failed.context,false,true);
        else if (!pending && !warming && automaticAllowed() && canFollow(state) && (!state.loaded || (watch && (state.window.latest || catchingUp))))
          void load(state.loaded ? 'newer' : 'tail',undefined,false,undefined,false,true);
        else
          schedule();
      }, Math.min(5000, 700 * 2 ** Math.min(failures, 3)));
  };
  async function load(direction: HistoryDirection, before?: string | null, positioned = false, beforeCommit?: () => boolean, context = false, automatic = false, recovery = false) {
    if (closed || paused)
      return;
    if (pending && direction !== 'tail')
      return;
    const cursor = direction === 'tail' ? before === undefined ? initialBefore : before : direction === 'older' ? state.window.older : state.window.newer;
    if (direction !== 'tail' && cursor === null)
      return;
    if(!recovery&&!automatic)failed=null;
    if (direction !== 'newer') catchingUp = false;
    const key = pageKey(direction, cursor);
    const prepared = warming?.key === key ? warming : null;
    const cacheable = direction !== 'newer' || !state.window.latest;
    const cached = state.loaded && cacheable ? adjacent.get(key) ?? (cursor !== null ? visited.get(key) ?? (direction === 'tail' ? visited.get(pageKey('older',cursor)) : undefined) : undefined) : undefined;
    if (direction === 'tail') stopWarming(true);
    else if (warming && !prepared) stopWarming();
    pending?.abort();
    const controller = new AbortController();
    pending = controller;
    wakePending = false;
    // An unchanged live poll must not rerender the whole reading surface twice.
    // Explicit paging/retry and recovery still expose their pending state.
    const quiet = automatic && direction === 'newer' && state.loaded && state.window.latest
      && !catchingUp && !beforeCommit && !context && !positioned && !state.error && !state.reset;
    quietPending = quiet ? controller : null;
    if (!quiet) {
      state = { ...state, busy: true, loading:direction, error: recovery?failed?.error??state.error:null, errorDirection:recovery?direction:undefined };
      publish();
    }
    const published = state;
    try {
      const cancelPrepared = () => prepared?.controller.abort();
      controller.signal.addEventListener('abort', cancelPrepared, {once:true});
      let page: HistoryPage | null;
      try {
        const started = performance.now();
        let speculative = prepared?.result;
        page = cached ?? await readHistoryWithRetry(() => {
          const request = speculative;
          speculative = undefined;
          return request ?? source.page(cursor, direction === 'newer', controller.signal);
        },controller.signal);
        if (!cached && !prepared && !closed && pending === controller
          && (!quiet || page && (page.entries.length || page.references.length || page.reset))) latency(started);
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
          ?? await readHistoryWithRetry(()=>source.page(page.newer,true,controller.signal),controller.signal);
        if (closed || pending !== controller || !followingPage) return;
      }
      const reset=page.reset||!!followingPage?.reset;
      if(reset)visited.clear();
      if (beforeCommit && !beforeCommit()) {
        failed=null;failures=0;
        state={...state,error:null,errorDirection:undefined};
        return;
      }
      failures = 0;
      failed=null;
      initialBefore = null;
      catchingUp = !beforeCommit && direction === 'newer' && page.has_more;
      const merged=measureRead('page.merge',{bytes:page.encoded_bytes,count:page.entries.length});
      let nextWindow = receiveHistoryPage(state.window, page, direction,cursor);
      if (followingPage) nextWindow=receiveHistoryPage(nextWindow,followingPage,'newer',page.newer);
      merged();
      if(reset)readPerformance('history.reset');
      // The serialized older request proves adjacency. Remember the inverse
      // edge so reversing back into an evicted page does not fetch it again.
      if (direction === 'older' && state.window.pages[0] && !reset)
        visited.set(pageKey('newer',page.newer),{...state.window.pages[0],has_more:true});
      const window = positioned && !reset && !followingPage ? { ...nextWindow, latest: false } : nextWindow;
      if (window !== state.window || !state.loaded || reset !== state.reset || state.error !== null || state.errorDirection !== undefined)
        state = { ...state, window, loaded: true, reset, error: null, errorDirection:undefined };
      if (reset) liveWindow = null;
      if (reset) stopWarming(true);
      if (state.window.latest) liveWindow = state.window;
    }
    catch (error) {
      if (closed || pending !== controller || controller.signal.aborted)
        return;
      if(historyReadAuthorityChanged(error)){invalidate(error);return;}
      failures += 1;
      if(!retryableHistoryRead(error))visited.clear();
      failed={direction,before,positioned,beforeCommit,context,error};
      state = { ...state, error, errorDirection:direction };
    }
    finally {
      if (!closed && pending === controller) {
        pending = null;
        quietPending = null;
        if (state.busy || state.loading !== undefined) state = { ...state, busy: false, loading:undefined };
        if (state !== published) publish();
        if (wakePending && state.loaded && !state.error && watch && canFollow(state) && (state.window.latest || catchingUp))
          void load('newer',undefined,false,undefined,false,true);
        else schedule();
      }
    }
  }
  const blockedByRead = () => {
    if (!pending) return false;
    // A real paging gesture blocked by a quiet poll needs a completion publish
    // so use-history-prefetch can retry its still-armed demand after that IO.
    if (quietPending === pending && !state.busy) {
      state = {...state,busy:true,loading:'newer'};
      publish();
    }
    return true;
  };
  return {
    invalidate,
    start: (before?: string) => {
      initialBefore = before ?? null;
      if (canFollow(state)) return load('tail', before);
      schedule();
    },
    at: (before: string, beforeCommit?: () => boolean) => load('tail', before, true, beforeCommit),
    around: (before: string, beforeCommit?: () => boolean) => load('tail', before, true, beforeCommit,true),
    seek: source.seek,
    retry: () => failed ? load(failed.direction,failed.before,failed.positioned,failed.beforeCommit,failed.context) : load('tail'),
    older: (beforeCommit?: () => boolean) => paused || state.window.older === null || blockedByRead() ? null : load('older', undefined, false, beforeCommit),
    newer: (beforeCommit?: () => boolean) => paused || state.window.newer === null || blockedByRead() ? null : load('newer', undefined, false, beforeCommit),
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
      if(authorityRetired)return;
      if (!preferCached || !liveWindow) return load('tail', null);
      pending?.abort();
      stopWarming(true);
      pending = null;
      quietPending = null;
      failed = null;
      catchingUp = false;
      state = { ...state, window: liveWindow, busy: false, loading:undefined, error: null, reset: false };
      publish();
      schedule();
    },
    record: source.record,
    wake() {
      wakePending = true;
      if(recoverable()){if(!pending&&timer===null)schedule();return;}
      if(!automaticAllowed())return;
      if (!pending && state.loaded && watch && canFollow(state) && (state.window.latest || catchingUp))
        void load('newer',undefined,false,undefined,false,true);
    },
    pause() {
      paused = true;
      pending?.abort();
      stopWarming(true);
      pending = null;
      quietPending = null;
      state = { ...state, busy: false, loading:undefined };
      publish();
      schedule();
    },
    resume() {
      if(authorityRetired)return;
      paused = false;
      if(recoverable()){if(!pending&&timer===null)schedule();return;}
      if (!pending && automaticAllowed() && canFollow(state) && (!state.loaded || (watch && (state.window.latest || catchingUp))))
        void load(state.loaded ? 'newer' : 'tail',undefined,false,undefined,false,true);
    },
    async dispose() {
      closed = true;
      visited.release();
      pending?.abort();
      quietPending = null;
      stopWarming(true);
      if (timer !== null)
        clock.cancel(timer);
      return source.dispose();
    },
  };
}
