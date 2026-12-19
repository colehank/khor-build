import {historyReadingTop} from '../../src/lib/history-viewport';

/** Lab-only, no transcript text, ids, paths or credentials are recorded. */
export function historyMetrics() {
  const samples:number[]=[];
  const state={inputP95Ms:0,blankMs:0,loadingMs:0,layoutShiftPx:0,sourceReads:0};
  (window as Window&{__khorHistoryMetrics?:typeof state}).__khorHistoryMetrics=state;
  const badge=document.createElement('output');badge.dataset.historyMetrics='';
  badge.className='pointer-events-none fixed right-row top-row z-50 rounded-md border border-border bg-popover p-in text-caption text-muted-foreground shadow-float';
  document.body.append(badge);
  let frame=0,previous=performance.now(),input=0,recent=0;
  let anchor:{node:HTMLElement;top:number;offset:number}|null=null;
  let painted:HTMLElement|null=null;
  const original=window.fetch;
  const fetch:typeof window.fetch=(request,init)=>{
    const url=typeof request==='string'?request:request instanceof URL?request.href:request.url;
    if(/\/history_page(?:\?|$)/.test(url))state.sourceReads++;
    return original(request,init);
  };
  window.fetch=fetch;
  const intent=(event:Event)=>{const now=performance.now();const stamp=event.timeStamp>1e12?event.timeStamp-performance.timeOrigin:event.timeStamp;input=Number.isFinite(stamp)&&stamp>=0&&stamp<=now?stamp:now;recent=now;};
  for(const event of ['wheel','touchmove','pointerdown','keydown'])document.addEventListener(event,intent,{passive:true});
  const read=(now:number)=>{
    const elapsed=Math.min(100,now-previous);previous=now;
    const pane=document.querySelector<HTMLElement>('[data-chat-scroll]');
    if(pane&&!document.hidden){
      if(input){samples.push(now-input);if(samples.length>120)samples.shift();input=0;
        const ordered=[...samples].sort((a,b)=>a-b);state.inputP95Ms=Math.round(ordered[Math.floor((ordered.length-1)*.95)]);}
      const top=historyReadingTop(pane),bottom=pane.getBoundingClientRect().bottom;
      const rows=[...pane.querySelectorAll<HTMLElement>('[data-history-row]')].filter(node=>node.getBoundingClientRect().height>0);
      const first=rows.find(node=>node.getBoundingClientRect().bottom>top);
      if(rows.length)painted=pane;
      // Short latest answers intentionally sit above the composer. Their
      // space above is not an unloaded reading gap.
      const reading=pane.scrollHeight-pane.clientHeight-pane.scrollTop>1;
      if(reading&&painted===pane&&pane.hasAttribute('data-scroll-before')&&(!first||first.getBoundingClientRect().top>top+(bottom-top)*.25))state.blankMs+=elapsed;
      if(document.querySelector('[data-history-edge-loading]'))state.loadingMs+=elapsed;
      if(anchor&&anchor.node.isConnected&&now-recent>300&&Math.abs(pane.scrollTop-anchor.offset)<.5&&pane.scrollHeight-pane.clientHeight-pane.scrollTop>1)
        state.layoutShiftPx+=Math.abs(anchor.node.getBoundingClientRect().top-anchor.top)>.5?Math.abs(anchor.node.getBoundingClientRect().top-anchor.top):0;
      anchor=first?{node:first,top:first.getBoundingClientRect().top,offset:pane.scrollTop}:null;
      badge.textContent=`事件到帧 P95 ${state.inputP95Ms} ms · 空白 ${Math.round(state.blankMs)} ms · 等待 ${Math.round(state.loadingMs)} ms · 位移 ${Math.round(state.layoutShiftPx)} px · 读取 ${state.sourceReads}`;
    }
    frame=requestAnimationFrame(read);
  };
  frame=requestAnimationFrame(read);
  window.addEventListener('pagehide',()=>{
    cancelAnimationFrame(frame);badge.remove();
    for(const event of ['wheel','touchmove','pointerdown','keydown'])document.removeEventListener(event,intent);
    if(window.fetch===fetch)window.fetch=original;
  },{once:true});
}
