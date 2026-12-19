import {Menu,type MenuEntry as SdkEntry} from 'glisse';
import {cloneElement,useCallback,useLayoutEffect,useMemo,useRef,useState,type CSSProperties,type HTMLAttributes,type ReactElement,type ReactNode} from 'react';
import {createPortal} from 'react-dom';
import {IconBack,IconCheck,IconChevronRight} from '@/components/icons';
import {gui} from '@/gen/catalog';
import {cn} from '@/lib/utils';
import {assignRef,useMenuPlacement} from './menu-placement';
import {retireSdkMenu,useMenuDismiss,useMenuOwner,useMenuReleaseGuard} from './menu-owner';
import {useOverlayPortalContainer} from './overlay-portal';

export type ActionMenuItem={
  label:ReactNode;icon?:ReactNode;disabled?:boolean;destructive?:boolean;
  checked?:boolean;role?:'menuitemradio'|'menuitemcheckbox';
  heading?:boolean;note?:boolean;className?:string;mark?:Record<string,string|boolean|undefined>;
  title?:string;description?:string;
  keepOpen?:boolean;closeOnResolve?:boolean;disclosure?:boolean;back?:boolean;
  onSelect?:()=>unknown;
  items?:ActionMenuEntry[];
};
export type ActionMenuEntry=ActionMenuItem|'separator';

/** Glisse owns rows, highlight, keyboard, lifecycle and dismissal. This
 * adapter supplies only the contracts absent from 1.0.2: checked metadata,
 * persistent choices and nested pages. No parallel menu surface/controller. */
export function sdkMenuItems(items:ActionMenuEntry[]):SdkEntry[]{
  const icons=items.some(item=>item!=='separator'&&item.icon!=null&&!item.back);
  return items.map(item=>item==='separator'?item:{
    label:<MenuItemLabel item={item} inlineIcon={!icons?item.icon:undefined}/>,
    icon:icons?item.icon:undefined,disabled:item.disabled||item.heading||item.note,destructive:item.destructive,
    onSelect:item.onSelect,
  });
}

/** Ref commit precedes the SDK's layout read. Applying row geometry later in
 * a MutationObserver gives its spring a stale destination and leaks text. */
function MenuItemLabel({item,inlineIcon}:{item:ActionMenuItem;inlineIcon?:ReactNode}){
  const bind=useCallback((node:HTMLSpanElement|null)=>{const row=node?.closest<HTMLElement>('.lg-menu-item');if(row)decorateMenuRow(row,item);},[item]);
  return <span ref={bind} data-menu-item-label style={{display:'contents'}}>
    {inlineIcon&&<span className="lg-menu-icon" aria-hidden>{inlineIcon}</span>}{item.label}
    {item.checked!==undefined&&<span data-menu-check aria-hidden>{item.checked&&<IconCheck/>}</span>}
    {(item.items||item.disclosure)&&<span data-menu-next aria-hidden><IconChevronRight/></span>}
  </span>;
}

export function decorateMenu(card:HTMLElement,items:ActionMenuEntry[]){
  card.dataset.khorGlisse='menu';
  for(const row of card.querySelectorAll<HTMLElement>('.lg-menu-item')){
    const item=items[Number(row.dataset.index)];if(!item||item==='separator')continue;
    decorateMenuRow(row,item);
  }
}

function decorateMenuRow(row:HTMLElement,item:ActionMenuItem){
  row.dataset.menuRow='';row.className=cn('lg-menu-item',item.className);
  row.setAttribute('role',item.heading||item.note?'presentation':item.role??'menuitem');
  if(item.checked!==undefined){row.setAttribute('aria-checked',String(item.checked));row.dataset.state=item.checked?'checked':'unchecked';}
  else {row.removeAttribute('aria-checked');delete row.dataset.state;}
  if(item.heading)row.dataset.menuHeading='';else delete row.dataset.menuHeading;
  if(item.note)row.dataset.menuDescription='';else delete row.dataset.menuDescription;
  if(item.disabled)row.dataset.disabled='';else delete row.dataset.disabled;
  if(item.title)row.title=item.title;else row.removeAttribute('title');
  if(item.description)row.setAttribute('aria-description',item.description);else row.removeAttribute('aria-description');
  // SDK reuses its keyed row buttons as a menu page changes. Clear marks
  // from the preceding page instead of leaking an option's identity.
  for(const key of (row.dataset.menuMarks??'').split(' ').filter(Boolean))row.removeAttribute(key);
  const marks=Object.entries(item.mark??{}).filter(([,value])=>value!==undefined);
  for(const [key,value] of marks)row.setAttribute(key,String(value));
  row.dataset.menuMarks=marks.map(([key])=>key).join(' ');
}

