import {useEffect,useRef,useState} from 'react';
import type {AcpResource,AcpTool} from '@/lib/acp-view';
import {historyApi} from '@/lib/history-api';
import {readHistoricalTool} from '@/lib/history-tools';
import {retainHistoryRecord} from '@/lib/history-record-budget';
import {useHistoryForeground} from '@/hooks/use-history-foreground';
import {AgentResource} from '@/components/ai-elements/resource';
import {Button} from '@/components/ui/button';
import {gui} from '@/gen/catalog';

export function publicToolMedia(tool:AcpTool){return (tool.media??[]).filter(item=>!item.audience||item.audience.includes('user'));}
export function HistoricalToolMedia({id,binding,tool,onOpenFile,existing=[]}:{id:string;binding:string;tool:AcpTool;onOpenFile:(path:string)=>void;existing?:readonly AcpResource[]}){
 const host=useRef<HTMLDivElement>(null),[near,setNear]=useState(false),visible=useHistoryForeground();
 const key=JSON.stringify(['media',id,binding,tool.sourceTool?.summary.media_revision??tool.sourceTool?.summary.position??tool.sourceRecords,tool.id]);
 const [state,setState]=useState<{key:string;tool?:AcpTool;error?:boolean}>(),[attempt,retry]=useState(0);
 useEffect(()=>{if(!host.current)return;const observer=new IntersectionObserver(([entry])=>setNear(entry.isIntersecting),{root:host.current.closest('[data-chat-scroll]'),rootMargin:'100% 0%'});observer.observe(host.current);return()=>observer.disconnect()},[]);
 useEffect(()=>{
  if(!near||!visible)return;
  const stop=new AbortController(),source=historyApi(id,binding);let release:(()=>void)|undefined;
  const accept=(body:AcpTool)=>{release=retainHistoryRecord(body);setState({key,tool:body})};
  void readHistoricalTool(source,tool,tool.sourceRecords??[],stop.signal,true).then(body=>{if(!stop.signal.aborted)accept(body)}).catch(()=>{if(!stop.signal.aborted)setState({key,error:true})});
  return()=>{stop.abort();release?.();setState(undefined);void source.dispose()};
 },[key,near,visible,attempt]);
 const current=state?.key===key?state:state?.tool?{tool:state.tool,key}:undefined;
 const media=current?.tool?publicToolMedia(current.tool).filter(item=>!existing.some(other=>item.uri&&item.uri===other.uri||item.data&&item.data===other.data)):undefined;
 return <div ref={host} data-chat-result-media className="flex min-w-0 flex-col gap-row py-in">
  {media?media.map((item,index)=><AgentResource key={index} item={item} onOpenFile={onOpenFile}/>):
   <div className="grid aspect-[4/3] w-full max-w-sm place-items-center rounded-md bg-fill text-caption text-muted-foreground" role="status">
    {current?.error?<span>{gui.history_read_failed}<Button size="sm" variant="ghost" onClick={()=>retry(x=>x+1)}>{gui.region_retry}</Button></span>:gui.history_loading}
   </div>}
 </div>;
}
