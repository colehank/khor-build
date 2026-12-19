import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { inspectBackendReadFailure, faceHere, fetchDevices, fetchSessions, syncNow, type BackendReadFailure, type DeviceRow, type SessionRow } from "@/api";
import { syncSessionDrafts } from "@/hooks/use-session-draft";
import { HIDDEN_MS } from "@/hooks/use-hidden";
import { pollQueue } from "@/lib/poll-queue";
import { readPerformance, readPerformanceRequest } from "@/lib/read-performance";

const POLL_MS = 2000;
/**
 * The beat for a reading **this screen is not drawing the changes of**.
 *
 * ⚠️ **Three calls on one beat was the app's whole heartbeat until
 * 2026-09-11, and it is why the window felt heavy** (用户:「整体 app
 * 很卡顿,不如网页版的流畅」). Measured through the web face, which
 * runs the same `khor_gui_core` entry points the tauri commands do:
 *
 * ```
 * sessions      175–250 ms
 * devices       103–115 ms
 * ```
 *
 * — about 330 ms of work every 2 s, and `top` agreed: **khor-gui 12–15 %
 * of a core while nobody touched it, WebContent 1–3 %**. So the cost was
 * never the rendering; it was three answers being fetched at the pace of
 * the fastest-changing one.
 *
 * **What splits them is not importance, it is what the screen draws.**
 * Away from the machines landing, `devices` feeds a face in the corner
 * and a name in the search words — neither of which moves — while the
 * vitals that do move are not on the glass at all.
 *
 * **It does not stop a landing from being wrong about itself**: a screen
 * that starts drawing a device's vitals without saying so gets them at
 * this pace and looks frozen. The seam is the landing, so a new reader
 * of a fast-moving field belongs on the fast beat or on its own.
 */
const UNWATCHED_MS = 10_000;
/** How long a pull waits for its sync round before it reads the rows
    anyway (`refresh`). */
const SYNC_WAIT_MS = 6_000;
/** How often a face on screen says so again: a third of the resident's
    patience (`ipc::FACE_BEAT` × 3), so one lost beat never drops the
    pump to its quiet pace. */
const FACE_BEAT_MS = 10_000;

type ReadSample = { request: number; start: number; done: boolean };
function beginReadSample(visible: boolean): ReadSample | null {
  const request = visible ? readPerformanceRequest() : 0;
  if (!request) return null;
  const sample = {request, start: performance.now(), done: false};
  readPerformance('sessions.read', {}, request);
  return sample;
}
function endReadSample(sample: ReadSample | null, result: 'ready' | 'failed' | 'cancelled', count?: number) {
  if (!sample || sample.done) return;
  sample.done = true;
  readPerformance(result === 'ready' ? 'sessions.commit' : 'sessions.read',
    {duration: performance.now() - sample.start, result, ...(count === undefined ? {} : {count})}, sample.request);
}

type ReadingsOptions = {
  arrangeBy: string;
  hidden: boolean;
  woken: number;
  locked: boolean;
  watchDevices: boolean;
  onSessions: (rows: SessionRow[]) => void;
};

