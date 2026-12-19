import {useHistoryForeground} from './use-history-foreground';
import {useEffect,useMemo,useState} from 'react';
import {retryableHistoryRead,historyReadAuthorityChanged} from '@/lib/history-read-retry';
import {historyApi} from '@/lib/history-api';
import {toolPosition,toolPositionKey,toolReferences} from '@/lib/history-tools';
import type {HistoryTool} from '@/gen/bindings/HistoryTool';
import type {HistoryItem} from '@/lib/history-paint';
// An absent index is still a stable dependency of the transcript projection.
const noTools: ReadonlyMap<string,HistoryTool> = new Map();

/** Metadata has its own leases and never blocks the visible transcript. */
export function useHistoryTools(id:string,binding:string|null|undefined,snapshot:string|undefined|null,epoch:number,items:readonly {who:string;historyRecords?:HistoryItem['historyRecords']}[],sourceBytes=0){
 const [recovery,setRecovery]=useState<{owner:string;attempt:number}>({owner:'',attempt:0});
 const visible=useHistoryForeground(),owner=JSON.stringify([id,binding,epoch]);
 const positions=useMemo(()=>items.flatMap(item=>item.who==='tool'&&item.historyRecords?.length?[toolReferences(item as HistoryItem).at(-1)!].filter(Boolean):[]),[items]);
 const selection=useMemo(()=>positions.map(ref=>toolPositionKey(toolPosition(ref))).join(';'),[positions]);
 const [state,setState]=useState<{owner:string;snapshot?:string|null;selection?:string;sourceBytes:number;tools:ReadonlyMap<string,HistoryTool>;unsupported?:boolean;failed?:boolean}>({owner,sourceBytes,tools:new Map()});
 const reusable=state.owner===owner&&(state.snapshot===snapshot||state.sourceBytes>0&&sourceBytes>=state.sourceBytes);
 useEffect(()=>{
  if(!visible||!binding||!snapshot||!positions.length)return;
  if(state.owner===owner&&state.snapshot===snapshot&&state.unsupported)return;
  const source=historyApi(id,binding),stop=new AbortController();
  const recoveryAttempt=recovery.owner===owner?recovery.attempt:0;
  let recoveryTimer:number|undefined;
  const prior=reusable?state.tools:noTools;
  const missing=state.snapshot===snapshot?positions.filter(ref=>!prior.has(toolPositionKey(toolPosition(ref)))):positions;
  const pause=(ms:number)=>new Promise<void>(resolve=>{const done=()=>{window.clearTimeout(timer);stop.signal.removeEventListener('abort',done);resolve()},timer=window.setTimeout(done,ms);stop.signal.addEventListener('abort',done,{once:true})});
  void(async()=>{
   for(let attempt=0;attempt<(recoveryAttempt?1:3)&&!stop.signal.aborted;attempt++){
    try{
     const tools=new Map(prior);
     for(let offset=0;offset<missing.length;offset+=128){
      const answer=await source.activity(snapshot,{kind:'locate',positions:missing.slice(offset,offset+128).map(toolPosition)},stop.signal);
      if(stop.signal.aborted)return;
      if(!answer||answer.read.state==='unsupported'){setState({owner,snapshot,selection,sourceBytes,tools:new Map(),unsupported:true});return;}
      if(answer.read.state!=='ready')throw new Error('Activity source changed');
      for(const tool of answer.tools)tools.set(toolPositionKey(tool.summary.selected),tool);
     }
     const retained=new Set(positions.map(ref=>toolPositionKey(toolPosition(ref))));
     setState({owner,snapshot,selection,sourceBytes,tools:new Map([...tools].filter(([key])=>retained.has(key)))});
     return;
    }catch(error){
     if(stop.signal.aborted)return;
     if(historyReadAuthorityChanged(error)){window.dispatchEvent(new Event('khor:read-authority-changed'));return;}
     if(!recoveryAttempt&&attempt<2&&retryableHistoryRead(error)){await pause(250*2**attempt);continue;}
     // Keep verified facts visible, mark the range partial, and recover while
     // foregrounded. Persistent faults have a bounded low-rate probe.
     setState({owner,snapshot,selection,sourceBytes,tools:prior,failed:true});
     if(retryableHistoryRead(error))recoveryTimer=window.setTimeout(()=>setRecovery({owner,attempt:recoveryAttempt+1}),Math.min(30_000,5000*2**Math.min(recoveryAttempt,3)));
     return;
    }
   }
  })().finally(()=>{void source.dispose()});
  return()=>{stop.abort();window.clearTimeout(recoveryTimer);void source.dispose()};
  // Selection is bounded by history admission. Retain facts only across source
  // growth, never a replacement/rewind. Refreshing does not flash a partial count.
 },[owner,selection,id,binding,snapshot,visible,sourceBytes,recovery]);
 // A fresh lookup has no verified count yet. Keep known groups during growth,
 // and expose the labelled page count only once the lookup has settled.
 const current=state.owner===owner&&state.snapshot===snapshot;
 const settled=current&&(state.unsupported===true||state.selection===selection);
 const pending=!!binding&&!!snapshot&&positions.length>0&&!settled;
 const unavailable=positions.length===0||!snapshot||settled&&(state.unsupported===true||state.failed===true);
 return {tools:reusable?state.tools:noTools,unavailable,pending};
}
