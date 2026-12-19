import type { HistoryRecordRef } from '@/gen/bindings/HistoryRecordRef';
import type { HistoryEntry } from '@/gen/bindings/HistoryEntry';
import { applyAcpUpdate, isUserMessage, completedTurnProcess, turnElapsed, type AcpItem, type AcpUpdate } from './acp-view';
import { gui } from '../gen/catalog';
import { messageCoverage, type MessageCoverage } from './history-message';
import { HISTORY_CACHE_LIMITS } from './history-window';
export type HistoryTextSpan = {entry: string; from: number; to: number};
export type HistoryContributionPoint = {entry: string; offset: number};
export type SessionDiagnostic = { who: 'sys'; text: string; severity?: string };

/** Native providers and ACP journals can both carry a verbatim failure message.
 * Only translate known stop reasons. Arbitrary provider text belongs to the user. */
export function turnDiagnostic(stop: string): SessionDiagnostic | undefined {
  switch (stop) {
    case 'EndTurn': case 'end_turn': case 'Cancelled': case 'cancelled': return;
    case 'Refusal': case 'refusal': return {who: 'sys', severity: 'warning', text: gui.chat_turn_refusal};
    case 'MaxTokens': case 'max_tokens': return {who: 'sys', severity: 'warning', text: gui.chat_turn_max_tokens};
    case 'MaxTurnRequests': case 'max_turn_requests': return {who: 'sys', severity: 'warning', text: gui.chat_turn_max_requests};
    case 'Failed': return {who: 'sys', severity: 'error', text: gui.chat_turn_failed};
    case 'Unknown': return {who: 'sys', text: gui.chat_turn_unknown};
    default: return stop.trim() ? {who: 'sys', severity: 'error', text: stop} : undefined;
  }
}
export type HistoryItem = (AcpItem | SessionDiagnostic) & {
  historyKey: string;
  displayKey?: string;
  message?: MessageCoverage;
  atMs?: number;
  /** Contributions belong only to the currently retained bounded window. */
  historyEntries: string[];
  historyRecords: { entry: string; record: HistoryRecordRef | null }[];
  /** UTF16 offsets into this bounded painted body, not raw-file byte ranges.
   * null means this optional anchor metadata exceeded its contribution budget. */
  historyTextSpans?: HistoryTextSpan[] | null;
};
/** Ordering comes from checked physical ranges plus the parser item slot.
 * An overlapping or whole-record reference without a comparable slot is unknown. */
export function historyReferenceBetween(reference: HistoryRecordRef, left?: HistoryRecordRef | null, right?: HistoryRecordRef | null): boolean {
  const same = (a: HistoryRecordRef, b: HistoryRecordRef) => a.start === b.start && a.end === b.end
    && typeof a.item === 'number' && a.item === b.item;
  const before = (a: HistoryRecordRef, b: HistoryRecordRef) => a.end <= b.start
    || (a.start === b.start && a.end === b.end && typeof a.item === 'number' && typeof b.item === 'number' && a.item < b.item);
  if (left && (before(reference, left) || same(reference, left))) return false;
  if (right && (before(right, reference) || same(right, reference))) return false;
  return true;
}

export type HistoryPaintStep = HistoryItem | AcpItem | {
  who: 'boundary'; turn?: string; atMs?: number; missing?: boolean;
};

function timeOf(entry: HistoryEntry) {
  return 'at_ms' in entry && typeof entry.at_ms === 'number' ? entry.at_ms : undefined;
}
/** The caller owns this temporary fold. Streaming readers use the exact same
 * normalization and grouping step, then retire no-longer-needed contributions. */
