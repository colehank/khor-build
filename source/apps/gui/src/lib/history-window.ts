import type { HistoryPage } from '@/gen/bindings/HistoryPage';
import type { HistoryEntry } from '@/gen/bindings/HistoryEntry';
import type { HistoryRecordRef } from '@/gen/bindings/HistoryRecordRef';
export const HISTORY_CACHE_LIMITS = { pages: 8, entries: 512, bytes: 2 * 1024 * 1024 } as const;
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
/** Admit a bounded wire page before folding or rendering any of its entries. */
export function receiveHistoryPage(window: HistoryWindow, page: HistoryPage, direction: HistoryDirection,requestedCursor?:string|null): HistoryWindow {
  if (!Number.isSafeInteger(page.encoded_bytes) || page.encoded_bytes < 0 || page.encoded_bytes > PAGE_BYTES
    || page.entries.length > 128 || page.references.length > 256)
    throw new Error('History page exceeds its declared budget');
  if (direction === 'tail' || page.reset) {
    return { pages: [page], older: page.older, newer: page.newer, latest: !page.has_more };
  }
  if (!pageHasContent(page)) {
    return { ...window, older: direction === 'older' ? page.older : window.older,
      newer: direction === 'newer' ? page.newer : window.newer,
      latest: direction === 'newer' ? !page.has_more : window.latest };
  }
  let pages = direction === 'older' ? [page, ...window.pages] : [...window.pages, page];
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
  for (const page of window.pages)
    for (const reference of page.references)
      references.set(referenceKey(reference), reference);
  const parsed = historyEntries(window).flatMap(entry => entry.record ? [entry.record] : []);
  return [...references.values()].filter(reference => !parsed.some(record =>
    record.missing_start === false && record.missing_end === false
      && record.start <= reference.start && record.end >= reference.end
      && (reference.item === null || record.item === reference.item)))
    .sort((a, b) => a.start - b.start);
}
