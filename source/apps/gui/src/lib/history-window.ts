import type { HistoryPage } from '@/gen/bindings/HistoryPage';
import type { HistoryEntry } from '@/gen/bindings/HistoryEntry';
import type { HistoryRecordRef } from '@/gen/bindings/HistoryRecordRef';
export const HISTORY_CACHE_LIMITS = { pages: 32, entries: 2048, bytes: 4 * 1024 * 1024 } as const;
const PAGE_BYTES = 512 * 1024;
export type HistoryDirection = 'tail' | 'older' | 'newer';
type CachedHistoryPage=HistoryPage&{checkpoints?:{newer:string;entries:string[]}[]};
export type HistoryWindow = {
  pages: CachedHistoryPage[];
  older: string | null;
  newer: string | null;
  latest: boolean;
};
export const EMPTY_HISTORY_WINDOW: HistoryWindow = { pages: [], older: null, newer: null, latest: true };
export type HistoryEdge = {row?: string; distance: number; height: number};
/** Cover ordinary reading by two viewports, extending for fast gestures and slow IO. */
export function historyPrefetchDistance(viewport:number, speed:number, latency:number) {
  return Math.min(viewport * 6, Math.max(viewport * 2, speed * (Math.max(150,latency) + 150)));
}
/** A new boundary row answers the pending gesture even while TanStack's
 * measured offset still describes the old layout. Geometry also detects
 * extra text in a previously visible row. */
export function historyEdgeUnchanged(before: HistoryEdge, after: HistoryEdge): boolean {
  return before.row === after.row && after.distance <= before.distance + 1 && after.height <= before.height + 1;
}
/** Filling a short viewport must not evict the live tail. Reserve one maximum
 * page before speculative reads; an explicit reader gesture can move the window. */
export function historyWindowHasRoom(window:HistoryWindow){
  return window.pages.length<HISTORY_CACHE_LIMITS.pages
    &&window.pages.reduce((count,page)=>count+page.entries.length,0)<=HISTORY_CACHE_LIMITS.entries-128
    &&window.pages.reduce((bytes,page)=>bytes+page.encoded_bytes,0)<=HISTORY_CACHE_LIMITS.bytes-PAGE_BYTES;
}
export function canPrefetchOlder(window:HistoryWindow,readingLatest:boolean,readerUp=false){
  return !window.latest||!readingLatest||readerUp||historyWindowHasRoom(window);
}
/** Keep the actual opaque cursor in the prefetch identity. A boolean
 * permission is shared by every older page and would stop after one read. */
export function historyPrefetchTarget(window:HistoryWindow,nearTop:boolean,nearBottom:boolean,readingLatest:boolean,readerUp=false,readerDown=false){
 if(readerDown)return nearBottom&&!window.latest&&window.newer!==null
  ?{direction:'newer' as const,cursor:window.newer}:null;
 if(readerUp)return nearTop&&window.older!==null
  ?{direction:'older' as const,cursor:window.older}:null;
 // Only the initial live tail fills speculatively. A positioned historical
 // page can expose both edges; its layout is not a request to leave it.
 if(readingLatest&&window.latest&&nearTop&&window.older!==null&&historyWindowHasRoom(window))
  return {direction:'older' as const,cursor:window.older};
 return null;
}
function referenceKey(reference: HistoryRecordRef) { return `${reference.start}:${reference.item ?? 'record'}`; }
type HiddenRecord = NonNullable<HistoryPage['hidden']>[number];

/** A proof describes one whole source record, even when this page only holds a slice. */
export function historyHiddenRanges(page: HistoryPage): HiddenRecord[] {
  if (!Array.isArray(page.hidden) || page.hidden.length > 256) return [];
  return page.hidden.filter(range => range && Number.isSafeInteger(range.start) && Number.isSafeInteger(range.end)
    && range.start >= 0 && range.start < range.end
    && (page.source_bytes === undefined || range.end <= page.source_bytes));
}
function coveredByHiddenRecord(ref: HistoryRecordRef, range: HiddenRecord): boolean {
  return range.start <= ref.start && ref.end <= range.end
    && (ref.missing_start || ref.start === range.start) && (ref.missing_end || ref.end === range.end);
}
export function historyRecordHidden(ref: HistoryRecordRef, ranges: readonly HiddenRecord[]): boolean {
  return ranges.some(range => coveredByHiddenRecord(ref,range));
}
function uniqueHiddenRanges(ranges: HiddenRecord[]) {
  return [...new Map(ranges.map(range => [range.start,range])).values()];
}
/** Presentation and text search skip proven bookkeeping. Raw boundary readers keep the wire page. */
export function historyDisplayPage(page: HistoryPage, ranges = historyHiddenRanges(page)): HistoryPage {
  if (!ranges.length) return page;
  return {...page, references:page.references.filter(ref => !historyRecordHidden(ref,ranges))};
}
/** Sequential scans need only the proofs for records that can cross this page's edge. */
export function historyDisplayScan() {
  let crossing: HiddenRecord[] = [];
  return (page: HistoryPage, known: HiddenRecord[] = []) => {
    const local = [...historyHiddenRanges(page),...known];
    const ranges = page.reset ? local : [...local,...crossing];
    const visible = historyDisplayPage(page,ranges);
    const partials = page.references.filter(ref => ref.missing_start || ref.missing_end);
    crossing = uniqueHiddenRanges(ranges.filter(range => partials.some(ref => coveredByHiddenRecord(ref,range))));
    return {page:visible, hidden:ranges, crossing};
  };
}
function pageHasContent(page: HistoryPage) { return page.entries.length > 0 || page.references.length > 0; }
function exceedsBudget(pages: HistoryPage[]) {
  return pages.length > HISTORY_CACHE_LIMITS.pages
    || pages.reduce((count, page) => count + page.entries.length, 0) > HISTORY_CACHE_LIMITS.entries
    || pages.reduce((bytes, page) => bytes + page.encoded_bytes, 0) > HISTORY_CACHE_LIMITS.bytes;
}
/** A server may send tiny pages while a reply streams. Pack only proven
 * contiguous body pages; keep wire-size and cache-size bounds unchanged.
 * Reference-only ranges retain their replacement semantics below. */
