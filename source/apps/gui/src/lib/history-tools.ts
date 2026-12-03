import type {AcpTool} from './acp-view';
import type {HistoryItem} from './history-paint';
import type {HistoryTool} from '@/gen/bindings/HistoryTool';
import type {HistoryRecordRef} from '@/gen/bindings/HistoryRecordRef';
import type {ToolPosition} from '@/gen/bindings/ToolPosition';
import {presentHistoryRecord} from './history-record-presentation';
import {admitHistoryRecord} from './history-record-budget';
import type {historyApi} from './history-api';
export const toolPosition=(ref:HistoryRecordRef):ToolPosition=>({start:ref.start,end:ref.end,item:ref.item??0});
export const toolPositionKey=(ref:ToolPosition)=>`${ref.start}:${ref.end}:${ref.item}`;
export function summaryTool(sourceTool:HistoryTool):AcpTool&{who:'tool'}{
 const s=sourceTool.summary;return {who:'tool',id:s.id,title:s.title,kind:s.kind,status:s.status,raw:null,out:null,diff:null,where:[],deferred:s.detail,sourceTool};
}
export function historicalToolGroup(tools:readonly {sourceTool?:HistoryTool}[],contiguous=false){
 const known=tools.flatMap(tool=>tool.sourceTool?[tool.sourceTool]:[]);if(!known.length)return;
 const key=(tool:HistoryTool)=>toolPositionKey((contiguous?tool.summary.span:tool.summary.group).position);
 if(known.some(tool=>key(tool)!==key(known[0])))return;
 return known.reduce((latest,next)=>(contiguous?next.summary.span:next.summary.group).count>(contiguous?latest.summary.span:latest.summary.group).count?next:latest);
}
/** Merge the canonical parser's field-presence facts, not default nulls from an
 * independently projected update. Explicit empty content still clears output. */
export function mergeHistoryTool(previous:AcpTool,next:AcpTool):AcpTool{
 const change=next.toolChange;
 return {...previous,raw:next.raw??previous.raw,
  where:change?.locations?next.where:previous.where,
  out:change?.content||change?.output?next.out:previous.out,
  diff:change?.clear?null:next.diff??previous.diff,
  diffs:change?.clear?[]:next.diffs?.length?next.diffs:previous.diffs,
  patches:change?.output?next.patches:previous.patches,
  media:change?.content?next.media??[]:previous.media,
  commandAction:next.commandAction??previous.commandAction,
 };
}
export async function readHistoricalTool(source:ReturnType<typeof historyApi>,base:AcpTool,references:readonly HistoryRecordRef[],signal:AbortSignal){
 let descriptor=base.sourceTool;
 if(!descriptor&&references.length){
  try{const meta=await source.activity(references.at(-1)!.cursor,{kind:'locate',positions:[toolPosition(references.at(-1)!)]},signal);descriptor=meta?.tools.find(tool=>tool.summary.id===base.id);}catch{if(signal.aborted)throw new Error('cancelled');}
 }
 let result:AcpTool={...base,raw:null,out:null,diff:null,diffs:[],patches:[],media:[],deferred:false};
 const consume=async(ref:HistoryRecordRef)=>{
  const leave=await admitHistoryRecord(signal);
  try {for(const item of await presentHistoryRecord(source,ref,signal))if(item.who==='tool'&&item.id===base.id)result=mergeHistoryTool(result,item);}
  finally{leave();}
 };
 if(descriptor){
  let after:ToolPosition|null=null;
  const seen=new Set<string>();
  do{
   const page=await source.activity(descriptor.cursor,{kind:'records',call:descriptor.summary.position,after},signal);
   if(!page||page.read.state!=='ready')throw new Error('Tool source unavailable');
   for(const ref of page.records){const key=toolPositionKey(toolPosition(ref));if(seen.has(key))throw new Error('Tool record cursor did not advance');seen.add(key);await consume(ref);}
   if(!page.read.more)break;
   const next=page.read.records.at(-1);if(!next||after&&toolPositionKey(after)===toolPositionKey(next))throw new Error('Tool directory did not advance');after=next;
  }while(!signal.aborted);
  if(!seen.size)throw new Error('Tool records missing');
 }else{for(const ref of references)await consume(ref);if(!references.length)throw new Error('Tool source missing');}
 if(signal.aborted)throw new Error('cancelled');return result;
}
// Opened details never compete with the 4 MiB visible-history window. This
// shared revisit cache is deliberately smaller and populated only after clicks.
const details=new Map<string,{tool:AcpTool;bytes:number}>();let used=0;
export const historyToolCache={
 get(key:string){const item=details.get(key);if(item){details.delete(key);details.set(key,item);}return item?.tool;},
 set(key:string,tool:AcpTool){const value={...tool,sourceTool:undefined},bytes=JSON.stringify(value).length*2+key.length*2;if(bytes>2*1024*1024)return;
  const old=details.get(key);if(old){used-=old.bytes;details.delete(key);}details.set(key,{tool:value,bytes});used+=bytes;
  while(used>2*1024*1024||details.size>16){const first=details.keys().next().value!;used-=details.get(first)!.bytes;details.delete(first);}
 },
};
export function toolReferences(item:{historyRecords?:HistoryItem['historyRecords']}){return (item.historyRecords??[]).flatMap(part=>part.record?[part.record]:[]);}
