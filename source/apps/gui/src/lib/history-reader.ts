import type { HistoryPage } from '@/gen/bindings/HistoryPage';
import { historySource } from './history-source';
import { EMPTY_HISTORY_WINDOW, receiveHistoryPage, type HistoryDirection, type HistoryWindow } from './history-window';
export type HistoryReaderState = {
  window: HistoryWindow;
  loaded: boolean;
  busy: boolean;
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
  let pending: AbortController | null = null;
  let timer: number | null = null;
  let failures = 0;
  let catchingUp = false;
  let wakePending = false;
  let failed: {direction:HistoryDirection;before?:string|null;positioned:boolean;beforeCommit?:()=>boolean}|null=null;
  let initialBefore: string | null = null;
  // Retain the last contiguous live window while the reader moves through history.
  let liveWindow: HistoryWindow | null = null;
  const publish = () => {
    if (!closed) changed(state);
  };
  const schedule = () => {
    if (timer !== null)
      clock.cancel(timer);
    if (!closed && (!state.loaded || watch))
      timer = clock.schedule(() => {
        timer = null;
        if (!pending && canFollow(state) && (!state.loaded || (watch && (state.window.latest || catchingUp))))
          void load(state.loaded ? 'newer' : 'tail');
        else
          schedule();
      }, Math.min(5000, 700 * 2 ** Math.min(failures, 3)));
  };
  async function load(direction: HistoryDirection, before?: string | null, positioned = false, beforeCommit?: () => boolean) {
    if (closed)
      return;
    if (pending && direction !== 'tail')
      return;
    const cursor = direction === 'tail' ? before === undefined ? initialBefore : before : direction === 'older' ? state.window.older : state.window.newer;
    if (direction !== 'tail' && cursor === null)
      return;
    if (direction !== 'newer') catchingUp = false;
    pending?.abort();
    const controller = new AbortController();
    pending = controller;
    wakePending = false;
    state = { ...state, busy: true, error: null };
    publish();
    try {
      const page: HistoryPage | null = await source.page(cursor, direction === 'newer', controller.signal);
      if (closed || pending !== controller || !page)
        return;
      if (beforeCommit && !beforeCommit()) return;
      failures = 0;
      failed=null;
      initialBefore = null;
      catchingUp = !beforeCommit && direction === 'newer' && page.has_more;
      const nextWindow = receiveHistoryPage(state.window, page, direction,cursor);
      state = { ...state, window: positioned && !page.reset ? { ...nextWindow, latest: false } : nextWindow, loaded: true,
        reset: page.reset, error: null };
      if (page.reset) liveWindow = null;
      if (state.window.latest) liveWindow = state.window;
    }
    catch (error) {
      if (closed || pending !== controller || controller.signal.aborted)
        return;
      failures += 1;
      failed={direction,before,positioned,beforeCommit};
      state = { ...state, error };
    }
    finally {
      if (!closed && pending === controller) {
        pending = null;
        state = { ...state, busy: false };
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
    seek: source.seek,
    retry: () => failed ? load(failed.direction,failed.before,failed.positioned,failed.beforeCommit) : load('tail'),
    older: (beforeCommit?: () => boolean) => pending || state.window.older === null ? null : load('older', undefined, false, beforeCommit),
    newer: (beforeCommit?: () => boolean) => pending || state.window.newer === null ? null : load('newer', undefined, false, beforeCommit),
    latest(preferCached = false) {
      if (!preferCached || !liveWindow) return load('tail', null);
      pending?.abort();
      pending = null;
      failed = null;
      catchingUp = false;
      state = { ...state, window: liveWindow, busy: false, error: null, reset: false };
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
      pending?.abort();
      pending = null;
      state = { ...state, busy: false };
      publish();
      schedule();
    },
    resume() {
      if (!pending && canFollow(state) && (!state.loaded || (watch && (state.window.latest || catchingUp))))
        void load(state.loaded ? 'newer' : 'tail');
    },
    async dispose() {
      closed = true;
      pending?.abort();
      if (timer !== null)
        clock.cancel(timer);
      return source.dispose();
    },
  };
}
