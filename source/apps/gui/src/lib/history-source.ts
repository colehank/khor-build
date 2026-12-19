import {measureRead,readPerformance,readPerformanceRequest} from './read-performance';
import type {HistoryActivity} from '@/gen/bindings/HistoryActivity';
import type {ActivityQuery} from '@/gen/bindings/ActivityQuery';
import type { HistoryTurns } from '@/gen/bindings/HistoryTurns';
import type { HistoryPage } from '@/gen/bindings/HistoryPage';
import type { HistoryRecordChunk } from '@/gen/bindings/HistoryRecordChunk';
import type { HistoryProjection } from '@/gen/bindings/HistoryProjection';
type Transport = {
  activity?:(id:string,key:string,cursor:string,query:ActivityQuery)=>Promise<HistoryActivity>;
  begin: () => Promise<string>;
  cancel: (key: string) => Promise<unknown>;
  seek?: (id: string, key: string, cursor: string, fraction: number) => Promise<string>;
  turns?: (id: string, key: string, cursor: string | null, before: string | null) => Promise<HistoryTurns>;
  page: (id: string, key: string, cursor: string | null, newer: boolean) => Promise<HistoryPage>;
  record: (id: string, key: string, cursor: string, from: number) => Promise<HistoryRecordChunk>;
  project?: (id: string, key: string, cursor: string, start: number, end: number, scaffold: string | null) => Promise<HistoryProjection>;
};
/** One mounted history reader owns every lease it starts, including a begin
 * that answers after unmount. The transport handshake precedes all file IO. */
export function historySource(id: string, transport: Transport) {
  let closed = false;
  const retired = new AbortController();
  const active = new Map<string, () => Promise<void>>();
  const jobs = new Set<Promise<unknown>>();
  const cancelling = new Map<string, Promise<void>>();
  let cleanupCount = 0;
  let lastCleanupError: string | null = null;
  const cancel = (key: string): Promise<void> => {
    const existing = cancelling.get(key);
    if (existing)
      return existing;
    const job = Promise.resolve().then(() => transport.cancel(key)).then(() => { }, error => {
      cleanupCount += 1;
      lastCleanupError = String(error).slice(0, 512);
    }).finally(() => { cancelling.delete(key); });
    cancelling.set(key, job);
    return job;
  };
  function execute<T>(work: (key: string) => Promise<T>, signal?: AbortSignal, releaseOnSuccess = false): Promise<T | null> {
    const run = async (): Promise<T | null> => {
      if (closed || signal?.aborted)
        return null;
      const request=readPerformanceRequest(),began=performance.now();
      readPerformance('lease.begin',{},request);
      const key = await transport.begin();
      readPerformance('lease.ready',{duration:performance.now()-began},request);
      if (closed || signal?.aborted) {
        await cancel(key);
        return null;
      }
      let releasing: Promise<void> | null = null;
      const release = () => releasing ??= cancel(key);
      active.set(key, release);
      const abort = () => { void release(); };
      signal?.addEventListener('abort', abort, { once: true });
      let answer: T | undefined;
      let failed = false;
      let failure: unknown;
      try {
        const finished=measureRead('page.transport');
        try{answer = await work(key);finished();}
        catch(error){finished(signal?.aborted?'cancelled':'failed');throw error;}
      }
      catch (error) {
        // A failed transport may never have claimed the acknowledged lease.
        await release();
        failed = true;
        failure = error;
      }
      finally {
        // Pure scaffold projection claims the near-side worker only. Its
        // unused home admission must be released even after a successful reply.
        if (releaseOnSuccess) await release();
        signal?.removeEventListener('abort', abort);
        active.delete(key);
      }
      // Cleanup can itself await an ACK. Retirement during that await must
      // reject the answer just as retirement during IO does.
      if (closed || signal?.aborted) return null;
      if (failed) throw failure;
      return answer as T;
    };
    const job = run();
    jobs.add(job);
    job.then(() => jobs.delete(job), () => jobs.delete(job));
    return job;
  }
  function waitForIndex(delay:number, signal?:AbortSignal) {
    return new Promise<void>(resolve => {
      if (closed || signal?.aborted) { resolve(); return; }
      const finish = () => {
        clearTimeout(timer);
        signal?.removeEventListener('abort',finish);
        retired.signal.removeEventListener('abort',finish);
        resolve();
      };
      const timer = setTimeout(finish,delay);
      signal?.addEventListener('abort',finish,{once:true});
      retired.signal.addEventListener('abort',finish,{once:true});
    });
  }
  async function indexedRead<T>(read: (key: string) => Promise<T>, building: (result: T) => boolean,
    signal?: AbortSignal): Promise<T | null> {
    let delay = 70;
    while (!closed && !signal?.aborted) {
      const result = await execute(read, signal);
      if (!result || !building(result)) return result;
      // The owner consumed this lease. Each poll gets a fresh lease and is cancellable.
      await waitForIndex(delay, signal);
      delay = Math.min(delay * 2, 500);
    }
    return null;
  }
  return {
    page: (cursor: string | null, newer = false, signal?: AbortSignal) =>
      indexedRead(key => transport.page(id, key, cursor, newer), result => !!result.indexing, signal),
    turns: (cursor: string | null, before: string | null, signal?: AbortSignal): Promise<HistoryTurns | null> => {
      const read = transport.turns;
      if (!read) return Promise.resolve(closed || signal?.aborted ? null : { state: 'unsupported', turns: [], older: null, snapshot: null });
      let snapshot = cursor;
      return indexedRead(key => read(id, key, snapshot, before), result => {
        snapshot = result.snapshot ?? snapshot;
        return result.state === 'building';
      }, signal);
    },
    activity:(cursor:string,query:ActivityQuery,signal?:AbortSignal):Promise<HistoryActivity|null>=>{
      const read=transport.activity;if(!read)return Promise.resolve(null);
      return indexedRead(key=>read(id,key,cursor,query),result=>result.read.state==='building',signal);
    },
    seek: (cursor: string, fraction: number, signal?: AbortSignal) => execute(key => {
      if (!transport.seek) throw new Error('history seek transport unavailable');
      return transport.seek(id, key, cursor, fraction);
    }, signal),
    record: (cursor: string, from: number, signal?: AbortSignal) => execute(key => transport.record(id, key, cursor, from), signal),
    project: (cursor: string, start: number, end: number, scaffold: string | null, signal?: AbortSignal) => execute(key => {
      if (!transport.project) throw new Error('history projection transport unavailable');
      return transport.project(id, key, cursor, start, end, scaffold);
    }, signal, true),
    async dispose() {
      closed = true;
      retired.abort();
      for (const release of active.values())
        void release();
      await Promise.allSettled([...jobs]);
      await Promise.all([...cancelling.values()]);
      return { failures: cleanupCount, lastError: lastCleanupError };
    },
  };
}
