import { useEffect, useRef, useState, type RefObject } from "react";
import type { historyApi } from "@/lib/history-api";
import { readTurnDirectory, type TurnPreview } from "@/lib/history-turns";
import type { HistoryWindow } from "@/lib/history-window";

/** Track the source snapshot independently of where the user is reading.
 * Coalesce live appends while a metadata request is in flight. */
export function useHistoryTurnDirectory(source: RefObject<ReturnType<typeof historyApi> | null>, window: HistoryWindow) {
  const [directory, setDirectory] = useState<TurnPreview[] | null>(null);
  const [busy, setBusy] = useState(true);
  const [failed, setFailed] = useState(false);
  const observe = useRef<(cursor: string, latest: boolean, bytes?: number) => void>(undefined);
  useEffect(() => {
    const reader = source.current;
    if (!reader) return;
    const controller = new AbortController();
    const signal = controller.signal;
    let rows: TurnPreview[] = [];
    let pending: string | null = null;
    let unsupported = false;
    let edge: string | null = null;
    let size: number | undefined;
    let running = false;
    let timer: ReturnType<typeof setTimeout> | undefined;

    const read = async () => {
      timer = undefined;
      const cursor = pending;
      if (signal.aborted) return;
      pending = null;
      running = true;
      setBusy(true);
      setFailed(false);
      try {
        let result = await readTurnDirectory(reader, cursor, rows, signal);
        if (result?.state === "reset" && !signal.aborted) {
          // Reacquire the owner's current snapshot without reading any transcript.
          rows = [];
          setDirectory(rows);
          result = await readTurnDirectory(reader, null, rows, signal);
        }
        if (!result || signal.aborted) return;
        unsupported = result.state === "unsupported";
        rows = result.turns;
        setDirectory(result.state === "ready" ? rows : null);
      } catch {
        if (!signal.aborted) setFailed(true);
      } finally {
        running = false;
        if (!signal.aborted) {
          setBusy(false);
          if (pending && !unsupported) timer = setTimeout(read, 500);
        }
      }
    };
    // A null cursor freezes the owner’s current EOF. The rail and transcript
    // can start together even if the opening page is an oversized reply.
    void read();
    observe.current = (cursor, latest, bytes) => {
      // A historical jump changes the page edge within the same snapshot.
      if (!edge) {
        edge = cursor;
        size = bytes;
        return;
      }
      if (unsupported || !latest || edge === cursor || (bytes !== undefined && size !== undefined && bytes <= size)) return;
      edge = cursor;
      size = bytes;
      pending = cursor;
      if (!running && timer === undefined) timer = setTimeout(read, 500);
    };
    return () => {
      observe.current = undefined;
      clearTimeout(timer);
      controller.abort();
    };
  }, [source]);
  const bytes = window.pages.at(-1)?.source_bytes;
  useEffect(() => {
    if (window.newer) observe.current?.(window.newer, window.latest, bytes);
  }, [window.newer, window.latest, bytes]);
  return { directory, busy, failed };
}