function packHistoryPages(source:CachedHistoryPage[],connected?:'older'|'newer'):CachedHistoryPage[]{
 const packed:CachedHistoryPage[]=[];
 for(const [index,right] of source.entries()){
  const left=packed.at(-1);
  // Native before/after cursors can name the same boundary with different
  // record positions. The serialized request, not decoding cursor internals,
  // proves adjacency at the newly admitted edge.
  const adjacent=left&&(left.newer===right.older
   ||(connected==='older'&&index===1)||(connected==='newer'&&index===source.length-1));
  if(left&&adjacent&&left.entries.length&&right.entries.length
   &&left.entries.length+right.entries.length<=128
   &&left.references.length+right.references.length<=256
   &&left.encoded_bytes+right.encoded_bytes<=PAGE_BYTES){
   packed[packed.length-1]={...right,older:left.older,reset:false,
    ...((left.hidden || right.hidden) && {hidden:uniqueHiddenRanges([...historyHiddenRanges(left),...historyHiddenRanges(right)])}),
    entries:[...left.entries,...right.entries],references:[...left.references,...right.references],
    checkpoints:[...(left.checkpoints??[{newer:left.newer,entries:left.entries.map(entry=>entry.key)}]),
     ...(right.checkpoints??[{newer:right.newer,entries:right.entries.map(entry=>entry.key)}])],
    encoded_bytes:left.encoded_bytes+right.encoded_bytes};
  }else packed.push(right);
 }
 return packed;
}
/** Resume from the original wire page, even after small pages were packed.
 * A packed page's far edge may be many responses past the visible entry. */
export function historyResumeCursor(window:HistoryWindow,entry:string):string|null{
 const page=window.pages.find(page=>page.entries.some(candidate=>candidate.key===entry));
 return page?.checkpoints?.find(checkpoint=>checkpoint.entries.includes(entry))?.newer??page?.newer??null;
}
type SourceText = {entry:HistoryEntry; start:number; end:number; kind:string; indexed:boolean};

function sourceText(entry: HistoryEntry): SourceText | null {
  const ref = entry.record;
  if (!ref || ref.item !== 0 || ref.missing_start || ref.missing_end || entry.frame.kind !== 'note') return null;
  const update = (entry.frame.update as {update?:{sessionUpdate?:string;content?:{type?:string}}})?.update;
  if (update?.content?.type !== 'text' || !['agent_message_chunk','user_message_chunk','agent_thought_chunk'].includes(update.sessionUpdate ?? '')) return null;
  const end = entry.source_end ?? entry.message?.block_end;
  return {entry,start:ref.start,end:end ?? ref.end,kind:update.sessionUpdate!,indexed:end !== undefined};
}

function covered(whole:SourceText, part:SourceText) {
  return whole.indexed && whole.kind === part.kind && whole.start <= part.start && whole.end >= part.end;
}

/** An index can cover several raw records returned by an older or temporarily
 * unavailable owner. Record ranges decide which copy survives, even if the
 * cursor landed in the middle of the growing message. */
