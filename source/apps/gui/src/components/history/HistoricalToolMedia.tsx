import {useEffect,useRef,useState} from 'react';
import type {AcpResource,AcpTool} from '@/lib/acp-view';
import {historyApi} from '@/lib/history-api';
import {readHistoricalTool} from '@/lib/history-tools';
import {acquireHistoryMedia} from '@/lib/history-media';
import {historyRecordFailure} from '@/lib/history-record-presentation';
import {useHistoryForeground} from '@/hooks/use-history-foreground';
import {AgentResource} from '@/components/ai-elements/resource';
import {Button} from '@/components/ui/button';
import {gui} from '@/gen/catalog';

export function publicToolMedia(tool:AcpTool){return (tool.media??[]).filter(item=>!item.audience||item.audience.includes('user'));}
export function HistoricalToolMedia({id,binding,tool,onOpenFile,existing=[]}:{id:string;binding:string;tool:AcpTool;onOpenFile:(path:string)=>void;existing?:readonly AcpResource[]}){
 const host=useRef<HTMLDivElement>(null),[near,setNear]=useState(false),visible=useHistoryForeground();
 const key=JSON.stringify(['media',id,binding,tool.sourceTool?.selected_cursor??tool.sourceTool?.cursor,tool.sourceTool?.summary.media_revision??tool.sourceTool?.summary.position??tool.sourceRecords,tool.id]);
 const [state,setState]=useState<{key:string;tool?:AcpTool;error?:ReturnType<typeof historyRecordFailure>}>(),[attempt,retry]=useState(0);
 useEffect(()=>{if(!host.current)return;const observer=new IntersectionObserver(([entry])=>setNear(entry.isIntersecting),{root:host.current.closest('[data-chat-scroll]'),rootMargin:'100% 0%'});observer.observe(host.current);return()=>observer.disconnect()},[]);
 useEffect(()=>{
  if(!near||!visible)return;
  let active=true;setState(undefined);
  const lease=acquireHistoryMedia(key,async signal=>{
   const source=historyApi(id,binding);
   try{return await readHistoricalTool(source,tool,tool.sourceRecords??[],signal,true)}finally{void source.dispose()}
  });
  void lease.promise.then(body=>{if(active)setState({key,tool:body})}).catch(error=>{if(active)setState({key,error:historyRecordFailure(error)})});
  return()=>{active=false;lease.release();setState(undefined)};
 },[key,near,visible,attempt]);
 const current=state?.key===key?state:undefined;
 const media=current?.tool?publicToolMedia(current.tool).filter(item=>!existing.some(other=>item.uri&&item.uri===other.uri||item.data&&item.data===other.data)):undefined;
 return <div ref={host} data-chat-result-media className="flex min-w-0 flex-col gap-row py-in">
  {media?media.map((item,index)=><AgentResource key={index} item={item} onOpenFile={onOpenFile}/>):
   <div className="grid aspect-[4/3] w-full max-w-sm place-items-center rounded-md bg-fill text-caption text-muted-foreground" role="status">
    {current?.error?<span>{current.error==='read'?gui.history_read_failed:current.error==='limit'?gui.history_record_preview_limit:gui.history_record_unsupported}{current.error==='read'&&<Button size="sm" variant="ghost" onClick={()=>retry(x=>x+1)}>{gui.region_retry}</Button>}</span>:gui.history_loading}
   </div>}
 </div>;
}
