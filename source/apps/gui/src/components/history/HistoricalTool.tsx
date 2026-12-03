import {useHistoryForeground} from '@/hooks/use-history-foreground';
import {useEffect,useState,type ReactNode} from 'react';
import type {AcpTool} from '@/lib/acp-view';
import type {HistoryRecordRef} from '@/gen/bindings/HistoryRecordRef';
import type {HistoryExportControl} from '@/hooks/use-history-export';
import {historyApi} from '@/lib/history-api';
import {historyToolCache,readHistoricalTool} from '@/lib/history-tools';
import {retainHistoryRecord} from '@/lib/history-record-budget';
import {historyRecordFailure} from '@/lib/history-record-presentation';
import {AgentTool} from '@/components/ai-elements/agent';
import {Button} from '@/components/ui/button';
import {gui} from '@/gen/catalog';

export function HistoricalTool({id,binding,tool,references=[],open,onOpenChange,onOpenFile,exporter,active=false}:{
 active?:boolean;id:string;binding:string;tool:AcpTool;references?:HistoryRecordRef[];open:boolean;onOpenChange:(open:boolean)=>void;onOpenFile:(path:string)=>void;exporter?:HistoryExportControl;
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
 let content:ReactNode;
 if(open&&!current?.tool){
  const error=current?.error,reference=references.at(-1);
  content=<p role="status" className="text-caption text-muted-foreground">{!error?gui.history_loading:error==='read'?gui.history_read_failed:error==='limit'?gui.history_record_preview_limit:gui.history_record_unsupported}
   {error==='read'&&<Button size="sm" variant="ghost" onClick={()=>retry(value=>value+1)}>{gui.region_retry}</Button>}
   {error&&error!=='read'&&reference&&exporter?.available&&<Button size="sm" variant="ghost" disabled={exporter.busy} onClick={()=>exporter.run(reference)}>{gui.history_export}</Button>}
  </p>;
 }
 return <AgentTool tool={current?.tool??{...tool,deferred:tool.deferred??true}} active={active} open={open} onOpenChange={onOpenChange} onOpenFile={onOpenFile}>{content}</AgentTool>;
}
