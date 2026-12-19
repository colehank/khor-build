import {useHistoryForeground} from '@/hooks/use-history-foreground';
import {useEffect,useMemo,useRef,useState,type ReactNode} from 'react';
import type {AcpResource,AcpTool} from '@/lib/acp-view';
import type {HistoryTool} from '@/gen/bindings/HistoryTool';
import type {HistoryEntry} from '@/gen/bindings/HistoryEntry';
import type {HistoryPage} from '@/gen/bindings/HistoryPage';
import type {ToolPosition} from '@/gen/bindings/ToolPosition';
import {historyApi} from '@/lib/history-api';
import {historyReader,type HistoryReaderState} from '@/lib/history-reader';
import {historyEntries} from '@/lib/history-window';
import {historicalToolGroup,summaryTool,toolPositionKey} from '@/lib/history-tools';
import {useHistoryPrefetch} from '@/hooks/use-history-prefetch';
import {AgentActivityDisclosure} from '@/components/ai-elements/agent';
import {VirtualRows,useVirtualRows} from '@/components/VirtualRows';
import {HistoricalTool} from './HistoricalTool';
import {HistoricalToolMedia,publicToolMedia} from './HistoricalToolMedia';
import {AgentResource} from '@/components/ai-elements/resource';
import {Button} from '@/components/ui/button';
import {gui} from '@/gen/catalog';

type DirectoryEntry=HistoryEntry&{directoryTool:HistoryTool};
function ToolDirectory({id,binding,descriptor,contiguous,onOpenFile,openTools,active=false,mediaOnly=false,existing=[]}:{mediaOnly?:boolean;existing?:readonly AcpResource[];active?:boolean;id:string;binding:string;descriptor:HistoryTool;contiguous:boolean;onOpenFile:(path:string)=>void;openTools:ReadonlySet<string>}){
 const visible=useHistoryForeground();
 const host=useRef<HTMLDivElement|null>(null),root=useRef<HTMLElement|null>(null),reader=useRef<ReturnType<typeof historyReader>|null>(null),readingLatest=useRef(false);
 const [state,setState]=useState<HistoryReaderState|null>(null),[near,setNear]=useState(true);
 const [opened,setOpened]=useState<ReadonlySet<string>>(new Set(openTools));
 const epoch=JSON.stringify([id,binding,mediaOnly,mediaOnly?[descriptor.summary.group.media_count,descriptor.summary.group.media_revision]:descriptor.cursor,toolPositionKey((contiguous?descriptor.summary.span:descriptor.summary.group).position)]);
 useEffect(()=>{
  const source=historyApi(id,binding);let stopped=false;
  const group=(contiguous?descriptor.summary.span:descriptor.summary.group).position;
  const actor=historyReader({...source,cacheKey:JSON.stringify([source.cacheKey,'activity',descriptor.cursor,group,contiguous,mediaOnly]),page:async(cursor:string|null,newer=false,signal?:AbortSignal):Promise<HistoryPage|null>=>{
   const boundary:ToolPosition|null=cursor?JSON.parse(cursor):null;
   const backwards=!!boundary&&!newer;
   const page=await source.activity(descriptor.cursor,{kind:'tools',group,contiguous,backwards,after:boundary,...(mediaOnly?{media_only:true}:{})},signal);
   if(!page)return null;if(page.read.state!=='ready')throw new Error('Tool directory unavailable');
   const entries:DirectoryEntry[]=page.tools.map(directoryTool=>{const s=directoryTool.summary;return{key:toolPositionKey(s.position),starts_message:true,record:null,tool_deferred:s.detail,directoryTool,frame:{kind:'note',update:{update:{sessionUpdate:'tool_call',toolCallId:s.id,title:s.title,kind:s.kind,status:s.status}}}}});
   const first=entries[0]?.directoryTool.summary.position,last=entries.at(-1)?.directoryTool.summary.position;
   return{entries,references:[],older:backwards?(page.read.more&&first?JSON.stringify(first):null):(boundary&&first?JSON.stringify(first):null),newer:last?JSON.stringify(last):cursor??'null',has_more:backwards||page.read.more,reset:false,encoded_bytes:new TextEncoder().encode(JSON.stringify(entries)).length+256};
  }},next=>{if(!stopped){if(next.authorityChanged)window.dispatchEvent(new Event('khor:read-authority-changed'));setState(previous=>mediaOnly&&previous?.loaded&&!next.loaded&&!next.authorityChanged?previous:next)}},()=>true,{schedule:(run,delay)=>window.setTimeout(run,delay),cancel:timer=>window.clearTimeout(timer)},false);
  reader.current=actor;void actor.start();
  return()=>{stopped=true;if(reader.current===actor)reader.current=null;void actor.dispose()};
 },[epoch]);
 useEffect(()=>{if(!host.current)return;const observer=new IntersectionObserver(([entry])=>setNear(entry.isIntersecting),{root:root.current,rootMargin:'200% 0%'});observer.observe(host.current);return()=>observer.disconnect()},[epoch]);
 useEffect(()=>{if(visible)reader.current?.resume();else reader.current?.pause()},[visible,epoch]);
 const entries=useMemo(()=>state?historyEntries(state.window) as DirectoryEntry[]:[],[state?.window]);
 const rows=useVirtualRows(entries,item=>item.key,mediaOnly?320:68,{scrollSelector:'[data-chat-scroll]',follow:false,positioned:true,sharedScroll:true});
 const {waiting}=useHistoryPrefetch(root,near&&visible?state:null,(_preserve,current)=>!!reader.current?.older(current),current=>!!reader.current?.newer(current),readingLatest,
  ()=>({top:(rows.virtualizer.scrollOffset??0)-rows.virtualizer.options.scrollMargin,bottom:rows.virtualizer.getDistanceFromEnd(),firstRow:entries[0]?.key,lastRow:entries.at(-1)?.key}));
 return <div ref={node=>{host.current=node;root.current=node?.closest<HTMLElement>('[data-chat-scroll]')??null;}} data-history-tool-directory>
  {!state?.loaded&&!state?.error&&<p role="status" className="text-caption text-muted-foreground">{gui.history_loading}</p>}
  {!!state?.error&&<p role="status" className="text-caption text-muted-foreground">{gui.history_read_failed}<Button size="sm" variant="ghost" onClick={()=>{void reader.current?.retry()}}>{gui.region_retry}</Button></p>}
  <VirtualRows items={entries} rows={rows}>{entry=>{const tool=summaryTool(entry.directoryTool),key=entry.key;return mediaOnly?<HistoricalToolMedia key={key} id={id} binding={binding} tool={tool} onOpenFile={onOpenFile} existing={existing}/>:<HistoricalTool key={key} id={id} binding={binding} tool={tool} active={active} open={opened.has(key)||opened.has(tool.id)} onOpenChange={shown=>setOpened(previous=>{const next=new Set(previous);next.delete(tool.id);if(shown)next.add(key);else next.delete(key);return next})} onOpenFile={onOpenFile}/>;}}</VirtualRows>
  {waiting&&<p role="status" className="text-caption text-muted-foreground">{gui.history_loading}</p>}
 </div>;
}
export function HistoricalToolGroup({id,binding,tools,contiguous=false,open,onOpenChange,onOpenFile,openTools,children,active=false,complete=false,pending}:{
 pending:boolean;complete?:boolean;active?:boolean;id:string;binding:string;tools:readonly AcpTool[];contiguous?:boolean;open:boolean;onOpenChange:(open:boolean)=>void;onOpenFile:(path:string)=>void;openTools:ReadonlySet<string>;children:ReactNode;
}){
 const descriptor=historicalToolGroup(tools,contiguous),group=descriptor&&(contiguous?descriptor.summary.span:descriptor.summary.group);
 const preview=group?.latest?{...group.latest,raw:null,out:null,diff:null,where:[]}:tools.at(-1);
 const count=group?.count??(pending?undefined:new Set(tools.map(tool=>tool.id)).size);
 return <AgentActivityDisclosure kind="tools" archived partial={!group&&!complete&&!pending} count={count} latest={preview} active={active&&!group?.closed} open={open} onOpenChange={onOpenChange}>
  {open&&(descriptor?<ToolDirectory id={id} binding={binding} descriptor={descriptor} contiguous={contiguous} onOpenFile={onOpenFile} openTools={openTools} active={active&&!group?.closed}/>:children)}
 </AgentActivityDisclosure>;
}

