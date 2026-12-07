import {useCallback,useId,useLayoutEffect,useRef,useState,type CSSProperties,type RefObject,type Ref} from 'react';
import {autoUpdate} from '@floating-ui/dom';
import {anotherMenuOwns} from './menu-owner';

type Align='start'|'center'|'end';
type Side='top'|'right'|'bottom'|'left';
export function menuExpansionSource(trigger:HTMLElement){
 const wide=parseFloat(getComputedStyle(trigger).getPropertyValue('--menu-wide'))||320;
 let capsule:HTMLElement|null=null;
 for(let node:HTMLElement|null=trigger;node;node=node.parentElement){
  if(node!==trigger&&node.matches('[data-menu-frame],.lg-menu-card'))break;
  const kind=node.dataset.menuExpansion;
  if(kind==='source')return {element:trigger,kind:'source' as const};
  // A title/search row is layout, not a menu source. Only a bounded, explicitly
  // grouped set of controls can be replaced; long bars keep their context.
  if((kind==='group'||kind==='capsule')&&node.getBoundingClientRect().width<=wide){
   if(kind==='group')return {element:node,kind:'group' as const};
   if(kind==='capsule'&&!capsule)capsule=node;
  }
 }
 return capsule?{element:capsule,kind:'group' as const}:{element:trigger,kind:'source' as const};
}
/** Shared placement policy, not a second floating/menu controller. Radix still
 * resolves collisions; SDK Menu still owns its in-place surface and spring. */
export function readMenuPlacement(trigger:HTMLElement,align?:Align,side?:Side,content?:HTMLElement|null){
 const style=getComputedStyle(trigger),token=(name:string,fallback:number)=>parseFloat(style.getPropertyValue(name))||fallback;
 const edge=token('--menu-edge',8),view=window.visualViewport;
 const left=view?.offsetLeft??0,top=view?.offsetTop??0,width=view?.width??window.innerWidth,height=view?.height??window.innerHeight;
 const source=menuExpansionSource(trigger),at=source.element.getBoundingClientRect(),button=trigger.getBoundingClientRect();
 const sdk=trigger.closest('.khor-glisse-menu')?.getBoundingClientRect()??button;
 const boundary=trigger.closest('[data-chat-box],[data-workspace-navigation],[data-pane-bar],[data-content-toolbar],[data-session-bar],[data-float-nav],[data-side-l0]')?.getBoundingClientRect();
 // Preferred margins cannot cut through the source itself. Inherit a toolbar's
 // closer edge while keeping the menu inside the visible viewport.
 const safe={left:Math.min(edge,Math.max(0,at.left-left)),right:Math.min(edge,Math.max(0,left+width-at.right)),
  top:Math.min(edge,Math.max(0,at.top-top)),bottom:Math.min(edge,Math.max(0,top+height-at.bottom))};
 const availableWidth=Math.max(0,width-safe.left-safe.right),desired=Math.max(token('--menu-width',280),Math.min(at.width,availableWidth));
 const rtl=style.direction==='rtl',middle=boundary?boundary.left+boundary.width/2:left+width/2;
 let held=align??((at.left+at.width/2<middle)!==rtl?'start':'end');
 const room=(value:Align)=>value==='center'?availableWidth:(value==='end')!==rtl?at.right-left-safe.left:left+width-safe.right-at.left;
 if(held!=='center'&&room(held)<desired){const other=held==='start'?'end':'start';if(room(other)>room(held))held=other;}
 let bottom=top+height-safe.bottom;
 for(const dock of document.querySelectorAll<HTMLElement>('[data-float-nav]')){
  if(dock.getClientRects().length&&!dock.contains(trigger)&&!dock.closest('[data-screen-under],[inert]'))bottom=Math.min(bottom,dock.getBoundingClientRect().top-edge);
 }
 const above=at.bottom-top-safe.top,below=bottom-at.top;
 const wanted=content?Math.max(content.offsetHeight,content.querySelector<HTMLElement>('.lg-menu-content')?.scrollHeight??0):0;
 // A requested side is a preference, not permission to shrink a header menu
 // to one row. Measure natural content, even after a previous height cap.
 let direction=side??(below<wanted&&above>below?'top':'bottom');
 if(direction==='top'&&above<wanted&&below>above)direction='bottom';
 else if(direction==='bottom'&&below<wanted&&above>below)direction='top';
 const blockRoom=!content?Math.max(above,below):direction==='top'?above:direction==='bottom'?below:height-safe.top-safe.bottom;
 const shift=direction==='top'?Math.max(0,at.bottom-bottom):Math.max(0,top+safe.top-at.top);
 // Match the card's actual max-width. Computing its origin from the larger
 // preferred width pushes edge menus outside the viewport after CSS caps them.
 const visibleWidth=Math.min(desired,availableWidth,room(held));
 const inline=held==='center'?at.left+(at.width-visibleWidth)/2:(held==='end')!==rtl?at.right-visibleWidth:at.left;
 const alignOffset=held==='center'?at.left+at.width/2-button.left-button.width/2:(held==='end')!==rtl?button.right-at.right:at.left-button.left;
 return {anchor:{left:button.left,top:button.top,width:button.width,height:button.height},scope:source.kind,width:desired,availableWidth,align:held,alignOffset,side:direction,
  sideOffset:direction==='top'?button.top-at.bottom+shift:direction==='bottom'?at.top-button.bottom+shift:edge,
  collisionPadding:{...safe,bottom:Math.max(safe.bottom,top+height-bottom)},
  style:{'--menu-available-width':`${availableWidth}px`,'--menu-inline-room':`${Math.max(0,room(held))}px`,
   '--menu-bottom-shift':`${Math.max(0,top+safe.top-at.top)}px`,'--menu-top-shift':`${Math.max(0,at.bottom-bottom)}px`,
   '--menu-sdk-inline':`${inline-sdk.left}px`,'--menu-sdk-down':`${at.top-sdk.top+Math.max(0,top+safe.top-at.top)}px`,
   '--menu-sdk-up':`${sdk.bottom-at.bottom+Math.max(0,at.bottom-bottom)}px`,
   '--menu-available-height':`${Math.max(0,Math.min(height*.6,blockRoom))}px`,'--menu-source-width':`${at.width}px`,'--menu-source-height':`${at.height}px`} as CSSProperties};
}