function reconcileHistoryText(old: CachedHistoryPage[], page: HistoryPage, direction: 'older' | 'newer') {
  const retired = new Set<HistoryEntry>(), shadowed = new Set<HistoryEntry>();
  const all = old.flatMap(part => part.entries);
  const indexed = (entry:HistoryEntry) => entry.source_end !== undefined || !!entry.message;
  if (page.entries.some(indexed) || all.some(indexed)) {
    const previous = all.map(sourceText).filter((value): value is SourceText => !!value);
    let left = 0;
    for (const entry of page.entries) {
      const incoming = sourceText(entry);
      if (!incoming) continue;
      while (left < previous.length && previous[left].end <= incoming.start) left++;
      for (let j = left; j < previous.length && previous[j].start < incoming.end; j++) {
        const retained = previous[j];
        const replace = covered(incoming,retained), keep = covered(retained,incoming);
        if (replace && (!keep || direction === 'newer')) retired.add(retained.entry);
        else if (keep) shadowed.add(incoming.entry);
      }
    }
  }
  // Opaque keys can also refresh an older source without byte coverage.
  const last = old.at(-1)?.entries.at(-1), first = page.entries[0];
  if (direction === 'newer' && last && first?.key === last.key && !shadowed.has(first)) retired.add(last);

  const source: CachedHistoryPage[] = direction === 'older' ? [page,...old] : [...old,page];
  if (!retired.size && !shadowed.size) return source;
  const pages: CachedHistoryPage[] = [];
  for (const original of source) {
    const removed = original === page ? shadowed : retired;
    const entries = original.entries.filter(entry => !removed.has(entry));
    if (entries.length === original.entries.length) { pages.push(original); continue; }
    if (!entries.length && !original.references.length) continue;
    const {checkpoints:prior, ...wire} = original;
    const keys = new Set(entries.map(entry => entry.key));
    const checkpoints = prior?.map(c => ({...c, entries:c.entries.filter(key => keys.has(key))}))
      .filter(c => c.entries.length);
    // Old cursor/header overhead disappears along with superseded revisions.
    const retained = {...wire, entries};
    const encoded_bytes = new TextEncoder().encode(JSON.stringify(retained)).length;
    pages.push({...retained, encoded_bytes, checkpoints});
  }
  const firstPage = pages[0], lastPage = pages.at(-1);
  if (firstPage && firstPage.older !== source[0].older) pages[0] = {...firstPage, older:source[0].older};
  if (lastPage && lastPage.newer !== source.at(-1)!.newer)
    pages[pages.length - 1] = {...pages.at(-1)!, newer:source.at(-1)!.newer};
  return pages;
}
/** Admit a bounded wire page before folding or rendering any of its entries. */
export function receiveHistoryPage(window: HistoryWindow, page: HistoryPage, direction: HistoryDirection,requestedCursor?:string|null): HistoryWindow {
  if (!Number.isSafeInteger(page.encoded_bytes) || page.encoded_bytes < 0 || page.encoded_bytes > PAGE_BYTES
    || page.entries.length > 128 || page.references.length > 256)
    throw new Error('History page exceeds its declared budget');
  if (direction === 'tail' || page.reset) {
    return { pages: [page], older: page.older, newer: page.newer, latest: !page.has_more };
  }
  if (!pageHasContent(page)) {
    const next = { ...window, older: direction === 'older' ? page.older : window.older,
      newer: direction === 'newer' ? page.newer : window.newer,
      latest: direction === 'newer' ? !page.has_more : window.latest };
    return next.older === window.older && next.newer === window.newer && next.latest === window.latest ? window : next;
  }
  let pages = reconcileHistoryText(window.pages, page, direction);
  // A growing, unfinished record replaces its previous reference-only page.
  // Preserve the original backward cursor while updating the pending range.
  if (direction === 'newer' && page.entries.length === 0 && window.pages.length) {
    const last = window.pages.at(-1)!;
    const keys = new Set(page.references.map(referenceKey));
    if (last.entries.length === 0 && last.references.length > 0 && last.references.every(reference => keys.has(referenceKey(reference)))) {
      pages = [...window.pages.slice(0, -1), { ...page, older: last.older }];
    }
  }
  const connected=requestedCursor!==undefined&&requestedCursor===(direction==='older'?window.older:window.newer);
  pages=packHistoryPages(pages,connected?direction:undefined);
  let evictedNewer = false;
  let evictedOlder = false;
  while (pages.length > 1 && exceedsBudget(pages)) {
    if (direction === 'older') {
      pages.pop();
      evictedNewer = true;
    }
    else {
      pages.shift();
      evictedOlder = true;
    }
  }
  return { pages, older: direction === 'older' ? page.older : evictedOlder ? pages[0]?.older ?? null : window.older,
    newer: direction === 'newer' ? page.newer : evictedNewer ? pages.at(-1)?.newer ?? null : window.newer,
    latest: direction === 'older' ? window.latest && !evictedNewer : !page.has_more };
}
export function historyEntries(window: HistoryWindow): HistoryEntry[] {
  const entries = new Map<string, HistoryEntry>();
  for (const page of window.pages)
    for (const entry of page.entries)
      entries.set(entry.key, entry);
  return [...entries.values()];
}
export function historyReferences(window: HistoryWindow): HistoryRecordRef[] {
  const references = new Map<string, HistoryRecordRef>();
  const hidden = window.pages.flatMap(historyHiddenRanges);
  for (const page of window.pages)
    for (const reference of historyDisplayPage(page,hidden).references)
      references.set(referenceKey(reference), reference);
  const parsed = historyEntries(window).flatMap(entry => entry.record ? [entry.record] : []);
  return [...references.values()].filter(reference => !parsed.some(record =>
    record.missing_start === false && record.missing_end === false
      && record.start <= reference.start && record.end >= reference.end
      && (reference.item === null || record.item === reference.item)))
    .sort((a, b) => a.start - b.start);
}
