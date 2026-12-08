import {messageAttachments,messageAttachmentText} from '@/lib/message-attachments';
import {useHistoryForeground} from '@/hooks/use-history-foreground';
import {HistoricalTool} from './HistoricalTool';
import {HistoricalToolGroup} from './HistoricalToolGroup';
import {summaryTool,toolPosition,toolPositionKey} from '@/lib/history-tools';
import {groupAgentActivity} from '@/lib/acp-view';
import {useCallback,useEffect,useRef,useState} from 'react';
import type {HistoryRecordRef} from '@/gen/bindings/HistoryRecordRef';
import type {AcpItem} from '@/lib/acp-view';
import type {HistoryItem} from '@/lib/history-paint';
import {historyApi} from '@/lib/history-api';
import {admitHistoryRecord,retainHistoryRecord} from '@/lib/history-record-budget';
import type {HistoryExportControl} from '@/hooks/use-history-export';
import {emptyHistoryRecords,historyRecordFailure,presentHistoryRecord} from '@/lib/history-record-presentation';
import {SessionStatusLine} from '@/components/ai-elements/SessionStatusLine';
import {AgentContent} from '@/components/ai-elements/content';
import {UserChatMessage} from '@/views/UserChatMessage';
import {Button} from '@/components/ui/button';
import {gui} from '@/gen/catalog';

/** The source, decoded media and in-flight work belong to this visible
 * record, not a second transcript cache. Offscreen records release all three. */