export function appendHistoryEntry(out: HistoryPaintStep[], entry: HistoryEntry,
  references: HistoryRecordRef[] = [], previousRecord: HistoryRecordRef | null = null): HistoryRecordRef | null {
  const record = entry.record ?? null;
  // A referenced raw record may contain text we have not projected. Never
  // concatenate the visible fragments across it into an invented message.
  if (references.length && (!record || (previousRecord && references.some(reference =>
    historyReferenceBetween(reference, previousRecord, record)))))
    out.push({who:'boundary', missing: true});
  const nextRecord = record ?? previousRecord;
  const frame = entry.frame;
  if (frame.kind === 'capture_gap') {
    out.push({who: 'sys', text: gui.history_capture_gap(1), historyKey: `${entry.key}:capture`, historyEntries: [entry.key], historyRecords: [{entry: entry.key, record}]});
    return nextRecord;
  }
  if (frame.kind === 'turn' || frame.kind === 'diagnostic') {
    const diagnostic: SessionDiagnostic | undefined = frame.kind === 'turn'
      ? turnDiagnostic(frame.stop)
      : {who: 'sys', text: frame.text, severity: frame.severity};
    if (diagnostic) out.push({...diagnostic, historyKey: `${entry.key}:diagnostic`, atMs: timeOf(entry),
      historyEntries: [entry.key], historyRecords: [{entry: entry.key, record}]});
    if (frame.kind === 'turn') out.push({who: 'boundary', turn: frame.stop, atMs: timeOf(entry)});
    return nextRecord;
  }
  if (frame.kind !== 'note')
    return nextRecord;
  const carried = frame.update as {
    update?: AcpUpdate;
  } | null;
  const update = carried?.update;
  if (!update || typeof update !== 'object')
    return nextRecord;
  // The reader distinguishes complete native messages/prompts from streamed
  // ACP chunks. Record offsets alone cannot tell those two meanings apart.
  const tail = out.at(-1);
  const lastSpan = tail && 'historyKey' in tail ? tail.message?.range.start : undefined;
  const plain = ['agent_message_chunk', 'user_message_chunk', 'agent_thought_chunk'].includes(update.sessionUpdate ?? '')
    && !Array.isArray(update.content) && update.content?.type === 'text';
  if (entry.starts_message || (plain && lastSpan !== entry.message?.start &&
    (lastSpan !== undefined || entry.message !== undefined))) out.push({ who: 'boundary' });
  // Text chunks only append or replace the final ACP slot. Keep that one
  // predecessor for contribution/coverage metadata; tools and other updates
  // can replace earlier rows and still need the complete snapshot/scan.
  const before = plain ? { [out.length - 1]: out.at(-1) } : out.slice();
  const start = out.length;
  const orphan = update.sessionUpdate === 'tool_call_update'
    && !out.some(item => item.who === 'tool' && item.id === update.toolCallId);
  applyAcpUpdate(out, orphan ? { ...update, sessionUpdate: 'tool_call', title: update.title ?? update.toolCallId } : update);
  for (let index = plain ? Math.max(0, start - 1) : 0; index < out.length; index += 1) {
    if (out[index].who === 'boundary' || out[index] === before[index]) continue;
    const prior = before[index] as HistoryItem | undefined, next = out[index];
    const atMs = prior?.atMs ?? timeOf(entry);
    const from=prior && 'text' in prior ? prior.text.length : 0;
    const spans='text' in next
      ? prior?.historyTextSpans===null || (prior?.historyTextSpans?.length ?? 0)>=HISTORY_CACHE_LIMITS.entries ? null
        : [...(prior?.historyTextSpans ?? []),{entry:entry.key,from,to:next.text.length}]
      : undefined;
    out[index] = { ...next,
      ...(next.who==='tool'?{...((entry as HistoryEntry&{tool_summary?:import('@/gen/bindings/HistoryTool').HistoryTool}).tool_summary?{sourceTool:(entry as HistoryEntry&{tool_summary:import('@/gen/bindings/HistoryTool').HistoryTool}).tool_summary}:{}),deferred:entry.tool_deferred??(prior?.who==='tool'?prior.deferred:undefined),toolChange:{
        content:'content' in update||(prior?.who==='tool'&&prior.toolChange?.content)||false,output:'rawOutput' in update||(prior?.who==='tool'&&prior.toolChange?.output)||false,locations:'locations' in update||(prior?.who==='tool'&&prior.toolChange?.locations)||false,
        clear:'content' in update?(update.content==null||Array.isArray(update.content)&&update.content.length===0):(prior?.who==='tool'&&prior.toolChange?.clear)||false,
      }}:{}),
      ...(atMs === undefined ? {} : { atMs }),
      ...(spans===undefined ? {} : {historyTextSpans:spans}),
      ...(entry.message ? {message:messageCoverage(prior?.message, entry)} : {}),
      historyKey: prior?.historyKey ?? (entry.message ? `${entry.message.start}:0:0` : `${entry.key}:${index - start}`),
      historyEntries: [...(prior?.historyEntries ?? []), entry.key],
      historyRecords: [...(prior?.historyRecords ?? []), {entry: entry.key, record}],
    } as HistoryItem;
  }
  return nextRecord;
}

type HistoryProjection = {
  entries: HistoryEntry[];
  references: HistoryRecordRef[];
  steps: HistoryPaintStep[];
  lastRecord: HistoryRecordRef | null;
  items: HistoryItem[];
};

/** Keep the bounded fold when the canonical window only appends records.
 * Prepending, eviction, and reference changes can alter earlier grouping. */