/** Own transport reads independently of navigation and page mounting. */
export function useShellReadings({ arrangeBy, hidden, woken, locked, watchDevices, onSessions }: ReadingsOptions) {
  const [rawRows, setRows] = useState<SessionRow[]>([]);
  const [devices, setDevices] = useState<DeviceRow[]>([]);
  const [rowsRead, setRowsRead] = useState(false);
  const [devicesRead, setDevicesRead] = useState(false);
  const [sessionReadError, setSessionReadError] = useState<BackendReadFailure | null>(null);
  const [readingEpoch, setReadingEpoch] = useState(0);
  const sessionRequest = useRef(0);
  const sessionApplied = useRef(0);
  const sessionKnown = useRef(false);
  const sessionFailures = useRef(0);
  const lastFailure = useRef<string | null>(null);
  const deviceRequest = useRef(0);
  const deviceApplied = useRef(0);
  const announcer = useRef(onSessions);
  useLayoutEffect(() => { announcer.current = onSessions; }, [onSessions]);
  const lifetime = useRef(0);
  const committedPolicy = useRef({ arrangeBy, locked, active: false });
  const deviceLifetime = useRef(0);
  const samplingVisible = useRef(!hidden);
  useLayoutEffect(() => { samplingVisible.current = !hidden; return () => { samplingVisible.current = false; }; }, [hidden]);
  const pendingPaint = useRef<{sample: ReadSample; count: number; owner: number} | null>(null);
  const paintFrame = useRef<number | null>(null);
  const cancelPaint = useCallback(() => {
    if (paintFrame.current !== null) window.cancelAnimationFrame(paintFrame.current);
    paintFrame.current = null;
    endReadSample(pendingPaint.current?.sample ?? null, 'cancelled');
    pendingPaint.current = null;
  }, []);
  const queuePaint = useCallback((sample: ReadSample | null, count: number, owner: number) => {
    cancelPaint();
    if (sample && samplingVisible.current) pendingPaint.current = {sample, count, owner};
    else endReadSample(sample, 'cancelled');
  }, [cancelPaint]);
  useLayoutEffect(() => { deviceLifetime.current++; return () => { deviceLifetime.current++; }; }, [locked, readingEpoch]);
  const waits = useRef(new Set<() => void>());
  useLayoutEffect(() => {
    lifetime.current++;
    committedPolicy.current = { arrangeBy, locked, active: true };
    return () => {
      committedPolicy.current.active = false;
      cancelPaint();
      lifetime.current++;
      for (const release of waits.current) release();
      waits.current.clear();
    };
  }, [arrangeBy, locked, readingEpoch, cancelPaint]);
  const pollSessions = useMemo(pollQueue, [arrangeBy]);
  const pollDevices = useMemo(pollQueue, []);
  const authorityPending = useRef(false);
  const invalidateAuthority = useCallback(() => {
    if (authorityPending.current) return false;
    authorityPending.current = true;
    cancelPaint();
    lifetime.current++; deviceLifetime.current++;
    sessionKnown.current = false; sessionFailures.current = 0;
    setRows([]); setDevices([]); setRowsRead(false); setDevicesRead(false); setSessionReadError(null);
    delete (window as Window & { __sessionReadError?: string }).__sessionReadError;
    setReadingEpoch(value => value + 1);
    return true;
  }, [cancelPaint]);
  useEffect(() => {
    const changed = () => { invalidateAuthority(); };
    window.addEventListener('khor:read-authority-changed', changed);
    return () => window.removeEventListener('khor:read-authority-changed', changed);
  }, [invalidateAuthority]);
  useEffect(() => {
    // This is after React committed the new shell rows. History owners may
    // now resolve using the new row's locator, never a prior binding.
    if (authorityPending.current && rowsRead && sessionReadError === null) {
      authorityPending.current = false;
      window.dispatchEvent(new Event('khor:read-authority-refreshed'));
    }
  }, [rawRows, rowsRead, sessionReadError]);
  // Read sampling observes the existing row commit. It owns no React state
  // and schedules a frame only while opt-in collection has a pending sample.
  useEffect(() => {
    const pending = pendingPaint.current;
    if (!pending || !rowsRead || locked || hidden) return;
    const frame = window.requestAnimationFrame(() => {
      if (pendingPaint.current !== pending) return;
      paintFrame.current = null; pendingPaint.current = null;
      endReadSample(pending.sample, pending.owner === lifetime.current ? 'ready' : 'cancelled', pending.count);
    });
    paintFrame.current = frame;
    return () => {
      window.cancelAnimationFrame(frame);
      if (paintFrame.current === frame) paintFrame.current = null;
      if (pendingPaint.current === pending) {
        pendingPaint.current = null;
        endReadSample(pending.sample, 'cancelled');
      }
    };
  }, [rawRows, rowsRead, locked, hidden, readingEpoch]);
  // **Telling the resident a face is on screen** (round NET-6): its pump
  // syncs every 5 s while one is and every 30 s while none is, and a face
  // arriving gets a round at once — so a person coming back never reads
  // rows half a minute old. Said on arrival, again every FACE_BEAT_MS
  // while on screen, and once more on the way out.
  useEffect(() => {
    if (hidden) {
      faceHere(false).catch(() => {});
      return;
    }
    faceHere(true).catch(() => {});
    const t = window.setInterval(() => faceHere(true).catch(() => {}), FACE_BEAT_MS);
    return () => window.clearInterval(t);
  }, [hidden]);

  /* ⚠️ **Tombstone: these were one effect until 2026-09-11** — one
     `Promise.all` of three calls on the 2 s beat, under a comment that
     named the bargain it was not keeping:「Nobody looking, nobody
     paying: this is three calls every two seconds, and it is the app's
     whole heartbeat」. Nobody looking still paid for all three. The
     readings and the split are on `UNWATCHED_MS`.

     They stay three effects rather than one effect with three timers
     because each one's dependencies are what decide its beat, and React
     already does exactly this bookkeeping for an effect — a hand-rolled
     scheduler here would be the same thing, written again, with the
     re-ask-on-arrival behaviour to remember. */

  // **The session rows, and nothing else, are the app's heartbeat.**
  useEffect(() => {
    // …and it stops while this face is locked. Nothing draws these, so
    // the poll would be a locked window asking a node for conversations
    // every two seconds — the cost this app already paid once for
    // answers nobody was looking at (`UNWATCHED_MS`), plus the one thing
    // a lock is for.
    if (locked) return;
    let live = true;
    const cancellation = new AbortController();
    const owner = lifetime.current;
    // The queue outlives this effect, so successive node:woken events
    // owe only one fresh read after the one already in flight.
    const read = async () => {
      if (!live || owner !== lifetime.current) return;
      const request = ++sessionRequest.current;
      const sample = beginReadSample(samplingVisible.current);
      // Counted where the call is made, not where it lands: a read that never
      // answers and a read that was never asked for are different bugs, and
      // the window is the only place that can tell them apart.
      const w = window as unknown as { __sessionCalls?: number };
      w.__sessionCalls = (w.__sessionCalls ?? 0) + 1;
      // Upstream's draft sync rides the same expression (it must happen before
      // the read answers, or a draft written this instant is not yet visible).
      return (syncSessionDrafts(), fetchSessions(arrangeBy, cancellation.signal))
        .then((rows) => {
          if (!live || owner !== lifetime.current || request < sessionApplied.current) { endReadSample(sample, 'cancelled'); return; }
          sessionApplied.current = request;
          const w = window as unknown as {
            __sessionReadError?: string;
            __sessionReads?: number;
            __announceError?: string;
          };
          delete w.__sessionReadError;
          w.__sessionReads = (w.__sessionReads ?? 0) + 1;
          // **The read succeeded, so the list is drawn — before anything is
          // announced about it.** Announcing is a side effect of a read, not a
          // condition of one: with the announcement first, anything it threw
          // left `rowsRead` false and the list on its skeleton for ever, while
          // the error the page recorded said the read had failed when it had
          // not (measured on Windows, 2026-11-16).
          queuePaint(sample, rows.length, owner);
          setRows(rows);
          sessionKnown.current = true;
          sessionFailures.current = 0;
          lastFailure.current = null;
          setRowsRead(true);
          setSessionReadError(null);
          try {
            announcer.current(rows);
          } catch (error) {
            // Said, not swallowed: a broken announcer is its own bug, and it
            // must not be able to hide a list that arrived.
            console.error("khor: finished-announce failed", error);
            w.__announceError = error instanceof Error ? error.message : String(error);
          }
        })
        .catch(async (error) => {
          if (!live || owner !== lifetime.current || request < sessionApplied.current) { endReadSample(sample, 'cancelled'); return; }
          const failure = await inspectBackendReadFailure(error);
          if (!failure || !live || owner !== lifetime.current || request < sessionApplied.current) { endReadSample(sample, 'cancelled'); return; }
          endReadSample(sample, 'failed');
          sessionApplied.current = request;
          const key = `${failure.kind}:${failure.message}`;
          const firstFailure = lastFailure.current !== key;
          if (firstFailure) {
            console.error("khor: session list read failed", error);
            lastFailure.current = key;
          }
          if ((failure.kind === 'identity' || failure.kind === 'permission') && invalidateAuthority()) {
            window.dispatchEvent(new Event('khor:read-authority-changed'));
          }
          const w = window as unknown as { __sessionReadError?: string };
          w.__sessionReadError = failure.message;
          sessionFailures.current++;
          // Keep an already usable reading through one transient data failure.
          // The next regular beat still reads; persistent failure is visible,
          // and independently confirmed service loss/permission changes are immediate.
          if (sessionKnown.current && sessionFailures.current < 2 &&
              !failure.unavailable && failure.kind !== 'permission') return;
          setSessionReadError(previous => previous?.message === failure.message &&
            previous.kind === failure.kind && previous.unavailable === failure.unavailable ? previous : failure);
        });
    };
    pollSessions(read, true);
    const t = window.setInterval(() => pollSessions(read), hidden ? HIDDEN_MS : POLL_MS);
    return () => {
      live = false;
      cancellation.abort();
      window.clearInterval(t);
    };
    // Re-subscribed when the arrangement changes: the new order comes
    // from the node, so switching modes is a fetch, never a re-sort.
    //
    // **And when the window is looked at again**, which is the same
    // shape: this effect already asks once before it sets its interval,
    // so coming back is a fresh answer immediately rather than after a
    // wait — no extra wiring, and nothing to remember to clear.
    //
  }, [arrangeBy, hidden, woken, locked, readingEpoch, pollSessions, invalidateAuthority, queuePaint]);

  // **The machines, at the pace of whichever screen is up.** The vitals
  // in a row move every few seconds and the machines landing draws them;
  // everywhere else this answer supplies a face and a name, and those do
  // not move (`UNWATCHED_MS`).
  useEffect(() => {
    if (locked) return;
    let live = true;
    const owner = deviceLifetime.current;
    // A busy node can take longer than the beat. Keep one active read
    // even when the visible screen or the node's wake state changes.
    const read = async () => {
      if (!live || owner !== deviceLifetime.current) return;
      const request = ++deviceRequest.current;
      return fetchDevices()
        .then((rows) => {
          if (!live || owner !== deviceLifetime.current || request < deviceApplied.current) return;
          deviceApplied.current = request;
          setDevices(rows);
          setDevicesRead(true);
        })
        // Silent on purpose: 「后端连不上」 belongs to the rows above,
        // which asks more often and would already be saying it. The rows
        // already on screen stay — the last reading, not a blank.
        .catch(() => {});
    };
    pollDevices(read, true);
    const t = window.setInterval(
      () => pollDevices(read),
      hidden ? HIDDEN_MS : watchDevices ? POLL_MS : UNWATCHED_MS,
    );
    return () => {
      live = false;
      window.clearInterval(t);
    };
    // **Arriving at the machines landing is a fetch, not a wait**: the
    // landing is a dependency, so stepping onto it rebuilds this effect
    // and asks now or after the read already in flight. That is the same
    // property the rows rely on for `hidden`, and it is why the slow
    // beat is not felt on arrival — only by a card left open, which is
    // the machines landing and therefore fast again.
  }, [hidden, woken, watchDevices, locked, readingEpoch, pollDevices]);


  /** A successful machine mutation refreshes its list immediately, without
   * waiting for the broader peer sync. Keep its writer inside this owner. */
  const refreshDevices = useCallback(async () => {
    const policy = committedPolicy.current;
    if (!policy.active || policy.locked) return;
    const owner = deviceLifetime.current;
    const request = ++deviceRequest.current;
    const machines = await fetchDevices();
    if (owner !== deviceLifetime.current || request < deviceApplied.current) return;
    deviceApplied.current = request;
    setDevices(machines);setDevicesRead(true);
  }, []);

  // Pinning: ask the node, then refresh from it. **The rows are not
  // reordered here** — the order is the node's answer, and guessing it
  // locally would mean the screen briefly shows an order the library
  // never produced (and permanently shows it if the call fails).
  // **Pulling a list down is a sync round** (the redesign): every machine
  // is asked now (`syncNow`, the node's `sync_now`), then the rows and the
  // machines are read again — so a machine that answered shows what it
  // has, and one that did not is marked quiet by its road and its rows
  // dim with 无法获取 and the time they were last heard (`SessionsList`).
  // **Bounded**: a machine that is away costs a dial's timeout, and the
  // spinner does not wait for it — the round goes on, the next poll
  // reads what it brought.
  const refresh = useCallback(async () => {
    // Mutations can retain this command in a .then until after a lock,
    // rearrangement or unmount. Admit against the committed policy at call
    // time, then keep that admission's lifetime across all async boundaries.
    const policy = committedPolicy.current;
    if (!policy.active || policy.locked) return;
    const owner = lifetime.current;
    const sample = beginReadSample(samplingVisible.current);
    try {
      // The timeout belongs to this refresh. Release it when sync finishes or
      // its owner leaves; a quick refresh must not retain a six-second timer.
      let release = () => {};
      const bounded = new Promise<void>(resolve => {
        const timer = window.setTimeout(() => release(), SYNC_WAIT_MS);
        release = () => { window.clearTimeout(timer); waits.current.delete(release); resolve(); };
        waits.current.add(release);
      });
      try { await Promise.race([syncNow().catch(() => undefined), bounded]); }
      finally { release(); }
      if (owner !== lifetime.current) { endReadSample(sample, 'cancelled'); return; }
      const request = ++sessionRequest.current;
      const device = ++deviceRequest.current;
      const [sessions, machines] = await Promise.all([fetchSessions(policy.arrangeBy), fetchDevices()]);
      if (owner !== lifetime.current) { endReadSample(sample, 'cancelled'); return; }
      if (request >= sessionApplied.current) {
        sessionApplied.current = request;
        queuePaint(sample, sessions.length, owner);
        setRows(sessions);setRowsRead(true);setSessionReadError(null);
        sessionKnown.current = true; sessionFailures.current = 0; lastFailure.current = null;
        delete (window as Window & { __sessionReadError?: string }).__sessionReadError;
      }
      if (request < sessionApplied.current) endReadSample(sample, 'cancelled');
      if (device >= deviceApplied.current) {
        deviceApplied.current = device;
        setDevices(machines);setDevicesRead(true);
      }
    } catch (error) {
      endReadSample(sample, owner === lifetime.current ? 'failed' : 'cancelled');
      throw error;
    }
  }, [queuePaint]);
  return { rawRows, devices, rowsRead, devicesRead, sessionReadError, refresh, refreshDevices };
}
