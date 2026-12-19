/** Glisse 1.0.2's auxiliary scrollbar echoes every view scroll back into
 * scrollTop. A queued echo can be a frame behind a native smooth scroll,
 * cancelling it after a few pixels. Let the SDK lead only for actual input
 * on that scrollbar. Content scrolling, TanStack and restoration keep their
 * existing owner. No animation, polling or geometry correction is added. */
export function ownGlisseScrollbar(view: HTMLDivElement): () => void {
  const proxy=view.parentElement?.querySelector<HTMLElement>(':scope > .lg-scroller');
  if(!proxy)return ()=>{};
  const doc=view.ownerDocument;
  let owns=false,pressed=false,scrolling=false;
  let forwarding=false;
  const within=(event:Event)=>event.target instanceof Node&&proxy.contains(event.target);
  const input=(event:Event)=>{
    if(forwarding)return;
    owns=within(event);
    if(event.type==='pointerdown')pressed=owns;
  };
  const release=()=>{pressed=false;if(!scrolling)owns=false;};
  const scroll=(event:Event)=>{
    if(!owns)event.stopImmediatePropagation();
    else {
      scrolling=true;
      // The SDK scrollbar lives beside the viewport. Forward its reader
      // intent before the SDK's target listener changes the transcript offset.
      const delta=proxy.scrollTop-view.scrollTop;
      if(delta){
        forwarding=true;
        try { view.dispatchEvent(new WheelEvent('wheel',{deltaY:delta})); }
        finally { forwarding=false; }
      }
    }
  };
  const end=()=>{scrolling=false;if(!pressed)owns=false;};
  // Capture runs before the SDK's target listener. Proxy scroll events from
  // its own `follow` still paint normally; they simply cannot drive the view.
  proxy.addEventListener('scroll',scroll,true);
  proxy.addEventListener('scrollend',end);
  for(const type of ['pointerdown','wheel','keydown'])doc.addEventListener(type,input,{capture:true,passive:true});
  doc.addEventListener('pointerup',release,true);
  doc.addEventListener('pointercancel',release,true);
  return ()=>{
    proxy.removeEventListener('scroll',scroll,true);
    proxy.removeEventListener('scrollend',end);
    for(const type of ['pointerdown','wheel','keydown'])doc.removeEventListener(type,input,true);
    doc.removeEventListener('pointerup',release,true);
    doc.removeEventListener('pointercancel',release,true);
  };
}
