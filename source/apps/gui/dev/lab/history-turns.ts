import type { HistoryEntry } from '../../src/gen/bindings/HistoryEntry';
import { projectHistory } from '../../src/lib/history-paint';
import { historyTurns } from '../../src/lib/history-turns';
import { type HistoryWindow } from '../../src/lib/history-window';

/** Reuse the app's projection for the synthetic Lab timeline. Each prompt
 * carries the same backward page cursor the fixture accepts on a click. */
export function projectFixtureTurns(entries: HistoryEntry[], pageSize: number, cursor: (at: number) => string) {
  const pages: HistoryWindow['pages'] = [];
  for (let start = 0; start < entries.length; start += pageSize) {
    const end = Math.min(entries.length, start + pageSize);
    pages.push({entries: entries.slice(start, end), newer: cursor(end), older: start ? cursor(start) : null,
      references: [], encoded_bytes: 0, has_more: false, reset: false});
  }
  return historyTurns({pages, latest: true, older: null, newer: cursor(entries.length)}, projectHistory(entries, []).steps);
}
