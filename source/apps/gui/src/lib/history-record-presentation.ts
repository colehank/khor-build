import type {HistoryRecordRef} from '@/gen/bindings/HistoryRecordRef';
import { HISTORY_CACHE_LIMITS } from './history-window';
import type {historySource} from './history-source';
import {completeHistoryRecord} from './history-export';
import {projectRecord,recordSegments} from './history-find-record';
import {recordString,recordStringChunks,limitedToolOutput} from './history-record-text';
import {HistoryPreviewLimit,HistoryReadError,HistoryRecordBoundaryError} from './history-record-error';
import {reserveHistoryRecordBytes} from './history-record-budget';
import {paintHistory,type HistoryItem} from './history-paint';
export {historyRecordFailure} from './history-record-error';

type Source=Pick<ReturnType<typeof historySource>,'page'|'record'|'project'>;
const utf8=new TextEncoder();
/** Hydrate only fields selected by the canonical parser, never vendor JSON.
 * A mounted reader keeps one semantic record. Media has its own bounded
 * budget; a long text can explicitly request a larger bounded preview. */
export async function presentHistoryRecord(source:Source,reference:HistoryRecordRef,signal:AbortSignal,textLimit=1024*1024,onEmpty?:(record:HistoryRecordRef)=>void,toolSummaries=false,mediaOnly=false){
 const check=()=>{if(signal.aborted)throw new Error('已取消读取');};
 check();
 // Keep transport failures distinct from malformed bytes and parser limits.
 async function read<T>(request: () => Promise<T | null>): Promise<T> {
  let value: T | null;
  try { value=await request(); }
  catch(cause){ check(); throw new HistoryReadError('History source request failed',{cause}); }
  check();
  if(value===null)throw new HistoryReadError('History source closed');
  return value;
 }
 const io:Source={
  page:(...args)=>read(()=>source.page(...args)),
  record:(...args)=>read(()=>source.record(...args)),
  project:(...args)=>read(()=>source.project(...args)),
 };
 const ref=await completeHistoryRecord(io,reference,signal).catch(cause=>{
  check();if(cause instanceof HistoryReadError)throw cause;
  // The exporter requires this same complete byte range.
  throw new HistoryRecordBoundaryError('Original record boundaries could not be established',{cause});
 });check();
 const buffered=mediaOnly&&ref.end-ref.start<=8*1024*1024;
 const release=buffered?reserveHistoryRecordBytes(ref.end-ref.start):undefined;
 try{
 const prepared=await projectRecord(ref,ref.cursor,{
  record:(cursor,from)=>{check();return io.record(cursor,from,signal);},
  project:(cursor,start,end,scaffold)=>{check();return io.project(cursor,start,end,scaffold,signal);},
 },'preview',buffered);check();
 if(!prepared||!prepared.projected.complete)throw new Error('这段内容暂无法展开，可导出原始记录');
 const entries=ref.item===null?prepared.projected.entries:prepared.projected.entries.filter(entry=>entry.key===`projection:${ref.item}`);
 if(!entries.length&&prepared.projected.entries.length&&ref.item!==null)throw new Error('这段记录没有可显示的内容');
 const expand=async function*(text:string){
  const parts=recordSegments(text,prepared.scaffold.strings);
  if(!parts)throw new Error('内容来源无法确认');
  for(const part of parts){
   if('text' in part){yield*part.text;continue;}
   for await(const char of recordString(part.range,prepared.read,prepared.account)){
    check();yield*part.escaped?JSON.stringify(char).slice(1,-1):char;
   }
  }
 };
 let retained=0;
 const restore=async(value:unknown,media=false,depth=0):Promise<unknown>=>{
  check();if(depth>128)throw new HistoryPreviewLimit('内容层级过深');
  if(typeof value==='string'){
   let parts=recordSegments(value,prepared.scaffold.strings);
   const prefixes=new Map<string,string>();
   if(!parts&&media){
    // The ACP image normalizer removes a data-URL header from `data`.
    // Keep this one exact, validated header transform on binary fields only.
    const ranges=prepared.scaffold.strings.map(range=>{
     const header=/^data:image\/[A-Za-z0-9.+-]+;base64,/.exec(range.prefix)?.[0];
     if(!header)return range;prefixes.set(range.marker,header);return{...range,prefix:range.prefix.slice(header.length)};
    });
    parts=recordSegments(value,ranges);
   }
   if(!parts)throw new Error('内容来源无法确认');
   let result='',size=0;
   const add=(text:string)=>{
    const bytes=utf8.encode(text).length;size+=bytes;retained+=bytes;
    if(size>(media?24*1024*1024:textLimit)||retained>32*1024*1024)throw new HistoryPreviewLimit('内容超过预览范围');
    result+=text;
   };
   for(const part of parts){
    if('text' in part){add(part.text);continue;}
    let chunk='',prefix=prefixes.get(part.range.marker)??'';
    for await(let text of recordStringChunks(part.range,prepared.read,prepared.account)){
     check();
     if(prefix){const length=Math.min(text.length,prefix.length);if(text.slice(0,length)!==prefix.slice(0,length))throw new Error('图片来源已变化');text=text.slice(length);prefix=prefix.slice(length);}
     chunk+=part.escaped?JSON.stringify(text).slice(1,-1):text;
     if(chunk.length>=4096){add(chunk);chunk='';}
    }
    if(prefix)throw new Error('图片来源不完整');
    if(chunk)add(chunk);
   }
   return result;
  }
  if(Array.isArray(value)){const out=[];for(const child of value)out.push(await restore(child,media,depth+1));return out;}
  if(value&&typeof value==='object'){
   const out:Record<string,unknown>={};
   for(const [key,child] of Object.entries(value))out[key]=await restore(child,media||key==='data'||key==='blob',depth+1);
   return out;
  }
  return value;
 };
 const items:HistoryItem[]=[];
 for(const item of paintHistory(entries)){
  if(toolSummaries&&item.who==='tool'){
   const ordinal=Number(item.historyEntries[0]?.split(':')[1]);
   const thin={...item,raw:null,out:null,diff:null,diffs:[],patches:[],media:[],deferred:true,sourceRecords:[{...ref,item:Number.isSafeInteger(ordinal)?ordinal:ref.item}]};
   items.push(await restore(thin) as HistoryItem);continue;
  }
  if(mediaOnly&&item.who==='tool'){items.push(await restore({...item,raw:null,out:null,diff:null,diffs:[],patches:[]}) as HistoryItem);continue;}
  const policy=prepared.projected.transforms.find(fact=>fact.kind==='tool_output'&&fact.item===Number(item.historyKey.split(':')[1]));
  const bounded=item.who==='tool'&&item.out!==null&&policy?.kind==='tool_output'
    ?{...item,out:await limitedToolOutput(expand(item.out),policy.max_bytes,policy.suffix)}:item;
  items.push(await restore(bounded) as HistoryItem);
 }
 check();
 if (!items.length) onEmpty?.(ref);
 return items;
 }finally{release?.()}
}

