import {useEffect,useId,useLayoutEffect,useRef,useState,type ReactNode} from 'react';
import {autoUpdate,computePosition,flip,hide,offset,shift,size} from '@floating-ui/dom';
import {OverlayPortal} from '@/components/ui/overlay-portal';
import {useMenuOwner} from '@/components/ui/menu-owner';
import {cssTimeMs} from '@/lib/css-time';
import {useFieldDismiss} from '@/hooks/use-field-dismiss';
import {GlassSurface} from '@/components/GlassSurface';
import {IconChevronDown} from '@/components/icons';
import {AttachmentCover} from './AttachmentList';

export type AttachmentCoverData={key:string;name:string;thumb?:string|null;dir?:boolean};

/** Fly each visible cover between its place in the pile and its own preview. */
function moveAttachmentCovers(button: HTMLElement, details: HTMLElement, opening: boolean) {
  const list = details.querySelector<HTMLElement>('[data-attachment-disclosure-list]');
  const pile = button.querySelector<HTMLElement>('[data-attachment-chip]');
  if (!list || !pile) return;
  if (opening) list.scrollTop = 0;
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  const origin = pile.getBoundingClientRect();
  const viewport = list.getBoundingClientRect();
  const style = getComputedStyle(button);
  const duration = cssTimeMs(style.getPropertyValue('--dur-240'));
  const easing = style.getPropertyValue('--ease-move').trim();
  const icons = list.querySelectorAll<HTMLElement>('[data-attachment-art]');
  pile.querySelectorAll<HTMLElement>('[data-attachment-chip-face]').forEach((face, index) => {
    const target = icons[index];
    if (!target) return;
    const box = target.getBoundingClientRect();
    const x = box.x + box.width / 2;
    const y = box.y + box.height / 2;
    if (y < viewport.top || y > viewport.bottom || !box.height) return;
    const previous = face.getAnimations()[0];
    const current = getComputedStyle(face).transform;
    previous?.cancel();
    const stacked = getComputedStyle(face).transform;
    const dx = x - origin.x - origin.width / 2;
    const dy = y - origin.y - origin.height / 2;
    const scale = target.offsetWidth / face.offsetWidth;
    const expanded = `translate(${dx}px, ${dy}px) scale(${scale})`;
    target.getAnimations().forEach(animation => animation.cancel());
    target.animate([{opacity: 0}, {opacity: 0}], {duration});
    face.animate([
      { transform: previous ? current : opening ? stacked : expanded, opacity: 1 },
      { transform: opening ? expanded : stacked, opacity: 1 },
    ], { duration, easing });
  });
}

