import {useCallback,useLayoutEffect,useRef,type RefObject} from 'react';

// Ownership only: the existing SDK/Radix controllers still close, animate and
// manage their own rows. A replacement retires the old surface immediately so
// its exit spring cannot cover the newly opened menu.
const owners=new WeakMap<Document,{source:HTMLElement;replace:()=>void}>();
export function useMenuOwner(open:boolean,source:RefObject<HTMLElement|null>,replace:()=>void){
 const latest=useRef(replace),release=useRef<(()=>void)|null>(null);latest.current=replace;
 const claim=useCallback(()=>{
  const node=source.current;if(!node)return;
  if(owners.get(node.ownerDocument)?.source===node)return;
  release.current?.();
  const entry={source:node,replace:()=>latest.current()},document=node.ownerDocument,previous=owners.get(document);
  owners.set(document,entry);
  release.current=()=>{if(owners.get(document)===entry)owners.delete(document);};
  if(previous&&previous.source!==node)previous.replace();
 },[source]);
 useLayoutEffect(()=>{if(open)claim();return()=>{release.current?.();release.current=null;};},[open,claim]);
 return claim;
}

/** The pinned SDK Menu has no public close prop. Its existing Tab key path
 * dismisses without restoring old focus; springs and cleanup remain its own. */
export function retireSdkMenu(card:HTMLElement|null){
 if(!card)return;
 card.setAttribute('data-menu-superseded','');
 card.dispatchEvent(new KeyboardEvent('keydown',{key:'Tab'}));
}

// A dismissal is one complete gesture, not a release followed by a click on
// the content below. This guard outlives the menu and releases on that click
// or the next deliberate pointer gesture. SDK-generated detail=0 clicks and
// keyboard activation must continue to reach the selected menu action.
const dismissals=new WeakMap<Document,()=>void>();
function consumeGestureRemainder(event:PointerEvent,document:Document,released=false){
 dismissals.get(document)?.();
 const window=document.defaultView;if(!window)return;
 const controller=new AbortController(),options={capture:true,signal:controller.signal};
 let timer:ReturnType<typeof setTimeout>|undefined;
 const clear=()=>{controller.abort();clearTimeout(timer);if(dismissals.get(document)===clear)dismissals.delete(document);};
 const stop=(event:Event)=>{event.preventDefault();event.stopImmediatePropagation();};
 dismissals.set(document,clear);
 window.addEventListener('pointerdown',next=>{if(next!==event&&(!released||next.isPrimary))clear();},options);
 if(!released)window.addEventListener('pointerup',next=>{if(next.pointerId===event.pointerId){stop(next);timer=setTimeout(clear,500);}},options);
 window.addEventListener('pointercancel',clear,options);
 window.addEventListener('click',next=>{if(next.detail!==0){stop(next);clear();}},options);
 if(released){
  // Touch compatibility mouse events can otherwise focus or release controls
  // behind a removed menu before the final click arrives.
  window.addEventListener('mousedown',stop,options);
  window.addEventListener('mouseup',stop,options);
 }
 if(!released)window.addEventListener('contextmenu',next=>{stop(next);clear();},options);
 window.addEventListener('blur',clear,{once:true,signal:controller.signal});
}

/** Glisse 1.0.2 chooses on pointerup with a synthetic click. Closing or
 * replacing its card can retarget the browser's later compatibility click.
 * Keep that tail outside the App even after this hook's owner unmounts.
 * Only SDK-owned presses qualify; embedded form controls keep native clicks. */
export function useMenuReleaseGuard(surface:RefObject<HTMLElement|null>,enabled:boolean){
 useLayoutEffect(()=>{
  const card=surface.current;if(!enabled||!card)return;
  const release=(event:PointerEvent)=>{
   if(event.isPrimary&&event.button===0&&card.hasAttribute('data-pressed'))consumeGestureRemainder(event,card.ownerDocument,true);
  };
  const bubble=(event:MouseEvent)=>{
   // SDK's native card listener still runs on this same node. Keep its
   // synthetic/keyboard activation from bubbling through React portals to
   // an owning row. Inline controls retain React's own event delivery.
   if(event.target instanceof Element&&event.target.closest('[data-menu-controls]'))return;
   event.stopPropagation();
  };
  card.addEventListener('pointerup',release,true);
  card.addEventListener('click',bubble);
  return()=>{card.removeEventListener('pointerup',release,true);card.removeEventListener('click',bubble);};
 },[surface,enabled]);
}

/** Shared cancellation policy for both SDK trigger menus and context menus.
 * Another menu entry remains a deliberate one-click switch. All other
 * outside presses close only; the SDK continues to own animation/cleanup. */
export function useMenuDismiss(open:boolean,source:RefObject<HTMLElement|null>,surface:RefObject<HTMLElement|null>,
 dismiss:()=>void,interact?:(event:Event)=>void,toggle=true){
 const latest=useRef({dismiss,interact});latest.current={dismiss,interact};
 useLayoutEffect(()=>{
  const document=source.current?.ownerDocument,window=document?.defaultView;if(!open||!document||!window)return;
  const away=(event:PointerEvent)=>{
   const target=event.target;if(!(target instanceof Element)||surface.current?.dataset.phase!=='open'||surface.current.contains(target))return;
   if(toggle&&source.current?.contains(target)){
    // A portaled SDK menu has a hidden internal trigger. Its outside
    // listener must not close on pointerdown and reopen on the real click.
    event.preventDefault();event.stopImmediatePropagation();consumeGestureRemainder(event,document);latest.current.dismiss();source.current.focus({preventScroll:true});return;
   }
   const request=new Event('interactOutside',{cancelable:true});Object.defineProperty(request,'target',{value:target});
   latest.current.interact?.(request);
   if(request.defaultPrevented){event.stopImmediatePropagation();return;}
   const entry=target.closest('[aria-haspopup="menu"]:not(:disabled):not([aria-disabled="true"]),[data-float-nav] [role="tab"],[data-landing-strip] [role="tab"]');
   const context=event.button===2&&target.closest('[data-slot="app-context-menu"]');
   if(entry||context){latest.current.dismiss();return;}
   event.preventDefault();event.stopImmediatePropagation();consumeGestureRemainder(event,document);latest.current.dismiss();
  };
  window.addEventListener('pointerdown',away,true);return()=>window.removeEventListener('pointerdown',away,true);
 },[open,source,surface,toggle]);
}