/** User-facing tool results belong beside the answer, independently of the process disclosure. */
export function HistoricalToolMediaGroups({id,binding,tools,onOpenFile,existing=[]}:{id:string;binding:string;tools:readonly AcpTool[];onOpenFile:(path:string)=>void;existing?:readonly AcpResource[]}){
 const groups=new Map<string,HistoryTool>();
 const fallback=new Map<string,AcpTool>();
 for(const tool of tools){const source=tool.sourceTool;if(source?.summary.group.media_count){groups.set(toolPositionKey(source.summary.group.position),source)}
  else if(source?.summary.group.media_count===undefined&&source?.summary.presentation?.action==='imageGeneration')fallback.set(toolPositionKey(source.summary.position),tool);
 }
 return <>{[...groups].map(([key,descriptor])=><ToolDirectory key={key} id={id} binding={binding} descriptor={descriptor} contiguous={false} mediaOnly existing={existing} onOpenFile={onOpenFile} openTools={new Set()}/>)}
  {[...fallback].map(([key,tool])=><HistoricalToolMedia key={key} id={id} binding={binding} tool={tool} onOpenFile={onOpenFile} existing={existing}/>)}
  {tools.filter(tool=>!tool.sourceTool).flatMap(tool=>publicToolMedia(tool)).filter(item=>!existing.some(other=>item.uri&&item.uri===other.uri||item.data&&item.data===other.data)).map((item,index)=><AgentResource key={index} item={item} onOpenFile={onOpenFile}/>)}</>;
}
