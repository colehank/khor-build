import {useCallback,useLayoutEffect,useState,type CSSProperties,type RefObject,type Ref} from 'react';
import {autoUpdate} from '@floating-ui/dom';

type Align='start'|'center'|'end';
type Side='top'|'right'|'bottom'|'left';
/** The entry is the anchor. A shared glass capsule is presentation, not a
 * reason to replace neighbouring controls when one of them opens a menu. */
export function readMenuPlacement(trigger:HTMLElement,align?:Align,side?:Side,content?:HTMLElement|null){
 const style=getComputedStyle(trigger),token=(name:string,fallback:number)=>parseFloat(style.getPropertyValue(name))||fallback;
 const edge=token('--menu-edge',8),gap=token('--gap-xxs',4),view=window.visualViewport;
 const left=view?.offsetLeft??0,top=view?.offsetTop??0,width=view?.width??window.innerWidth,height=view?.height??window.innerHeight;
 // The SDK's direct button has a press spring. Its wrapper is the stable
 // layout seat; following the scaled button makes an adjacent menu wobble.
 const parent=trigger.parentElement,anchor=parent?.matches('.khor-glisse-menu')?parent:trigger;
 const at=anchor.getBoundingClientRect(),sdk=trigger.closest('.khor-glisse-menu')?.getBoundingClientRect()??at;
 const boundary=trigger.closest('[data-chat-box],[data-workspace-navigation],[data-pane-bar],[data-content-toolbar],[data-session-bar],[data-float-nav],[data-side-l0]')?.getBoundingClientRect();
 const safe={left:Math.min(edge,Math.max(0,at.left-left)),right:Math.min(edge,Math.max(0,left+width-at.right)),
  top:Math.min(edge,Math.max(0,at.top-top)),bottom:Math.min(edge,Math.max(0,top+height-at.bottom))};
 const availableWidth=Math.max(0,width-safe.left-safe.right);
 const cap=content?parseFloat(getComputedStyle(content).getPropertyValue('--menu-width'))||token('--menu-width',280):token('--menu-width',280);
 const desired=Math.min(availableWidth,Math.max(at.width,content?.offsetWidth??cap));
 const rtl=style.direction==='rtl',middle=boundary?boundary.left+boundary.width/2:left+width/2;
 let held=align??((at.left+at.width/2<middle)!==rtl?'start':'end');
 const room=(value:Align)=>value==='center'?availableWidth:(value==='end')!==rtl?at.right-left-safe.left:left+width-safe.right-at.left;
 if(held!=='center'&&room(held)<desired){const other=held==='start'?'end':'start';if(room(other)>room(held))held=other;}
 let bottom=top+height-safe.bottom;
 for(const dock of document.querySelectorAll<HTMLElement>('[data-float-nav]')){
  if(dock.getClientRects().length&&!dock.contains(trigger)&&!dock.closest('[data-screen-under],[inert]'))bottom=Math.min(bottom,dock.getBoundingClientRect().top-gap);
 }
 const above=Math.max(0,at.top-gap-top-safe.top),below=Math.max(0,bottom-at.bottom-gap);
 const wanted=content?Math.max(content.offsetHeight,content.querySelector<HTMLElement>('.lg-menu-content')?.scrollHeight??0):0;
 let direction=side??(below<wanted&&above>below?'top':'bottom');
 if(direction==='top'&&above<wanted&&below>above)direction='bottom';
 else if(direction==='bottom'&&below<wanted&&above>below)direction='top';
 const blockRoom=direction==='top'?above:direction==='bottom'?below:height-safe.top-safe.bottom;
 const visibleWidth=Math.min(desired,availableWidth,room(held));
 const inline=held==='center'?at.left+(at.width-visibleWidth)/2:(held==='end')!==rtl?at.right-visibleWidth:at.left;
 const alignOffset=held==='center'?(at.width-visibleWidth)/2:0;
 return {scope:'source' as const,width:desired,availableWidth,align:held,alignOffset,side:direction,sideOffset:gap,
  collisionPadding:{...safe,bottom:Math.max(safe.bottom,top+height-bottom)},
  style:{'--menu-available-width':`${availableWidth}px`,'--menu-inline-room':`${Math.max(0,room(held))}px`,
   '--menu-sdk-inline':`${inline-sdk.left}px`,'--menu-sdk-down':`${at.bottom-sdk.top+gap}px`,
   '--menu-sdk-up':`${sdk.bottom-at.top+gap}px`,
   '--menu-available-height':`${Math.max(0,Math.min(height*.6,blockRoom))}px`,'--menu-source-width':`${at.width}px`} as CSSProperties};
}

export function useMenuPlacement(trigger:RefObject<HTMLElement|null>,active:boolean,align?:Align,side?:Side,content?:RefObject<HTMLElement|null>){
 const [placement,setPlacement]=useState<ReturnType<typeof readMenuPlacement>>({scope:'source',width:280,availableWidth:Infinity,align:align??'end',alignOffset:0,side:side??'bottom',sideOffset:0,
  collisionPadding:{top:8,left:8,right:8,bottom:8},style:{}});
 const refresh=useCallback(()=>{
  if(!trigger.current)return;
  const next=readMenuPlacement(trigger.current,align,side,content?.current);
  setPlacement(old=>JSON.stringify(old)===JSON.stringify(next)?old:next);
 },[trigger,align,side,content]);
 useLayoutEffect(()=>{
  if(!active||!trigger.current)return;let frame=0;
  const update=()=>{cancelAnimationFrame(frame);frame=requestAnimationFrame(refresh);};
  const stop=autoUpdate(trigger.current,content?.current??trigger.current,refresh,{animationFrame:true});
  window.visualViewport?.addEventListener('resize',update);window.visualViewport?.addEventListener('scroll',update);
  return()=>{cancelAnimationFrame(frame);stop();
   window.visualViewport?.removeEventListener('resize',update);window.visualViewport?.removeEventListener('scroll',update);};
 },[active,refresh,trigger,content]);
 return {placement,refresh};
}

export function assignRef<T>(ref:Ref<T>|undefined,value:T|null){if(typeof ref==='function')ref(value);else if(ref)ref.current=value;}
