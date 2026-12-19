import {useEffect,useRef,useState,type RefObject} from 'react';
import type {HistoryReaderState} from '@/lib/history-reader';
import {historyEdgeUnchanged,historyPrefetchDistance,historyPrefetchTarget,historyWindowHasRoom,HISTORY_CACHE_LIMITS,type HistoryEdge} from '@/lib/history-window';
type PageDirection = 'older'|'newer';
type HistoryPosition = {top: number; bottom: number; firstRow?: string; lastRow?: string; settling?: boolean};
/** Direction belongs to the reader, not to layout/measurement scroll events.
 * Keep listening during IO so reversing a gesture cannot continue loading in
 * the old direction when that page arrives. Only one source read is admitted. */
export function useHistoryPrefetch(root:RefObject<HTMLElement|null>,state:HistoryReaderState|null,load:(preserveLatest:boolean,current:()=>boolean)=>boolean,newer:(current:()=>boolean)=>boolean,readingLatest:RefObject<boolean>,location?:()=>HistoryPosition,prefetch?:(direction:PageDirection)=>void){
 const current=useRef({state,load,newer,location,prefetch});current.current={state,load,newer,location,prefetch};
 const [blocked,setBlocked]=useState<PageDirection|null>(null);
 const [waiting,setWaiting]=useState<PageDirection|null>(null);
 const askNow=useRef(()=>{});
 const visit=useRef({seen:new Set<string>(),count:0});
 const armed=useRef(false);
 const direction=useRef<'up'|'down'|null>(null);
 useEffect(()=>{
  const element=root.current;if(!element)return;
  let frame:number|null=null,afterFrame:number|null=null;
  let touchY:number|null=null,pointer=false,lastTop=element.scrollTop,inputActive=false;
  let speed=0,lastInputAt=0;
  type PageLayout = {
    intent: 'up' | 'down'; cursor: string; edge: HistoryEdge; owner: typeof visit.current;
  };
  let pageLayout: PageLayout | null = null;
  let emptyPages = 0;
  const listHeight = () => element.querySelector('[data-virtual-list]')?.getBoundingClientRect().height ?? element.scrollHeight;
  const readPosition = (): HistoryPosition => current.current.location?.() ?? {
    top: element.scrollTop,
    bottom: element.scrollHeight - element.clientHeight - element.scrollTop,
  };
  const readEdge = (intent: 'up' | 'down', position: HistoryPosition): HistoryEdge => ({
    row: intent === 'up' ? position.firstRow : position.lastRow,
    distance: Math.max(0, intent === 'up' ? position.top : position.bottom),
    height: listHeight(),
  });
  const ask=()=>{
   afterFrame=null;
   const {state,load,newer}=current.current;
   if(!state?.loaded||state.error||element.clientHeight<=0||document.hidden){setBlocked(null);return;}
   // TanStack's corrected layout offset keeps a deferred native write
   // from looking like another visit to the source boundary.
   const position=readPosition();
   const top=Math.max(0,position.top);
   const bottom=Math.max(0,position.bottom);
   const uncoveredTop=direction.current==='up'&&position.top < -1&&state.window.older!==null;
   const loading=state.loading??state.warming;
   const edge=direction.current==='up'&&top<=1&&state.window.older!==null?'older'
     :direction.current==='down'&&bottom<=1&&!state.window.latest?'newer':null;
   setBlocked(position.settling?'older':loading===edge||uncoveredTop?edge:null);
   if(state.busy)return;
   current.current.prefetch?.(direction.current==='down'?'newer':'older');
   const activeInput=touchY!==null||pointer||(inputActive&&performance.now()-lastInputAt<200);
   // Warming and an active pan use the library's corrected coordinates. Once
   // input stops, wait for its queued native anchor rather than consuming a
   // cached page because the old painted edge still appears uncovered.
   if(position.settling&&!activeInput)return;
   // Native JSONL windows can be entirely invisible (tool payloads, ignored
   // updates or incomplete records). Finish the same request for *readable*
   // history even after the gesture ended, without moving the reading line.
   if (pageLayout) {
     const {intent, cursor, edge, owner} = pageLayout;
     pageLayout = null;
     const next = intent === 'up' ? state.window.older : state.window.newer;
     if (owner === visit.current && direction.current === intent && next && next !== cursor) {
       // A source response can contain no readable height. A nonempty
       // wire response does not finish demand until history covers
       // the viewport. Keep the same source/intent guard while filling it.
       const uncovered = intent === 'up' && position.top < -1;
       if (uncovered || (historyEdgeUnchanged(edge, readEdge(intent, position))
         && emptyPages < HISTORY_CACHE_LIMITS.pages)) {
         if (!uncovered) emptyPages++;
         armed.current = true;
       }
     }
   }
   // For dense streamed tokens, an entire cache window may be only a few
   // scroll lengths tall. Reserve the middle for reading before a page load
   // can evict content on the opposite edge.
   const velocity=performance.now()-lastInputAt<200?speed:0;
   const reserve = direction.current === null ? element.clientHeight*2
     : historyPrefetchDistance(element.clientHeight,velocity,state.pageLatencyMs??350);
   const lead=historyWindowHasRoom(state.window)?reserve:Math.min(reserve,(top+bottom)/3);
   const fits=position.top+position.bottom<=1;
   const nearTop=fits||top<=Math.max(1,lead),nearBottom=fits||bottom<=Math.max(1,lead);
   if(!nearTop&&!nearBottom){visit.current={seen:new Set(),count:0};return;}
   // Prepare readable room ahead of the pan, not merely one wire page. A
   // slow source can return many tool-only windows; stop before eviction.
   // Once input ends, transient post-commit measurements cannot buy another
   // visible page. The original request still crosses invisible pages above.
   const filling = activeInput&&direction.current!==null&&historyWindowHasRoom(state.window)
     && (direction.current==='up'?top:bottom)<element.clientHeight;
   if(direction.current!==null&&!armed.current&&!uncoveredTop&&!filling)return;
   const target=historyPrefetchTarget(state.window,nearTop,nearBottom,readingLatest.current,direction.current==='up',direction.current==='down');
   const cursor=target?`${target.direction}:${target.cursor}`:null;
   if(!cursor||visit.current.seen.has(cursor)||visit.current.count>=HISTORY_CACHE_LIMITS.entries)return;
   const owner=visit.current, intent=direction.current;
   const stillWanted=()=>{
     if(visit.current!==owner||direction.current!==intent)return false;
     // This response covers input received while it was pending. Retire that
     // demand at commit, not at scrollend: a short first gesture may end
     // before its initial request is admitted. Invisible pages can rearm above.
     armed.current=false;
     // Measure at commit time: the reader can travel several screens during IO.
     if(intent && target){
       pageLayout={intent, cursor:target.cursor, edge:readEdge(intent,readPosition()), owner};
     }
     return true;
   };
   const accepted=target?.direction==='older'?load(intent===null&&readingLatest.current,stillWanted):newer(stillWanted);
   if(accepted){armed.current=false;owner.seen.add(cursor);owner.count++;}
  };
  // Virtual rows can still change size in this frame. Read the latest
  // position after rendering so prefetch does not force layout between
  // writes. Coalesce input until the read, including a direction reversal.
  const schedule=()=>{
   if(frame!==null||afterFrame!==null)return;
   frame=requestAnimationFrame(()=>{
    frame=null;
    afterFrame=window.setTimeout(ask,0);
   });
  };
  askNow.current=schedule;
  const move=(up:boolean,distance=element.clientHeight)=>{
   const now=performance.now(),elapsed=now-lastInputAt;
   speed=elapsed>0&&elapsed<180 ? speed*.65+Math.abs(distance)/elapsed*.35 : 0;
   lastInputAt=now;
   inputActive=true;
   const next=up?'up':'down';
   // A response, resize or programmatic anchor correction cannot renew user
   // demand. Input during an in-flight read can still reverse that request.
   emptyPages=0;
   armed.current=true;
   if(direction.current!==next)visit.current={seen:new Set(),count:0};
   direction.current=next;schedule();
  };
  const wheel=(event:WheelEvent)=>{if(event.deltaY!==0)move(event.deltaY<0,event.deltaY*(event.deltaMode===2?element.clientHeight:1));};
  const scroll=()=>{if(pointer&&Math.abs(element.scrollTop-lastTop)>.5)move(element.scrollTop<lastTop,element.scrollTop-lastTop);lastTop=element.scrollTop;schedule();};
  const pointerDown=(event:PointerEvent)=>{pointer=event.pointerType==='mouse'&&event.target===element;lastTop=element.scrollTop;};
  const pointerUp=()=>{pointer=false;};
  const touchStart=(event:TouchEvent)=>{touchY=event.touches.length===1?event.touches[0].clientY:null;};
  const touchEnd=()=>{touchY=null;schedule();};
  const scrollEnd=()=>{inputActive=false;schedule();};
  const touchMove=(event:TouchEvent)=>{
   if(touchY===null||event.touches.length!==1)return;
   const next=event.touches[0].clientY;
   if(next!==touchY)move(next>touchY,next-touchY);
   touchY=next;
  };
  const key=(event:KeyboardEvent)=>{
   const target=event.target instanceof Element?event.target:null;
   if(target?.closest('input,textarea,select,[contenteditable]'))return;
   if(['ArrowUp','PageUp','Home'].includes(event.key))move(true);
   if(['ArrowDown','PageDown','End'].includes(event.key))move(false);
   if(event.key===' '&&!target?.closest('button,[role=button]'))move(event.shiftKey);
  };
  const observer=new ResizeObserver(schedule);observer.observe(element);
  if(element.firstElementChild)observer.observe(element.firstElementChild);
  element.addEventListener('scroll',scroll,{passive:true});element.addEventListener('wheel',wheel,{passive:true});
  element.addEventListener('pointerdown',pointerDown,{passive:true});document.addEventListener('pointerup',pointerUp);document.addEventListener('pointercancel',pointerUp);
  element.addEventListener('touchstart',touchStart,{passive:true});element.addEventListener('touchmove',touchMove,{passive:true});element.addEventListener('keydown',key);
  element.addEventListener('touchend',touchEnd,{passive:true});element.addEventListener('touchcancel',touchEnd,{passive:true});element.addEventListener('scrollend',scrollEnd);
  schedule();
  return()=>{
   if(frame!==null)cancelAnimationFrame(frame);
   if(afterFrame!==null)window.clearTimeout(afterFrame);
   observer.disconnect();askNow.current=()=>{};element.removeEventListener('scroll',scroll);element.removeEventListener('wheel',wheel);element.removeEventListener('pointerdown',pointerDown);document.removeEventListener('pointerup',pointerUp);document.removeEventListener('pointercancel',pointerUp);element.removeEventListener('touchstart',touchStart);element.removeEventListener('touchmove',touchMove);element.removeEventListener('touchend',touchEnd);element.removeEventListener('touchcancel',touchEnd);element.removeEventListener('scrollend',scrollEnd);element.removeEventListener('keydown',key);};
 },[root,readingLatest]);
 useEffect(()=>{
  if(!state){direction.current=null;armed.current=false;visit.current={seen:new Set(),count:0};setBlocked(null);}
  askNow.current();
 },[state]);
 useEffect(()=>{
  if(!blocked){setWaiting(null);return;}
  const timer=globalThis.setTimeout(()=>setWaiting(blocked),180);
  return()=>globalThis.clearTimeout(timer);
 },[blocked]);
 return {waiting:waiting===blocked?waiting:null,reset:()=>{
  direction.current=null;armed.current=false;visit.current={seen:new Set(),count:0};setBlocked(null);
 }};
}
