import {historyMessageCache} from './history-message-cache';
import {readPerformance} from './read-performance';
import type { HistoryPage } from '@/gen/bindings/HistoryPage';

// Shared across readers: revisiting a window must not multiply the memory
// budget by the number of open sessions. Raw detail remains source-backed.
const LIMIT = 8 * 1024 * 1024;
const MAX_PAGES = 128;
const retained = new Map<string, HistoryPage>();
const references = new Map<HistoryPage,number>();
let bytes = 0, serial = 0;
function remove(key: string) {
  const page = retained.get(key);
  if (page) {
    const count=references.get(page)!-1;
    if(count)references.set(page,count);else{references.delete(page);bytes-=page.encoded_bytes;}
    retained.delete(key);
  }
}
const gauge=()=>readPerformance('cache.size',{bytes,count:retained.size});
export function clearHistoryPageCache(){historyMessageCache.clear();for(const key of retained.keys())remove(key);gauge();}
export function historyPageCache(scope?:string) {
  const admitted = historyMessageCache.generation;
  const owner = scope===undefined?`reader:${++serial}/`:`source:${scope.length}:${scope}/`;
  return {
    get(request: string) {
      if (admitted !== historyMessageCache.generation) return undefined;
      const key = owner + request, page = retained.get(key);
      if (page) { retained.delete(key); retained.set(key, page); }
      gauge();
      readPerformance(page?'cache.hit':'cache.miss',page?{bytes:page.encoded_bytes}:{});
      return page;
    },
    set(request: string, page: HistoryPage) {
      if (admitted !== historyMessageCache.generation) return;
      if (page.reset || page.indexing || (!page.entries.length&&!page.references.length)) return;
      const key = owner + request;
      remove(key); retained.set(key, page);
      const count=references.get(page)??0;
      references.set(page,count+1);if(!count)bytes+=page.encoded_bytes;
      while (bytes > LIMIT || retained.size > MAX_PAGES){readPerformance('cache.evict');remove(retained.keys().next().value!);}
      gauge();
    },
    clear() { if(admitted!==historyMessageCache.generation)return;for (const key of retained.keys()) if (key.startsWith(owner)) remove(key);gauge(); },
    release(){if(scope===undefined)this.clear();},
  };
}
