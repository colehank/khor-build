import {useHistoryForeground} from './use-history-foreground';
import {useEffect,useMemo,useState} from 'react';
import {historyApi} from '@/lib/history-api';
import {toolPosition,toolPositionKey,toolReferences} from '@/lib/history-tools';
import type {HistoryTool} from '@/gen/bindings/HistoryTool';
import type {HistoryItem} from '@/lib/history-paint';
/** Metadata has its own leases and never blocks the visible transcript. */
export function useHistoryTools(id:string,binding:string|null|undefined,snapshot:string|undefined|null,epoch:number,items:readonly {who:string;historyRecords?:HistoryItem['historyRecords']}[]){
 const visible=useHistoryForeground();
 const owner=JSON.stringify([id,binding,epoch,snapshot]);
 const positions=useMemo(()=>items.flatMap(item=>item.who==='tool'&&item.historyRecords?.length?[toolReferences(item as HistoryItem).at(-1)!].filter(Boolean):[]),[items]);
 const selection=positions.map(ref=>toolPositionKey(toolPosition(ref))).join(';');
 const [state,setState]=useState<{owner:string;tools:ReadonlyMap<string,HistoryTool>;unsupported?:boolean}>({owner,tools:new Map()});
 useEffect(()=>{
  if(!visible||!binding||!snapshot||!positions.length)return;
  const source=historyApi(id,binding),stop=new AbortController();
  const prior=state.owner===owner?state.tools:new Map<string,HistoryTool>();
  if(state.owner===owner&&state.unsupported)return;
  const missing=positions.filter(ref=>!prior.has(toolPositionKey(toolPosition(ref))));
  void(async()=>{
   const tools=new Map(prior);
   for(let offset=0;offset<missing.length;offset+=128){
    const answer=await source.activity(snapshot,{kind:'locate',positions:missing.slice(offset,offset+128).map(toolPosition)},stop.signal);
    if(stop.signal.aborted)return;
    if(!answer||answer.read.state!=='ready'){setState({owner,tools,unsupported:true});return;}
    for(const tool of answer.tools)tools.set(toolPositionKey(tool.summary.selected),tool);
   }
   const retained=new Set(positions.map(ref=>toolPositionKey(toolPosition(ref))));
   setState({owner,tools:new Map([...tools].filter(([key])=>retained.has(key)))});
  })().catch(()=>{if(!stop.signal.aborted)setState({owner,tools:prior,unsupported:true});}).finally(()=>{void source.dispose()});
  return()=>{stop.abort();void source.dispose()};
  // The selected keys are bounded by the visible history admission budget.
  // state is captured only as the starting metadata cache for this selection.
 },[owner,selection,id,binding,snapshot,visible]);
 return state.owner===owner?state.tools:new Map<string,HistoryTool>();
}
