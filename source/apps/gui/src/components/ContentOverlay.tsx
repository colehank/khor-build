/** FilePage and FilesPane own their insets and navigation. Mobile content
 * uses the app page sheet; desktop previews keep the ordinary task modal. */
import {useLayoutEffect,useState,type ReactNode,type CSSProperties} from 'react';
import * as DialogPrimitive from '@radix-ui/react-dialog';
import {Dialog,DialogOverlay,DialogTitle,TaskOverlay} from '@/components/ui/dialog';
import {useWindowNarrow} from '@/hooks/use-narrow';
import {useContentSheet} from '@/hooks/use-content-sheet';
import {keyboardCover} from '@/lib/viewport';
import {ContentSheetSurface} from '@/components/ContentSheetSurface';
import {useOverlayPortalContainer} from '@/components/ui/overlay-portal';
import {gui} from '@/gen/catalog';
import './content-overlay.css';

type Props={id?:string;open:boolean;title:string;onClose:()=>void;children:ReactNode;fit?:boolean};
export function ContentOverlay({open,title,onClose,children,fit=false,...attributes}:Props){
 const narrow=useWindowNarrow();
 if(narrow)return open?<ContentPageSheet {...attributes} title={title} onClose={onClose}>{children}</ContentPageSheet>:null;
  return <Dialog open={open} onOpenChange={open=>{if(!open)onClose();}}>{open&&<TaskOverlay {...attributes} data-content-reader-overlay={!fit||undefined} data-content-fit={fit||undefined} layout="content" purpose="preview" initialHeight={fit?'fit':'large'} maxHeight="large" className="flex min-h-0 min-w-0 flex-col gap-0 overflow-hidden" style={{backgroundColor:'var(--canvas-solid)',paddingInline:0,paddingBottom:0,paddingTop:0}} onOpenAutoFocus={event=>{event.preventDefault();(event.target as HTMLElement).focus({preventScroll:true});}} onCloseAutoFocus={event=>event.preventDefault()}>
  <DialogTitle className="sr-only">{title}</DialogTitle>
  {children}
 </TaskOverlay>}</Dialog>;
}

/** Full content keeps the existing page-pan owner and Radix focus boundary. */
function ContentPageSheet({title,onClose,children,...attributes}:Omit<Props,'open'>){
 // A native task makes the page behind it inert. Keep this page-pan
 // owner in that task's top layer when previewing a pending attachment.
 const container=useOverlayPortalContainer();
 const [el,setEl]=useState<HTMLDivElement|null>(null),[detent,setDetent]=useState<'half'|'full'>('full');
 useContentSheet(el,setDetent,onClose,()=>({height:window.innerHeight,foot:keyboardCover(),top:0}));
 useLayoutEffect(()=>{
  if(!el)return;
  const sync=()=>el.style.setProperty('--content-sheet-bottom',`${keyboardCover()}px`);
  sync();window.addEventListener('resize',sync);window.visualViewport?.addEventListener('resize',sync);
  return()=>{window.removeEventListener('resize',sync);window.visualViewport?.removeEventListener('resize',sync);};
 },[el]);
 return <DialogPrimitive.Root open onOpenChange={open=>{if(!open)onClose();}}><DialogPrimitive.Portal container={container}>
  <DialogOverlay/>
  <DialogPrimitive.Content asChild aria-describedby={undefined} onOpenAutoFocus={event=>{event.preventDefault();(el??event.target as HTMLElement)?.focus({preventScroll:true});}} onCloseAutoFocus={event=>event.preventDefault()}>
   <ContentSheetSurface {...attributes} ref={setEl} data-content-overlay data-place-sheet data-detent={detent}
     style={{'--place-sheet-full':1} as CSSProperties} className="fixed inset-x-0 bottom-0 z-50 flex min-h-0 min-w-0 flex-col overflow-hidden outline-none"
     onFocusCapture={event=>{if((event.target as Element).closest('input,textarea,[contenteditable=true]'))setDetent('full');}}>
    <DialogPrimitive.Title className="sr-only">{title}</DialogPrimitive.Title>
    <button data-place-grab className="mobile-content-grab" aria-label={detent==='half'?gui.content_expand_sheet:gui.content_collapse_sheet} onClick={()=>setDetent(detent==='half'?'full':'half')}><span/></button>
    {children}
   </ContentSheetSurface>
  </DialogPrimitive.Content>
 </DialogPrimitive.Portal></DialogPrimitive.Root>;
}
