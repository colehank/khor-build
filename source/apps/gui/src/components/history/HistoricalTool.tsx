import {useHistoryForeground} from '@/hooks/use-history-foreground';
import {useEffect,useState} from 'react';
import type {AcpTool} from '@/lib/acp-view';
import type {HistoryRecordRef} from '@/gen/bindings/HistoryRecordRef';
import {historyApi} from '@/lib/history-api';
import {historyToolCache,readHistoricalTool} from '@/lib/history-tools';
import {retainHistoryRecord} from '@/lib/history-record-budget';
import {historyRecordFailure} from '@/lib/history-record-presentation';
import {AgentTool} from '@/components/ai-elements/agent';
import {HistoryRecordStatus} from './HistoryRecordStatus';

export function HistoricalTool({id,binding,tool,references=[],open,onOpenChange,onOpenFile,active=false}:{
 active?:boolean;id:string;binding:string;tool:AcpTool;references?:HistoryRecordRef[];open:boolean;onOpenChange:(open:boolean)=>void;onOpenFile:(path:string)=>void;
}){
 const visible=useHistoryForeground();
 const key=JSON.stringify([id,binding,tool.sourceTool?.cursor??references.map(ref=>ref.cursor),tool.id]);
 const [result,setResult]=useState<{key:string;tool?:AcpTool;error?:ReturnType<typeof historyRecordFailure>}>();
 const [attempt,retry]=useState(0);
 useEffect(()=>{
  if(!open||!visible)return;
  const stop=new AbortController(),source=historyApi(id,binding);let release:(()=>void)|undefined;
  const remember=(body:AcpTool)=>{release=retainHistoryRecord(body);historyToolCache.set(key,body);setResult({key,tool:body});};
  const cached=historyToolCache.get(key);
  if(cached){try{remember(cached)}catch(error){setResult({key,error:historyRecordFailure(error)})}}
  else void readHistoricalTool(source,tool,references,stop.signal).then(body=>{if(!stop.signal.aborted)remember(body)}).catch(error=>{if(!stop.signal.aborted)setResult({key,error:historyRecordFailure(error)})});
  return()=>{stop.abort();release?.();setResult(undefined);void source.dispose()};
 },[id,binding,key,open,attempt,visible]);
 const current=result?.key===key?result:undefined;
 const content=open&&!current?.tool
  ? <HistoryRecordStatus error={current?.error} onRetry={()=>retry(value=>value+1)}/>
  : undefined;
 return <AgentTool tool={current?.tool??{...tool,deferred:tool.deferred??true}} active={active} open={open} onOpenChange={onOpenChange} onOpenFile={onOpenFile}>{content}</AgentTool>;
}