export function HistoryRecordContent({id,binding,reference,exporter,onOpenFile,machine,shown,owner,existingTools,onTools,requested,onTurnMount,emptyRecords,measuredHeight}:{
 id:string;binding:string;machine:string;shown:string;reference:HistoryRecordRef;exporter:HistoryExportControl;onOpenFile:(path:string)=>void;
 emptyRecords:ReturnType<typeof emptyHistoryRecords>;measuredHeight:number;
 onTurnMount?:(element:HTMLDivElement|null)=>void;
 requested:boolean;owner:string;existingTools:ReadonlySet<string>;onTools:(owner:string,reference:HistoryRecordRef,items:AcpItem[],full:boolean)=>void;
}){
 const host=useRef<HTMLDivElement>(null),[visible,setVisible]=useState(false),[attempt,setAttempt]=useState(0);
 const attach=useCallback((element:HTMLDivElement|null)=>{host.current=element;onTurnMount?.(element);},[onTurnMount]);
 const [items,setItems]=useState<HistoryItem[]|null>(null),[error,setError]=useState<ReturnType<typeof historyRecordFailure>|null>(null);
 const [emptyRecord,setEmptyRecord]=useState<string|null>(null);
 const empty=emptyRecord===reference.cursor || emptyRecords.has(reference);
 const foreground=useHistoryForeground();
 const active=foreground&&!empty&&(visible||requested);
 const tools=useRef(onTools);tools.current=onTools;
 const [reservedHeight,setReservedHeight]=useState(measuredHeight);
 const [groupOpen,setGroupOpen]=useState<ReadonlySet<number>>(new Set());
 const [expanded,setExpanded]=useState<ReadonlySet<string>>(new Set());
 useEffect(()=>{
  if(!host.current)return;
  const root=host.current.closest('[data-chat-scroll]');
  const observer=new IntersectionObserver(entries=>{
   const next=entries.some(entry=>entry.isIntersecting);
   if(!next&&host.current)setReservedHeight(host.current.getBoundingClientRect().height);
   setVisible(next);
  },{root,rootMargin:'100% 0%'});
  observer.observe(host.current);return()=>observer.disconnect();
 },[]);
 useEffect(()=>{
  setItems(null);setError(null);if(!active)return;
  const stop=new AbortController(),source=historyApi(id,binding);
  let release: (()=>void)|null=null;let settled:AcpItem[]=[];
  void (async()=>{const leave=await admitHistoryRecord(stop.signal);try{
    let meta;try{meta=await source.activity(reference.cursor,{kind:'ranges',positions:[toolPosition(reference)]},stop.signal);}catch{if(stop.signal.aborted)return;}
    const onlyTools=meta?.read.state==='ready'&&!meta.read.more&&meta.read.handled.some(p=>p.start<=reference.start&&p.end>=reference.end);
    let value:HistoryItem[]=onlyTools?meta!.tools.map(tool=>{const p=tool.summary.selected,record={...p,cursor:tool.selected_cursor,missing_start:false,missing_end:false};return {...summaryTool(tool),historyKey:`${p.start}:${p.item}:tool`,historyEntries:[`${p.start}:${p.item}`],historyRecords:[{entry:`${p.start}:${p.item}`,record}],sourceRecords:[record]}}):await presentHistoryRecord(source,reference,stop.signal,undefined,emptyRecords.remember,true);
    const positions=value.flatMap(item=>item.who==='tool'?(item.sourceRecords??[]).map(toolPosition):[]);
    if(positions.length){try{const indexed=await source.activity(reference.cursor,{kind:'locate',positions:positions.slice(0,128)},stop.signal);if(indexed?.read.state==='ready')value=value.map(item=>{if(item.who!=='tool')return item;const descriptor=indexed.tools.find(tool=>tool.summary.id===item.id);return descriptor?{...item,sourceTool:descriptor,title:descriptor.summary.title,kind:descriptor.summary.kind,status:descriptor.summary.status}:item;});}catch{if(stop.signal.aborted)return;}}

    if(!stop.signal.aborted&&!value.length){setEmptyRecord(reference.cursor);return;}
    if(!stop.signal.aborted){
      release=retainHistoryRecord(value);
      settled=value.filter((item):item is HistoryItem&AcpItem=>item.who!=='sys');
      tools.current(owner,reference,settled,true);
      setItems(value);
    }
  }finally{leave();}})().catch(failure=>{
   if(!stop.signal.aborted)setError(historyRecordFailure(failure));
  }).finally(()=>{void source.dispose();});
  return()=>{stop.abort();release?.();tools.current(owner,reference,settled,false);void source.dispose();};
 },[id,binding,reference.cursor,reference.start,reference.end,reference.item,active,attempt,owner,emptyRecords]);
 if(empty)return null;
 const represented=new Set(items?.flatMap(item=>item.who==='tool'&&existingTools.has(item.id)&&item.sourceTool?[toolPositionKey(item.sourceTool.summary.group.position)]:[])??[]);
 const displayed=items?.filter(item=>item.who!=='tool'||!existingTools.has(item.id)&&(!item.sourceTool||!represented.has(toolPositionKey(item.sourceTool.summary.group.position))));
 const attachments=messageAttachments(displayed??[],reference.item===null);
 const content=!!displayed?.length || !!error;
 const activity=groupAgentActivity(displayed??[]);
 const render=(item:HistoryItem,index:number)=>attachments.groups.has(index)?<UserChatMessage key={item.historyKey} text={messageAttachmentText(displayed!,attachments.groups.get(index)!)} resources={attachments.groups.get(index)!.resources} machine={machine} shown={shown} atMs={item.atMs} onOpenFile={onOpenFile}/>:item.who==='tool'?<HistoricalTool key={item.historyKey} id={id} binding={binding} tool={item} references={item.sourceRecords??[reference]} open={expanded.has(item.id)} onOpenChange={shown=>setExpanded(previous=>{const next=new Set(previous);if(shown)next.add(item.id);else next.delete(item.id);return next})} onOpenFile={onOpenFile} exporter={exporter}/>:item.who==='sys'?<SessionStatusLine key={item.historyKey} text={item.text} severity={item.severity}/>:item.who==='user'?<UserChatMessage key={item.historyKey} text={item.text} machine={machine} shown={shown} atMs={item.atMs} onOpenFile={onOpenFile}/>:<AgentContent key={item.historyKey} item={item} streaming={false} active={false} onOpenFile={onOpenFile} open={false} onOpenChange={()=>{}}/>;

 // An unresolved record can be bookkeeping with no public output. Only
 // reserve a height that this actual record has already occupied.
 return <div ref={attach} data-history-record-content aria-busy={active && !items && !error}
   style={{minHeight:!items&&!error ? reservedHeight || undefined : undefined}} className={content ? "py-in" : undefined}>
  {error&&<p role="status" className="text-caption text-muted-foreground">
   {error==='read' ? gui.history_read_failed : error==='limit' ? gui.history_record_preview_limit : gui.history_record_unsupported}
   {error==='read' ? <Button size="sm" variant="ghost" onClick={()=>setAttempt(value=>value+1)}>{gui.region_retry}</Button>
    : error!=='partial' && exporter.available && <Button size="sm" variant="ghost" disabled={exporter.busy} onClick={()=>exporter.run(reference)}>{gui.history_export}</Button>}
  </p>}
  {displayed?.map((item,index)=>{
   const owner=attachments.owner.get(index);if(owner!==undefined&&owner!==index)return null;
   if(item.who!=='tool')return render(item,index);
   const group=activity.groups.get(index);if(!group)return null;
   return <HistoricalToolGroup key={item.historyKey} id={id} binding={binding} tools={group.indices.flatMap(i=>{const tool=displayed[i];return tool.who==='tool'?[tool]:[]})} open={groupOpen.has(index)} onOpenChange={shown=>setGroupOpen(previous=>{const next=new Set(previous);if(shown)next.add(index);else next.delete(index);return next})} onOpenFile={onOpenFile} openTools={expanded} exporter={exporter}>{group.indices.map(i=>render(displayed[i],i))}</HistoricalToolGroup>;
  })}
 </div>;
}
