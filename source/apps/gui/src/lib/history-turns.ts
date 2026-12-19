import type { HistoryRecordRef } from "@/gen/bindings/HistoryRecordRef";
import type { historySource } from "./history-source";
import type { AcpUpdate } from "./acp-view";
import type { HistoryPaintStep } from "./history-paint";
import { historyResumeCursor, type HistoryWindow } from "./history-window";
import { splitAttachments } from "./paths";

export type TurnLocation = { entry: string; before: string; atMs?: number };
export type TurnPreview = TurnLocation & { prompt: string; reply?: string };

const excerpt = (text: string, size: number) => text.slice(0, size * 2).replace(/\s+/g, " ").trim().slice(0, size);

export function historyTurns(window: HistoryWindow, steps: readonly HistoryPaintStep[]): TurnPreview[] {
  const promptResources = new Set<string>();
  for (const page of window.pages) {
    for (const entry of page.entries) {
      if (entry.frame.kind !== "note") continue;
      const update = (entry.frame.update as { update?: AcpUpdate } | null)?.update;
      if (update?.sessionUpdate === "user_message_chunk" && update.content && !Array.isArray(update.content) && update.content.type !== "text")
        promptResources.add(entry.key);
    }
  }
  const turns: TurnPreview[] = [];
  let current: TurnPreview | undefined;
  let attachmentPrompt = false;
  for (const step of steps) {
    if (step.who === "boundary") {
      if (step.turn || step.missing) current = undefined;
      continue;
    }
    if (!("historyKey" in step)) continue;
    if (step.who === "sys") {
      current = undefined;
      continue;
    }
    if (step.who === "agent" && current && step.text.trim()) current.reply = excerpt(step.text, 240);
    const entry = step.historyEntries[0];
    let prompt: string;
    if (step.who === "user") {
      const { words, paths } = splitAttachments(step.text);
      prompt = words || paths.join(", ");
      if (current && attachmentPrompt) {
        if (words) current.prompt = excerpt(words, 160);
        attachmentPrompt = false;
        continue;
      }
      attachmentPrompt = false;
    } else if (step.who === "resource" && !current && promptResources.has(entry)) {
      prompt = step.name;
      attachmentPrompt = true;
    } else continue;
    const before = historyResumeCursor(window, entry);
    if (!before) continue;
    current = { entry, before, atMs: step.atMs, prompt: excerpt(prompt, 160) };
    turns.push(current);
  }
  return turns;
}

const entryOrder = new Intl.Collator("en", { numeric: true });

/** Directory entries and rendered contributions share the source's ordered keys.
 * A reply can outlive its prompt in the bounded transcript window. */
export function historyTurnAtEntry(turns: readonly TurnPreview[], entry: string): string | null {
  let low = 0, high = turns.length;
  while (low < high) {
    const middle = (low + high) >>> 1;
    if (entryOrder.compare(turns[middle].entry, entry) <= 0) low = middle + 1;
    else high = middle;
  }
  return turns[low - 1]?.entry ?? null;
}

/** Once the owner has indexed the snapshot, partial transcript windows can
 * enrich known previews but cannot manufacture a turn from a continuation. */
export function mergeHistoryTurns(directory: readonly TurnPreview[], observed: readonly TurnPreview[], authoritative = false): TurnPreview[] {
  const rows = new Map(directory.map(turn => [turn.entry, turn]));
  for (const turn of observed) {
    const known = rows.get(turn.entry);
    if (known) rows.set(turn.entry, { ...known, prompt: turn.prompt || known.prompt, reply: turn.reply || known.reply });
    else if (!authoritative) rows.set(turn.entry, turn);
  }
  const merged = [...rows.values()];
  return authoritative ? merged : merged.sort((left, right) => entryOrder.compare(left.entry, right.entry));
}

// Published directory/location arrays are immutable React snapshots. Keep only
// their entry positions; changing the snapshot cannot borrow an older index.
const turnPositions = new WeakMap<readonly TurnLocation[], ReadonlyMap<string, number>>();
export function historyTurnIndex(turns: readonly TurnLocation[]): ReadonlyMap<string, number> {
  let positions = turnPositions.get(turns);
  if (!positions) {
    const index = new Map<string, number>();
    for (let i = 0; i < turns.length; i++) {
      const entry = turns[i].entry;
      if (!index.has(entry)) index.set(entry, i);
    }
    positions = index;
    turnPositions.set(turns, positions);
  }
  return positions;
}

