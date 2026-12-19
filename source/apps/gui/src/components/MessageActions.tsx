import {useEffect,useRef,useState,type ReactNode} from 'react';
import {IconCopy,IconCheck} from '@/components/icons';
import {RowMenu} from '@/components/RowMenu';
import {Button} from '@/components/ui/button';
import {Dialog,TaskOverlay,TaskActions,DialogHeader,DialogTitle,DialogBody} from '@/components/ui/dialog';
import {gui} from '@/gen/catalog';
import {cn} from '@/lib/utils';

// A column can outlive its virtualized rows. Track only the current mouse
// owner so unmounting an old row cannot clear a newer row's hover.
const hoveredRow=new WeakMap<Element,HTMLElement>();
function markHover(row:HTMLElement){
 const column=row.closest('[data-chat-column]');
 if(!column||hoveredRow.get(column)===row)return;
 hoveredRow.set(column,row);
 column.toggleAttribute('data-message-hover',true);
}
function clearHover(column:Element|null,row:HTMLElement){
 if(!column||hoveredRow.get(column)!==row)return;
 hoveredRow.delete(column);
 column.removeAttribute('data-message-hover');
}
function trackRow(row:HTMLDivElement|null){
 const column=row?.closest('[data-chat-column]');
 if(row&&column)return ()=>clearHover(column,row);
}

/** Message operations share one copy receipt and one menu on every chat face.
 * Editing is deliberately absent until the host can rewind its real context. */
export function MessageActions({text,children,atMs,latestReply,align='start'}:{
 text:string;children:ReactNode;atMs?:number|null;latestReply?:boolean;align?:'start'|'end';
}){
 const time=atMs!=null&&atMs>0?new Date(atMs):null;
 const [copy,setCopy]=useState<'idle'|'copied'|'failed'>('idle');
 // Keep the overlay out of the scroll path until first use. Once opened,
 // let Dialog retain its normal exit animation and restore the opener.
 const [selecting,setSelecting]=useState<boolean | null>(null);
 const revision=useRef(0);
 const resetCopy=useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
 useEffect(()=>{
  setCopy('idle');
  return ()=>{
   revision.current++;
   clearTimeout(resetCopy.current);
  };
 },[text]);
 const copyText=async()=>{
  const attempt=++revision.current;
  clearTimeout(resetCopy.current);
  try{
   if(!navigator.clipboard)throw new Error('Clipboard unavailable');
   await navigator.clipboard.writeText(text);
   if(attempt!==revision.current)return;
   setCopy('copied');
   resetCopy.current=setTimeout(()=>setCopy('idle'),2000);
  }catch(error){
   if(attempt===revision.current)setCopy('failed');
   throw error;
  }
 };
 const copyLabel=copy==='failed'?gui.copy_retry:copy==='copied'?gui.copied:gui.copy_text;
 const timestamp=time && Number.isFinite(time.getTime()) && <time data-message-time dateTime={time.toISOString()} title={time.toLocaleString()}
   className="text-caption text-muted-foreground tabular-nums">
   {time.toLocaleTimeString(undefined,{hour:'2-digit',minute:'2-digit',hourCycle:'h23'})}
 </time>;
 // A parked pointer and a keyboard focus can belong to different messages.
 const preferFocus=(node:HTMLElement,focus:boolean)=>{
  node.closest('[data-chat-column]')?.toggleAttribute('data-message-focus',focus);
 };
 return <>
  <RowMenu items={[
   {key:'copy',label:copyLabel,failed:copy==='failed',note:copy==='failed'?gui.copy_failed:undefined,run:copyText},
   {key:'select-text',label:gui.select_text,run:()=>setSelecting(true)},
  ]}>
   <div ref={trackRow} tabIndex={0} data-message-actions data-latest-reply={latestReply || undefined} data-copy-state={copy}
     onFocusCapture={event=>preferFocus(event.currentTarget,!event.currentTarget.matches(':hover') || event.target.matches(':focus-visible'))}
     onKeyDownCapture={event=>preferFocus(event.currentTarget,true)}
     onPointerEnter={event=>{if(event.pointerType==='mouse')markHover(event.currentTarget);}}
     onPointerLeave={event=>{if(event.pointerType==='mouse')clearHover(event.currentTarget.closest('[data-chat-column]'),event.currentTarget);}}
     onPointerMove={event=>{if(event.pointerType==='mouse'){markHover(event.currentTarget);preferFocus(event.currentTarget,false);}}} className="relative min-w-0 w-full rounded-md focus-visible:outline-2 focus-visible:outline-ring">
    {children}
    <div data-message-toolbar={align} className={cn('mt-xxs flex h-ctl-md items-center gap-xxs',align==='end'&&'justify-end')}>
     {align==='end' && timestamp}
     <Button size="icon" variant="ghost" data-message-copy aria-label={copyLabel} title={copyLabel} onClick={()=>void copyText().catch(()=>{})}>
      {copy==='copied'?<IconCheck className="size-icon-mark"/>:<IconCopy className="size-icon-mark"/>}
     </Button>
     {align==='start' && timestamp}
    </div>
    <span className="sr-only" role="status">{copy==='copied'?gui.copied:copy==='failed'?gui.copy_failed:''}</span>
   </div>
  </RowMenu>
  {selecting!==null&&<Dialog open={selecting} onOpenChange={setSelecting}>
   <TaskOverlay purpose="selection" scrollable>
    <DialogHeader><DialogTitle>{gui.select_text}</DialogTitle></DialogHeader>
    <DialogBody><div data-message-selection data-selectable tabIndex={0} className="whitespace-pre-wrap break-words text-read [touch-action:pan-y] [-webkit-touch-callout:default]">{text}</div></DialogBody>
    <TaskActions close={<Button onClick={()=>setSelecting(false)}>{gui.close}</Button>}/>
   </TaskOverlay>
  </Dialog>}
 </>;
}