export function projectHistory(entries: HistoryEntry[], references: HistoryRecordRef[] = [], previous?: HistoryProjection): HistoryProjection {
  const prefix = previous
    && previous.references.length === references.length
    && previous.references.every((reference, index) => reference === references[index])
    && previous.entries.length <= entries.length
    && previous.entries.every((entry, index) => entry === entries[index]) ? previous : undefined;
  if (prefix && entries.length === prefix.entries.length) return prefix;
  const steps = prefix ? prefix.steps.slice() : [];
  let lastRecord = prefix?.lastRecord ?? null;
  for (let index = prefix?.entries.length ?? 0; index < entries.length; index++) {
    lastRecord = appendHistoryEntry(steps, entries[index], references, lastRecord);
  }
  const items = steps.filter((item): item is HistoryItem => item.who !== 'boundary');
  return { entries, references, steps, lastRecord, items };
}

export function completedHistoryWork(steps: readonly HistoryPaintStep[]) {
  const turns: { keys: string[]; elapsed?: number }[] = [];
  let prompt: HistoryItem | undefined;
  let items: (AcpItem & { historyKey: string })[] = [];
  for (const item of steps) {
    if (item.who === 'boundary') {
      if (prompt && item.turn === 'EndTurn') {
        const range = completedTurnProcess(items);
        if (range) turns.push({keys: items.slice(range.first, range.final).map(part => part.historyKey),
          elapsed: turnElapsed(prompt.atMs, item.atMs)});
      }
      if (!item.turn && !item.missing) continue;
      prompt = undefined;
      items = [];
    } else if ('historyKey' in item) {
      if (isUserMessage(item) || item.who === 'sys') {
        prompt = isUserMessage(item) ? item : undefined;
        items = [];
      } else if (prompt) items.push(item);
    }
  }
  return turns;
}

export function paintHistory(entries: HistoryEntry[], references: HistoryRecordRef[] = []): HistoryItem[] {
  return projectHistory(entries, references).items;
}

/** A visible DOM sample earns a source-relative anchor only if it occurs
 * once in the actual shared projected body. Markdown syntax is not guessed. */
export function historyContributionPoint(item: HistoryItem, sample: string, sampleFrom: number): HistoryContributionPoint | null {
  if(!sample || sample.length>48 || !('text' in item) || !item.historyTextSpans)return null;
  const start=item.text.indexOf(sample);
  if(start<0 || item.text.indexOf(sample,start+1)>=0)return null;
  const at=start-sampleFrom, span=item.historyTextSpans.find(span=>at>=span.from && at<span.to);
  return span ? {entry:span.entry,offset:at-span.from} : null;
}

/** The exact contribution must still be retained and unchanged. A nearby
 * identical phrase in another record does not inherit this reading position. */
export function historyContributionPresent(item: HistoryItem, point: HistoryContributionPoint, sample: string, sampleFrom: number): boolean {
  if(!sample || sample.length>48 || !Number.isSafeInteger(point.offset) || !('text' in item) || !item.historyTextSpans)return false;
  const spans=item.historyTextSpans.filter(span=>span.entry===point.entry);
  if(spans.length!==1 || point.offset<0 || point.offset>=spans[0].to-spans[0].from)return false;
  const at=spans[0].from+point.offset+sampleFrom;
  return at>=0 && item.text.slice(at,at+sample.length)===sample;
}

/** Canonical body and live controls have separate owners. Only contributions
 * after the latest recorded turn/gap can belong to a current streaming body.
 * Callers still gate live/readonly/current-window eligibility independently. */
export function latestHistoryBody(past: HistoryItem[], entries: HistoryEntry[]): HistoryItem | null {
  let after = 0;
  for (let index = entries.length - 1; index >= 0; index--) {
    if (entries[index].frame.kind === 'turn' || entries[index].frame.kind === 'capture_gap') {
      after = index + 1;
      break;
    }
  }
  const current = new Set(entries.slice(after).map(entry => entry.key));
  for (let index = past.length - 1; index >= 0; index--) {
    const item = past[index];
    if (item.who !== 'sys' && item.historyEntries.some(key => current.has(key))) return item;
  }
  return null;
}

/** Reuse disclosure owners only through retained record contributions. Each
 * previous owner is assigned at most once; callers drop previous on reset. */
export type HistoryIdentity = {who:string;historyKey:string;historyEntries:readonly string[];displayKey?:string};
export function retainHistoryIdentity<T extends HistoryIdentity>(previous: readonly HistoryIdentity[], next: readonly T[]): (T & {displayKey:string})[] {
  const owners = new Map<string, string>();
  for (const item of previous)
    for (const key of item.historyEntries)
      owners.set(`${item.who}:${key}`, item.displayKey ?? item.historyKey);
  const used = new Set<string>();
  return next.map((item, index) => {
    const inherited = item.historyEntries.map(key => owners.get(`${item.who}:${key}`))
      .find((key): key is string => key !== undefined && !used.has(key));
    let displayKey = inherited ?? item.historyKey;
    let collision = 0;
    while (used.has(displayKey)) displayKey = `${item.historyKey}:view:${index}:${collision++}`;
    used.add(displayKey);
    return {...item, displayKey};
  });
}
