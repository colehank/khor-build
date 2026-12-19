import {useHistoryForeground} from './use-history-foreground';
import {useEffect,useMemo,useState} from 'react';
import type {HistoryRecordRef} from '@/gen/bindings/HistoryRecordRef';
import type {HistoryEntry} from '@/gen/bindings/HistoryEntry';
import type {HistoryTool} from '@/gen/bindings/HistoryTool';
import {historyApi} from '@/lib/history-api';
import {toolPosition,toolPositionKey} from '@/lib/history-tools';
import {HISTORY_CACHE_LIMITS} from '@/lib/history-window';
import type {projectHistory} from '@/lib/history-paint';
type Projection=ReturnType<typeof projectHistory>;
type Fact={handled:boolean;tools:HistoryTool[]};
/** Resolve verified tool and control records before falling back to a content preview. */
export function useHistoryToolRanges(id:string,binding:string|null,epoch:number,projection:Projection|undefined,snapshot:string|null|undefined,sourceBytes=0){
 const visible=useHistoryForeground();
 const references=projection?.references??[],owner=JSON.stringify([id,binding,epoch]);
 const selection=references.map(ref=>toolPositionKey(toolPosition(ref))).join(';');
 const [state,setState]=useState<{owner:string;snapshot?:string|null;sourceBytes:number;facts:ReadonlyMap<string,Fact>}>({owner,sourceBytes,facts:new Map()});
 const reusable=state.owner===owner&&(state.snapshot===snapshot||state.sourceBytes>0&&sourceBytes>=state.sourceBytes);
 useEffect(()=>{
  if(!visible||!binding||!snapshot||!references.length)return;
  const source=historyApi(id,binding),stop=new AbortController(),facts=new Map(reusable?[...state.facts].filter(([,fact])=>state.snapshot===snapshot||fact.handled):[]);
  void(async()=>{
   for(const ref of references){
    const key=toolPositionKey(toolPosition(ref));if(facts.has(key))continue;
    const page=await source.activity(snapshot,{kind:'ranges',positions:[toolPosition(ref)]},stop.signal);
    if(stop.signal.aborted)return;
    facts.set(key,{handled:!!page&&page.read.state==='ready'&&!page.read.more&&page.read.handled.some(p=>p.start<=ref.start&&p.end>=ref.end),tools:page?.tools??[]});
   }
   const keep=new Set(references.map(ref=>toolPositionKey(toolPosition(ref))));
   setState({owner,snapshot,sourceBytes,facts:new Map([...facts].filter(([key])=>keep.has(key)))});
  })().catch(()=>{}).finally(()=>{void source.dispose()});
  return()=>{stop.abort();void source.dispose()};
 },[owner,selection,binding,id,snapshot,visible,sourceBytes]);
 return useMemo(()=>{
  if(!projection||!reusable)return null;
  const refs:HistoryRecordRef[]=[],entries:(HistoryEntry&{tool_summary:HistoryTool})[]=[];
  let count=projection.entries.length;const seen=new Set(projection.entries.map(entry=>entry.key));
  for(const ref of references){
   const fact=state.facts.get(toolPositionKey(toolPosition(ref)));
   if(!fact?.handled||count+fact.tools.length>HISTORY_CACHE_LIMITS.entries){refs.push(ref);continue;}count+=fact.tools.length;
   for(const tool of fact.tools){const s=tool.summary,p=s.selected,key=`${p.start}:${p.item}`;if(seen.has(key))continue;seen.add(key);entries.push({key:`${p.start}:${p.item}`,record:{...p,cursor:tool.selected_cursor,missing_start:false,missing_end:false},starts_message:false,tool_deferred:s.detail,tool_summary:tool,frame:{kind:'note',update:{update:{sessionUpdate:'tool_call_update',toolCallId:s.id,title:s.title,kind:s.kind,status:s.status}}}});}
  }
  // A complete metadata range is handled even when it yielded no tool rows.
  if (!entries.length) return refs.length === references.length ? null : {entries:projection.entries,references:refs};
  return {entries:[...projection.entries,...entries].sort((a,b)=>(a.record?.start??0)-(b.record?.start??0)||(a.record?.item??0)-(b.record?.item??0)),references:refs};
 },[projection,state,owner,reusable]);
}
