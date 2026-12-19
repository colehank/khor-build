import { beginHistoryRequest, cancelHistoryRequest, fetchHistorySeek, fetchHistoryTurns, fetchHistoryActivity, fetchHistoryPage, fetchHistoryRecord, fetchHistoryProjection } from '@/api';
import { historySource } from './history-source';

/** Each mounted reader/search owns an instance; all use the same transport
 * and cancellation protocol rather than sharing another view's leases. */
export function historyApi(id: string, binding: string,toolSummaries=false) {
  return Object.assign(historySource(id, {
    begin: () => beginHistoryRequest(id, binding),
    cancel: key => cancelHistoryRequest(id, binding, key),
    seek: (view, key, cursor, fraction) => fetchHistorySeek(view, binding, key, cursor, fraction),
    turns: (view, key, cursor, before) => fetchHistoryTurns(view, binding, key, cursor, before),
    page: (view, key, cursor, newer) => fetchHistoryPage(view, binding, key, cursor, newer,toolSummaries),
    activity:(view,key,cursor,query)=>fetchHistoryActivity(view,binding,key,cursor,query),
    record: (view, key, cursor, from) => fetchHistoryRecord(view, binding, key, cursor, from),
    project: (view, key, cursor, start, end, scaffold) => fetchHistoryProjection(view, binding, key, cursor, start, end, scaffold),
  }),{cacheKey:JSON.stringify([id,binding,toolSummaries])});
}
