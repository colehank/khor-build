import {useHistoryForeground} from './use-history-foreground';
import {useEffect,useMemo,useState} from 'react';
import {historyApi} from '@/lib/history-api';
import {toolPosition,toolPositionKey,toolReferences} from '@/lib/history-tools';
import type {HistoryTool} from '@/gen/bindings/HistoryTool';
import type {HistoryItem} from '@/lib/history-paint';
/** Metadata has its own leases and never blocks the visible transcript. */
export function useHistoryTools(id:string,binding:string|null|undefined,snapshot:string|undefined|null,epoch:number,items:readonly {who:string;historyRecords?:HistoryItem['historyRecords']}[],sourceBytes=0){
 const visible=useHistoryForeground(),owner=JSON.stringify([id,binding,epoch]);
 const positions=useMemo(()=>items.flatMap(item=>item.who==='tool'&&item.historyRecords?.length?[toolReferences(item as HistoryItem).at(-1)!].filter(Boolean):[]),[items]);
 const selection=positions.map(ref=>toolPositionKey(toolPosition(ref))).join(';');
 const [state,setState]=useState<{owner:string;snapshot?:string|null;sourceBytes:number;tools:ReadonlyMap<string,HistoryTool>;unsupported?:boolean}>({owner,sourceBytes,tools:new Map()});
 const reusable=state.owner===owner&&(state.snapshot===snapshot||state.sourceBytes>0&&sourceBytes>=state.sourceBytes);
 useEffect(()=>{
  if(!visible||!binding||!snapshot||!positions.length)return;
  if(state.owner===owner&&state.snapshot===snapshot&&state.unsupported)return;
  const source=historyApi(id,binding),stop=new AbortController();
  const prior=reusable?state.tools:new Map<string,HistoryTool>();
  const missing=state.snapshot===snapshot?positions.filter(ref=>!prior.has(toolPositionKey(toolPosition(ref)))):positions;
  const pause=(ms:number)=>new Promise<void>(resolve=>{const done=()=>{window.clearTimeout(timer);stop.signal.removeEventListener('abort',done);resolve()},timer=window.setTimeout(done,ms);stop.signal.addEventListener('abort',done,{once:true})});
  void(async()=>{
   for(let attempt=0;attempt<3&&!stop.signal.aborted;attempt++){
    try{
     const tools=new Map(prior);
     for(let offset=0;offset<missing.length;offset+=128){
      const answer=await source.activity(snapshot,{kind:'locate',positions:missing.slice(offset,offset+128).map(toolPosition)},stop.signal);
      if(stop.signal.aborted)return;
      if(!answer||answer.read.state==='unsupported'){setState({owner,snapshot,sourceBytes,tools:new Map(),unsupported:true});return;}
      if(answer.read.state!=='ready')throw new Error('Activity source changed');
      for(const tool of answer.tools)tools.set(toolPositionKey(tool.summary.selected),tool);
     }
     const retained=new Set(positions.map(ref=>toolPositionKey(toolPosition(ref))));
     setState({owner,snapshot,sourceBytes,tools:new Map([...tools].filter(([key])=>retained.has(key)))});
     return;
    }catch{if(!stop.signal.aborted&&attempt<2)await pause(250*2**attempt);}
   }
  })().finally(()=>{void source.dispose()});
  return()=>{stop.abort();void source.dispose()};
  // Selection is bounded by history admission. Retain facts only across source
  // growth, never a replacement/rewind. Refreshing does not flash a partial count.
 },[owner,selection,id,binding,snapshot,visible,sourceBytes]);
 return {tools:reusable?state.tools:new Map<string,HistoryTool>(),unavailable:reusable&&state.unsupported===true||positions.length===0};
}
