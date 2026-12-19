import * as React from 'react';
import {ContextMenu as GlassContextMenu,type ContextMenuProps} from 'glisse';
import {sdkMenuItems,decorateMenu,type ActionMenuEntry} from './action-menu';
import {assignRef} from './menu-placement';
import {retireSdkMenu,useMenuDismiss,useMenuOwner,useMenuReleaseGuard} from './menu-owner';

type Props=Omit<ContextMenuProps,'items'>&{items:ActionMenuEntry[];contentProps?:React.HTMLAttributes<HTMLDivElement>&Record<`data-${string}`,unknown>;onAfterClose?:()=>void};
export const AppContextMenu = React.forwardRef<HTMLDivElement, Props>(function AppContextMenu({items,contentProps,onAfterClose,...props}, ref) {
  const source=React.useRef<HTMLDivElement|null>(null),[surface,setSurface]=React.useState<HTMLElement|null>(null);
  const card=React.useMemo(()=>({current:surface}),[surface]);
  const bind=React.useCallback((node:HTMLDivElement|null)=>{source.current=node;assignRef(ref,node);},[ref]);
  useMenuReleaseGuard(card,!!surface);
  useMenuOwner(!!surface,source,()=>retireSdkMenu(surface));
  useMenuDismiss(!!surface,source,card,()=>surface?.dispatchEvent(new KeyboardEvent('keydown',{key:'Tab'})),undefined,false);
  React.useEffect(()=>{
    if(!surface?.parentElement)return;
    const watch=new MutationObserver(()=>{if(!surface.isConnected){setSurface(old=>old===surface?null:old);onAfterClose?.();}});
    watch.observe(surface.parentElement,{childList:true});return()=>watch.disconnect();
  },[surface,onAfterClose]);
  React.useLayoutEffect(()=>{if(!surface)return;decorateMenu(surface,items);for(const [key,value] of Object.entries(contentProps??{}))if(!key.startsWith('on')&&key!=='className'&&value!==undefined)surface.setAttribute(key,String(value));},[surface,items,contentProps]);
  return <GlassContextMenu ref={bind} items={sdkMenuItems(items)} data-slot="app-context-menu" data-khor-glisse data-glisse-component="context-menu" {...props}
    onClickCapture={event=>{
      props.onClickCapture?.(event);if(event.isPropagationStopped())return;
      const row=(event.target as HTMLElement).closest<HTMLElement>('.lg-menu-item');if(!row)return;
      const item=items[Number(row.dataset.index)];if(!item||item==='separator'||item.disabled||item.heading||item.note||!item.keepOpen)return;
      event.stopPropagation();const result=item.onSelect?.();if(item.closeOnResolve&&result instanceof Promise)void result.then(()=>retireSdkMenu(surface),()=>{});
    }}
    onFocusCapture={event=>{props.onFocusCapture?.(event);const card=(event.target as HTMLElement).closest<HTMLElement>('.lg-context-menu-card');if(card)setSurface(card);}}
    onOpenChange={next=>{if(next)queueMicrotask(()=>{const card=Array.from(source.current?.ownerDocument.querySelectorAll<HTMLElement>('.lg-context-menu-card[data-phase=open]')??[]).filter(card=>card.getAttribute('aria-label')===props['aria-label']).at(-1);if(card)setSurface(card);});props.onOpenChange?.(next);}}/>;
});

/** Terminal renderers report a secondary-click point instead of a DOM row.
 * Dispatch that existing input to the same SDK context controller. */
export function PointContextMenu({point,label,items,contentProps,onClose}:{point:{x:number;y:number};label:string;items:ActionMenuEntry[];contentProps?:Props['contentProps'];onClose:()=>void}){
  const anchor=React.useRef<HTMLSpanElement|null>(null);
  React.useLayoutEffect(()=>{anchor.current?.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,button:2,clientX:point.x,clientY:point.y}));},[point.x,point.y]);
  return <AppContextMenu aria-label={label} items={items} className="contents" contentProps={contentProps} onAfterClose={onClose}>
    <span ref={anchor} aria-hidden style={{position:'fixed',left:point.x,top:point.y,width:'var(--hair)',height:'var(--hair)',pointerEvents:'none'}}/>
  </AppContextMenu>;
}