/** Keep only facts about verified, complete records. The reader recreates
 * this cache on replacement. A different item slot can carry visible data. */
export function emptyHistoryRecords() {
  const records: Pick<HistoryRecordRef,"start"|"end"|"item">[] = [];
  const has = (ref: HistoryRecordRef) => records.some(record => record.start <= ref.start && ref.end <= record.end
    && (record.item === null || record.item === ref.item)
    && (ref.missing_start || record.start === ref.start) && (ref.missing_end || record.end === ref.end));
  return { has, remember(record: HistoryRecordRef) {
    if (record.missing_start || record.missing_end || has(record)) return;
    records.push({ start: record.start, end: record.end, item: record.item });
    if (records.length > HISTORY_CACHE_LIMITS.entries) records.shift();
  }};
}

/** Adjacent windows can contain overlapping slices of one JSONL record.
 * Keep an actual source cursor as its representative, never invent a cursor
 * spanning the union. Distinct parser slots still need separate projections. */
export function historyRecordSlots<T extends {historyRecords?:{record:HistoryRecordRef|null}[]}>(items:T[],references:HistoryRecordRef[]){
 const slots:HistoryRecordRef[][]=Array.from({length:items.length+1},()=>[]);
 const groups:{ref:HistoryRecordRef;end:number;missingEnd:boolean}[]=[];
 const lastByItem = new Map<HistoryRecordRef['item'], typeof groups[number]>();
 for(const ref of references){
  const prior = lastByItem.get(ref.item);
  if(prior && (ref.start < prior.end || (ref.start === prior.end && prior.missingEnd && ref.missing_start))){
   if (!ref.missing_start && !ref.missing_end) prior.ref=ref;
   if (ref.end >= prior.end) {prior.end=ref.end; prior.missingEnd=ref.missing_end;}
   continue;
  }
  const group={ref,end:ref.end,missingEnd:ref.missing_end};
  groups.push(group);lastByItem.set(ref.item,group);
 }
 for(const {ref:reference,end} of groups){
  const index=items.findIndex(item=>{
   const record=item.historyRecords?.find(part=>part.record)?.record;
   return record?record.start>=end||(record.start===reference.start&&record.end===end
    &&(reference.item===null||record.item===null||record.item>reference.item)):!item.historyRecords;
  });
  slots[index<0?items.length:index].push(reference);
 }
 return slots;
}
