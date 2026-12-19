// Only page-owned reads/ephemeral presence belong to this lifetime. Durable
// writes, cleanup and unknown commands keep their caller's transport lifetime.
const pageReadCommands = new Set([
  'usage', 'sessions', 'devices', 'session_drafts', 'day_strips', 'face_here',
  'backend_probe', 'lock_state', 'session_content', 'session_recovery',
  'history_begin', 'history_page', 'history_record', 'history_projection',
  'history_activity', 'history_turns', 'history_seek', 'read_diagnostics',
]);
function cancellation(signal?: AbortSignal): DOMException {
  return signal?.reason instanceof DOMException && signal.reason.name === 'TimeoutError'
    ? signal.reason : new DOMException('Page read cancelled', 'AbortError');
}

/** pagehide precedes WebKit's late visibility-effect reads during replacement.
 * A hidden but retained tab is still active. pageshow also restores a bfcache
 * document; every new read gets a fresh controller, never the retired one. */
export function createPageReadLifetime(host: Pick<EventTarget, 'addEventListener'>) {
  let active = true;
  const reads = new Set<AbortController>();
  host.addEventListener('pagehide', () => {
    active = false;
    for (const controller of reads) controller.abort(cancellation());
    reads.clear();
  });
  host.addEventListener('pageshow', () => { active = true; });
  return {
    async request<T>(command: string, signal: AbortSignal | undefined,
      send: (signal: AbortSignal | undefined) => Promise<T>): Promise<T> {
      if (!pageReadCommands.has(command)) return send(signal);
      if (!active) throw cancellation();
      const controller = new AbortController();
      const cancel = () => controller.abort(cancellation(signal));
      signal?.addEventListener('abort', cancel, {once: true});
      if (signal?.aborted) cancel();
      reads.add(controller);
      try {
        controller.signal.throwIfAborted();
        const value = await send(controller.signal);
        // A body already delivered while pagehide fired is still an old read.
        controller.signal.throwIfAborted();
        return value;
      } finally {
        reads.delete(controller);
        signal?.removeEventListener('abort', cancel);
      }
    },
  };
}