type IndexedDirectory = {
  rows: readonly TurnPreview[];
  positions: ReadonlyMap<string, number>;
  edits: ReadonlyMap<number, TurnPreview>;
  enriched: readonly TurnPreview[];
};
const indexedDirectories = new WeakMap<readonly TurnPreview[], IndexedDirectory>();

/** The bounded transcript enriches known previews, never their jump cursors.
 * Repeated equal contributions need no full-directory Map/array rebuilding. */
export function enrichHistoryTurns(directory: readonly TurnPreview[], observed: readonly TurnPreview[]): readonly TurnPreview[] {
  let indexed = indexedDirectories.get(directory);
  if (!indexed) {
    const positions = new Map<string, number>();
    let unique: TurnPreview[] | undefined;
    for (let i = 0; i < directory.length; i++) {
      const turn = directory[i];
      const entry = turn.entry, at = positions.get(entry);
      // Match Map's last value at the first inserted position for duplicates.
      if (at === undefined) { positions.set(entry, unique ? unique.length : i); unique?.push(turn); }
      else { unique ??= directory.slice(0, i); unique[at] = turn; }
    }
    const rows = unique ?? directory;
    indexed = { rows, positions, edits: new Map(), enriched: rows };
    indexedDirectories.set(directory, indexed);
    turnPositions.set(rows, positions);
  }
  const edits = new Map<number, TurnPreview>();
  for (const turn of observed) {
    const at = indexed.positions.get(turn.entry);
    if (at === undefined) continue;
    const original = indexed.rows[at], known = edits.get(at) ?? original;
    const prompt = turn.prompt || known.prompt, reply = turn.reply || known.reply;
    if (prompt === original.prompt && reply === original.reply) edits.delete(at);
    else if (prompt !== known.prompt || reply !== known.reply) edits.set(at, { ...original, prompt, reply });
  }
  if (edits.size === indexed.edits.size && [...edits].every(([at, turn]) => {
    const before = indexed.edits.get(at);
    return before && before.prompt === turn.prompt && before.reply === turn.reply;
  })) return indexed.enriched;
  let rows = indexed.rows;
  if (edits.size) {
    const updated = indexed.rows.slice();
    for (const [at, turn] of edits) updated[at] = turn;
    rows = updated;
  }
  indexed.edits = edits;
  indexed.enriched = rows;
  turnPositions.set(rows, indexed.positions);
  return rows;
}

/** Read only navigation metadata, newest page first. After an append, stop
 * once the response overlaps the previous snapshot. */
export async function readTurnDirectory(source: Pick<ReturnType<typeof historySource>, "turns">,
  cursor: string | null, previous: readonly TurnPreview[], signal: AbortSignal) {
  const last = previous.at(-1)?.entry;
  let snapshot = cursor;
  const pages: TurnPreview[][] = [];
  const cursors = new Set<string>();
  let before: string | null = null;
  do {
    const response = await source.turns(snapshot, before, signal);
    if (signal.aborted || !response) return null;
    if (response.state !== "ready") return { state: response.state, turns: [] };
    snapshot = response.snapshot ?? snapshot;
    const page = response.turns.map(turn => ({ entry: turn.entry, before: turn.before, prompt: turn.prompt,
      atMs: turn.atMs ?? undefined, reply: turn.reply ?? undefined }));
    const overlap = last ? page.findIndex(turn => turn.entry === last) : -1;
    if (overlap >= 0) {
      pages.push(page.slice(overlap));
      return { state: "ready", turns: previous.slice(0, -1).concat(pages.reverse().flat()) };
    }
    pages.push(page);
    before = response.older;
    if (before && cursors.has(before)) throw new Error("Turn directory cursor did not advance");
    if (before) cursors.add(before);
  } while (before !== null);
  return { state: "ready", turns: pages.reverse().flat() };
}

/** Oversized prompts can land in a record slot before their text is expanded. */
export function turnUsesRecord(entry: string, record: HistoryRecordRef): boolean {
  const [start, slot] = entry.split(":");
  return start === String(record.start) && (record.item === null || slot === String(record.item));
}