export function useMenuPlacement(trigger:RefObject<HTMLElement|null>,active:boolean,align?:Align,side?:Side,content?:RefObject<HTMLElement|null>){
 const owner=useId(),restoreVersion=useRef(0);
 const [placement,setPlacement]=useState<ReturnType<typeof readMenuPlacement>>({anchor:{left:0,top:0,width:0,height:0},scope:'source',width:280,availableWidth:Infinity,align:align??'end',alignOffset:0,side:side??'bottom',sideOffset:0,
  collisionPadding:{top:8,left:8,right:8,bottom:8},style:{}});
 const refresh=useCallback(()=>{
  if(!trigger.current)return;
  const next=readMenuPlacement(trigger.current,align,side,content?.current);
  setPlacement(old=>JSON.stringify(old)===JSON.stringify(next)?old:next);
 },[trigger,align,side,content]);
 useLayoutEffect(()=>{
  if(!active||!trigger.current)return;let frame=0;
  const button=trigger.current,source=menuExpansionSource(button),group=source.element!==button,version=++restoreVersion.current;
  let outside=false;
  if(group)source.element.setAttribute('data-menu-expanded',owner);
  const away=(event:PointerEvent)=>{const target=event.target as Node;if(!source.element.contains(target)&&!content?.current?.contains(target))outside=true;};
  if(group)document.addEventListener('pointerdown',away,true);
  const update=()=>{cancelAnimationFrame(frame);frame=requestAnimationFrame(refresh);};
  // The same mature observer utility Radix uses also tracks moving anchors
  // during viewport/keyboard animations, without observing closed menus.
  const stop=autoUpdate(button,content?.current??source.element,refresh,{animationFrame:true});
  const hostSize=new ResizeObserver(refresh);if(group)hostSize.observe(source.element);
  window.visualViewport?.addEventListener('resize',update);window.visualViewport?.addEventListener('scroll',update);
  return()=>{cancelAnimationFrame(frame);stop();hostSize.disconnect();document.removeEventListener('pointerdown',away,true);
   if(group&&source.element.getAttribute('data-menu-expanded')===owner){
    source.element.removeAttribute('data-menu-expanded');
    requestAnimationFrame(()=>{if(!outside&&!anotherMenuOwns(button)&&restoreVersion.current===version&&!source.element.hasAttribute('data-menu-expanded')&&button.isConnected&&document.activeElement===document.body)button.focus({preventScroll:true});});
   }
   window.visualViewport?.removeEventListener('resize',update);window.visualViewport?.removeEventListener('scroll',update);};
 },[active,refresh,trigger,content,owner]);
 return {placement,refresh};
}

export function assignRef<T>(ref:Ref<T>|undefined,value:T|null){if(typeof ref==='function')ref(value);else if(ref)ref.current=value;}