type TriggerProps=HTMLAttributes<HTMLElement>&{disabled?:boolean;ref?:React.Ref<HTMLElement>;icon?:ReactNode};
type Props={
  trigger:ReactElement;items:ActionMenuEntry[];label:string;
  open?:boolean;onOpenChange?:(open:boolean)=>void;
  align?:'start'|'end';side?:'top'|'bottom';width?:string;
  presentation?:'adjacent'|'selection';
  contentProps?:HTMLAttributes<HTMLDivElement>&Record<`data-${string}`,unknown>;
  contentRef?:React.Ref<HTMLDivElement>;
  onCloseAutoFocus?:(event:Event)=>void;
  onInteractOutside?:(event:Event)=>void;
  footer?:ReactNode;
};

/** Keep the real business trigger (and its ref) in its original group. A
 * source-sized SDK anchor lives in the owning overlay layer, so Sidebar
 * clipping and quiet composer buttons can share the actual SDK Menu. */
export function ActionMenu({trigger,items,label,open:controlled,onOpenChange,align,side,width,presentation='adjacent',contentProps,contentRef,onCloseAutoFocus,onInteractOutside,footer}:Props){
  const [local,setLocal]=useState(false),open=controlled??local,[present,setPresent]=useState(open);
  const source=useRef<HTMLElement|null>(null),card=useRef<HTMLDivElement|null>(null),host=useRef<HTMLDivElement|null>(null);
  const [element,setElement]=useState<HTMLDivElement|null>(null),[surface,setSurface]=useState<HTMLDivElement|null>(null),[page,setPage]=useState<ActionMenuEntry[][]>([]);
  const latest=useRef({open,onOpenChange,onCloseAutoFocus,onInteractOutside,items});latest.current={open,onOpenChange,onCloseAutoFocus,onInteractOutside,items};
  const pointerOpen=useRef<boolean|null>(null),outside=useRef(false),closed=useRef(!open),opened=useRef(false),starting=useRef(false);
  const initialFocusMoved=useRef(false);
  const parentFocus=useRef<number[]>([]),restoreFocus=useRef<number|null>(null);
  const highlightGeometry=useRef<{card:HTMLElement;rows:string}|null>(null);
  const change=useCallback((next:boolean)=>{setLocal(next);latest.current.onOpenChange?.(next);},[]);
  const container=useOverlayPortalContainer();
  const measured=useMemo(()=>({current:surface}),[surface]);
  useMenuReleaseGuard(measured,open);
  // The caller owns the selector's meaning. Dependent setting pages keep
  // its native origin instead of moving beside the trigger mid-interaction.
  const selection=presentation==='selection'&&!footer;
  const {placement,refresh}=useMenuPlacement(source,open,align,side,measured);
  const back=()=>{restoreFocus.current=parentFocus.current.pop()??null;setPage(old=>old.slice(0,-1));};
  const visible:ActionMenuEntry[]=page.length?[{label:gui.back,icon:<IconBack/>,back:true,keepOpen:true,onSelect:back,mark:{'data-menu-back':true,'data-menu-page-back':true}},'separator',...page.at(-1)!]:items;
  const visibleRef=useRef(visible);visibleRef.current=visible;
  useMenuOwner(open,source,()=>{retireSdkMenu(card.current);change(false);});
  useMenuDismiss(open,source,card,()=>{outside.current=true;card.current?.dispatchEvent(new KeyboardEvent('keydown',{key:'Tab'}));change(false);},onInteractOutside);
  useLayoutEffect(()=>{initialFocusMoved.current=false;},[open]);
  useLayoutEffect(()=>{
    if(open){
      closed.current=false;outside.current=false;setPresent(true);refresh();
      if(card.current?.dataset.phase==='leaving'){
        card.current.removeAttribute('data-menu-superseded');host.current?.querySelector<HTMLButtonElement>(':scope > button')?.click();
      }
    }
    else if(card.current?.dataset.phase==='open')card.current.dispatchEvent(new KeyboardEvent('keydown',{key:'Tab'}));
  },[open,refresh]);
  const done=useCallback(()=>{
    if(closed.current)return;closed.current=true;change(false);
    const event=new Event('closeAutoFocus',{cancelable:true});latest.current.onCloseAutoFocus?.(event);
    if(!event.defaultPrevented&&!outside.current)requestAnimationFrame(()=>{
      // A person can focus the next field during the exit spring. Delayed
      // restoration must not steal that focus and close its new Combobox.
      const active=source.current?.ownerDocument.activeElement;
      const moved=active&&active!==source.current?.ownerDocument.body&&active!==source.current&&!host.current?.contains(active);
      if(!latest.current.open&&!outside.current&&!moved)source.current?.focus({preventScroll:true});
    });
  },[change]);
  const bind=useCallback((node:HTMLDivElement|null)=>{host.current=node;setElement(node);},[]);
  useLayoutEffect(()=>{
    if(!element)return;
    const button=element.querySelector<HTMLButtonElement>(':scope > button');
    if(!button)return;button.tabIndex=-1;button.setAttribute('aria-hidden','true');
    const sync=()=>{
      const next=element.querySelector<HTMLDivElement>(':scope > .lg-menu-card');
      const fresh=next!==card.current;
      card.current=next;setSurface(old=>old===next?old:next);assignRef(contentRef,next);
      if(next){
        for(const [key,value] of Object.entries(contentProps??{}))if(!key.startsWith('on')&&key!=='className'&&key!=='style'&&value!==undefined)next.setAttribute(key,String(value));
        next.dataset.menuFrame='';next.dataset.slot='dropdown-menu-content';
        next.className=cn('lg-menu-card',contentProps?.className);
        Object.assign(next.style,contentProps?.style);
        decorateMenu(next,visibleRef.current);
        if(fresh)refresh();
        if(next.dataset.phase==='open'){opened.current=true;starting.current=false;}
        if(next.dataset.phase==='leaving'&&opened.current)done();
      }else if(opened.current){setPresent(false);setPage([]);parentFocus.current=[];restoreFocus.current=null;opened.current=false;starting.current=false;}
    };
    const watch=new MutationObserver(sync);watch.observe(element,{childList:true,subtree:true,attributes:true,attributeFilter:['data-phase']});
    sync();
    if(latest.current.open&&!opened.current&&!starting.current){starting.current=true;button.click();}
    return()=>{watch.disconnect();assignRef(contentRef,null);};
  },[element,contentRef,contentProps,done,refresh]);
  useLayoutEffect(()=>{if(card.current)decorateMenu(card.current,visible);},[visible]);
  useLayoutEffect(()=>{
    const menu=card.current;if(!menu){highlightGeometry.current=null;return;}
    // Parent polling often recreates the items array without changing a row.
    // Resetting the SDK here would turn every subsequent hover into its first
    // (unanimated) highlight. Only a real layout change needs stale geometry cleared.
    const rows=Array.from(menu.querySelectorAll<HTMLElement>('.lg-menu-item'),row=>[row.offsetLeft,row.offsetTop,row.offsetWidth,row.offsetHeight].join(',')).join(';');
    if(highlightGeometry.current?.card===menu&&highlightGeometry.current.rows===rows)return;
    highlightGeometry.current={card:menu,rows};
    // The SDK keeps its hover plate across item/page changes. Opacity zero
    // still contributes the old row's bounds to a shorter page's scroller.
    // Reset its current row through the SDK listener, then remove only the
    // stale plate geometry before paint. The next pointer move owns it again.
    menu.dispatchEvent(new PointerEvent('pointerleave',{pointerType:'mouse'}));
    const plate=menu.querySelector<HTMLElement>('.lg-menu-plate');
    for(const property of ['width','height','transform'])plate?.style.removeProperty(property);
    refresh();
  },[items,page,refresh]);
  useLayoutEffect(()=>{
    if(!card.current||(!page.length&&restoreFocus.current===null))return;
    const target=restoreFocus.current===null?'.lg-menu-item:not(:disabled):not([data-menu-back])':`.lg-menu-item[data-index="${restoreFocus.current}"]`;
    card.current.querySelector<HTMLElement>(target)?.focus({preventScroll:true});restoreFocus.current=null;
  },[page]);
  useLayoutEffect(()=>{
    if(!surface||!open||!selection)return;
    // SDK Menu's opening effect focuses its first row. A single-value
    // picker starts on its current value after that effect has completed.
    const frame=requestAnimationFrame(()=>{
      // Initial selection yields once the person has started navigating.
      // A delayed opening frame must not refocus an offscreen current value.
      if(initialFocusMoved.current||!latest.current.open||card.current!==surface)return;
      surface.querySelector<HTMLElement>('.lg-menu-item[aria-checked="true"]:not(:disabled)')?.focus({preventScroll:true});
    });
    return()=>cancelAnimationFrame(frame);
  },[surface,open,selection]);
  const original=trigger.props as TriggerProps;
  const attach=useCallback((node:HTMLElement|null)=>{source.current=node;assignRef(original.ref,node);},[original.ref]);
  const sourceTrigger=cloneElement(trigger as ReactElement<TriggerProps>,{
    ref:attach,'aria-haspopup':'menu','aria-expanded':open,
    ...{'data-menu-source-open':open||undefined,'data-menu-source-covered':open&&selection||undefined},
    onPointerDown:event=>{original.onPointerDown?.(event);pointerOpen.current=latest.current.open;},
    onClick:event=>{original.onClick?.(event);if(!event.defaultPrevented&&!original.disabled){change(!(pointerOpen.current??latest.current.open));pointerOpen.current=null;}},
    onKeyDown:event=>{original.onKeyDown?.(event);if(!event.defaultPrevented&&(event.key==='ArrowDown'||event.key==='ArrowUp')){event.preventDefault();change(true);}},
  });
  const at=source.current?.getBoundingClientRect();
  const capture=(event:React.MouseEvent<HTMLDivElement>)=>{
    const row=(event.target as HTMLElement).closest<HTMLElement>('.lg-menu-item');if(!row||!card.current?.contains(row))return;
    const item=visibleRef.current[Number(row.dataset.index)];if(!item||item==='separator'||item.disabled||item.heading||item.note)return;
    if(item.items){event.stopPropagation();parentFocus.current.push(Number(row.dataset.index));setPage(old=>[...old,item.items!]);return;}
    if(item.keepOpen){event.stopPropagation();const result=item.onSelect?.();if(item.closeOnResolve&&result instanceof Promise)void result.then(()=>{outside.current=true;retireSdkMenu(card.current);},()=>{});}
  };
  return <>{sourceTrigger}{present&&at&&createPortal(<Menu ref={bind} aria-label={label}
    data-khor-glisse data-glisse-component="menu" data-sdk-menu-anchor
    data-menu-side={placement.side}
    data-menu-presentation={selection?'selection':undefined}
    className="khor-glisse-menu" align={placement.align==='start'?'start':'end'}
    style={{position:'fixed',left:at.left,top:at.top,width:at.width,height:at.height,...placement.style,...(width?{'--menu-width':width}:{}),direction:source.current?getComputedStyle(source.current).direction:undefined} as CSSProperties}
    icon={original.icon??null}
    items={sdkMenuItems(visible)} onClickCapture={capture}
    onPointerDownCapture={()=>{initialFocusMoved.current=true;}}
    onKeyDownCapture={event=>{
      initialFocusMoved.current=true;
      contentProps?.onKeyDown?.(event);if(event.defaultPrevented)return;
      if(event.key==='ArrowLeft'&&page.length){event.preventDefault();event.stopPropagation();back();}
      if(event.key==='ArrowRight'){
        const row=(event.target as HTMLElement).closest<HTMLElement>('.lg-menu-item'),item=row?visibleRef.current[Number(row.dataset.index)]:undefined;
        if(row&&item&&item!=='separator'&&item.items&&!item.disabled){event.preventDefault();event.stopPropagation();parentFocus.current.push(Number(row.dataset.index));setPage(old=>[...old,item.items!]);}
      }
    }}
    onFocusCapture={event=>contentProps?.onFocus?.(event as React.FocusEvent<HTMLDivElement>)}
  />,container??document.body)}{footer&&surface&&present&&createPortal(<MenuControls>{footer}</MenuControls>,surface.querySelector('.lg-menu-content')!)}</>;
}

/** Inline form actions are not menu rows. Keep their native input events out
 * of the SDK row-drag listener while they share its one menu surface. */
function MenuControls({children}:{children:ReactNode}){
  const ref=useRef<HTMLDivElement|null>(null);
  useLayoutEffect(()=>{const node=ref.current!;const stop=(event:Event)=>{if(!(event instanceof KeyboardEvent)||event.key!=='Escape')event.stopPropagation();};
    node.addEventListener('pointerdown',stop);node.addEventListener('keydown',stop);return()=>{node.removeEventListener('pointerdown',stop);node.removeEventListener('keydown',stop);};},[]);
  return <div ref={ref} data-menu-controls onClick={event=>event.stopPropagation()}>{children}</div>;
}