/** One attachment pile and disclosure for drafts and sent messages. */
export function AttachmentDisclosure({kind,count,covers,failed=false,regions,children,onSingleOpen}:{
 kind:'composer'|'message';count:number;covers:AttachmentCoverData[];failed?:boolean;onSingleOpen?:()=>void;
 regions?:()=>Array<HTMLElement|null>;children:ReactNode|((close:()=>void)=>ReactNode);
}){
 const [open,setOpen]=useState<boolean|null>(null),[retained,setRetained]=useState(false);
 const composer=kind==='composer',direct=count===1&&onSingleOpen!==undefined;
 const trigger=useRef<HTMLButtonElement>(null),details=useRef<HTMLDivElement>(null),id=useId();
 const focusDetails=useRef(false);
 useMenuOwner(open===true,trigger,()=>setOpen(false));
 useEffect(()=>{if(open){setRetained(true);return;}if(!retained)return;
  const duration=details.current?cssTimeMs(getComputedStyle(details.current).getPropertyValue('--dur-240')):0;
  const timer=setTimeout(()=>setRetained(false),Number.isFinite(duration)?duration:0);return()=>clearTimeout(timer);
 },[open,retained]);
 useFieldDismiss(open===true,()=>trigger.current?.closest('[aria-hidden="true"],[inert]')?[document.body]:[trigger.current,details.current,...(regions?.()??[])],()=>setOpen(false));
 // Sent lists escape virtual rows. Floating UI handles the reading window's
 // fixed header/composer; opening a file list never moves the transcript.
 useLayoutEffect(()=>{
  const anchor=trigger.current,panel=details.current;
  if(composer||!open||!anchor||!panel)return;
  let live=true,arrived=false;panel.style.visibility='hidden';
  const update=async()=>{
   const scroller=anchor.closest<HTMLElement>('[data-chat-scroll],[data-machine-chat-scroll]');
   const host=anchor.closest<HTMLElement>('[data-message-attachment-host]');
   if(!scroller||!host)return;
   const css=getComputedStyle(scroller),box=scroller.getBoundingClientRect();
   const gap=parseFloat(css.getPropertyValue('--gap-in'))||0;
   const top=box.top+(parseFloat(css.scrollPaddingTop)||parseFloat(css.getPropertyValue('--band-h'))||0);
   const bottom=box.bottom-(parseFloat(css.scrollPaddingBottom)||0);
   const rootBoundary={x:box.left,y:top,width:box.width,height:Math.max(0,bottom-top)};
   const collision={boundary:[] as Element[],rootBoundary,padding:gap};
   const placed=await computePosition(anchor,panel,{strategy:'fixed',placement:'top-start',middleware:[offset(gap),flip(collision),shift(collision),size({...collision,apply({availableHeight,availableWidth,elements}){
    if(!live)return;
    elements.floating.style.width=`${Math.max(0,Math.min(host.getBoundingClientRect().width,availableWidth))}px`;
    elements.floating.style.setProperty('--attachment-available-height',`${Math.max(0,availableHeight)}px`);
   }}),hide(collision)]});
   if(live){
    Object.assign(panel.style,{left:`${placed.x}px`,top:`${placed.y}px`});
    if(placed.middlewareData.hide?.referenceHidden)panel.style.visibility='hidden';else panel.style.removeProperty('visibility');
    if(!arrived){
     arrived=true;moveAttachmentCovers(anchor,panel,true);
     if(focusDetails.current){focusDetails.current=false;panel.querySelector<HTMLButtonElement>('button')?.focus({preventScroll:true});}
    }
   }
  };
  const stop=autoUpdate(anchor,panel,update);
  return()=>{live=false;stop();};
 },[composer,open]);
 useLayoutEffect(()=>{if(open!==null&&(composer||!open)&&trigger.current&&details.current)moveAttachmentCovers(trigger.current,details.current,open);},[composer,open]);
 useEffect(()=>{if(count===0||direct)setOpen(null);},[count,direct]);
 if(!count)return null;
 const name=covers[0]?.name??'附件',label=count===1?`附件：${name}`:`${count} 个附件`;
 const disclosure=<GlassSurface bare={!open&&!retained} ref={details} id={id} role="region" aria-label="附件详情" data-attachment-details
   data-composer-attachment-details={composer||undefined} data-message-attachment-details={!composer||undefined}
   data-expanded={open||undefined} className="absolute z-10 rounded-xl text-popover-foreground" inert={!open}
   onKeyDown={event=>{if(event.key!=='Escape'||event.defaultPrevented||!event.currentTarget.contains(event.target as Node))return;event.stopPropagation();setOpen(false);trigger.current?.focus({preventScroll:true});}}>
   {open!==null&&(typeof children==='function'?children(()=>setOpen(false)):children)}
  </GlassSurface>;
 return <>
  <button ref={trigger} type="button" data-attachment-preview data-composer-attachment-preview={composer||undefined}
   data-composer-attachment-count={composer?count:undefined} data-message-attachment-preview={!composer||undefined}
   data-attachment-count={count} data-attachment-failed={failed||undefined} aria-label={failed?`${label}，发送失败`:label}
   aria-controls={direct?undefined:id} aria-expanded={direct?undefined:open===true}
   onMouseDown={event=>{const field=document.activeElement;if(field?.matches('[data-composer-text], [data-composer-editor] [contenteditable]')&&field.closest('[data-chat-box]')===event.currentTarget.closest('[data-chat-box]'))event.preventDefault();}}
   onClick={event=>{if(count===1&&onSingleOpen){onSingleOpen();return;}focusDetails.current=!composer&&event.detail===0;setOpen(current=>!current);}}
   onKeyDown={event=>{if(event.key==='Escape'&&open){event.stopPropagation();setOpen(false);}}}
   className="absolute -top-in left-row z-20 flex h-glass-btn max-w-[min(70%,20ch)] items-center gap-in rounded-md text-callout focus-visible:outline-2 focus-visible:outline-ring">
   <span aria-hidden="true" data-attachment-chip data-stacked={count>1||undefined}>{covers.map(({key,...item})=><AttachmentCover key={key} {...item} stacked/>)}</span>
   <span data-attachment-toggle-label className="flex min-w-0 items-center gap-xxs">
    {count===1&&<span className="truncate rounded-md border bg-popover px-xxs">{name}</span>}
    {count>1&&<span aria-hidden className="rounded-full border bg-popover px-xxs tabular-nums">{count}</span>}
    {failed&&<span aria-hidden className="min-w-0 truncate text-destructive">发送失败</span>}
    {open&&<IconChevronDown centred className="size-kind-mark flex-none text-muted-foreground"/>}
   </span>
  </button>
  {composer?disclosure:open!==null&&<OverlayPortal>{disclosure}</OverlayPortal>}
 </>;
}
