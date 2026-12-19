/** Shared image reading surface. The annotation engine is loaded only on intent. */
import {lazy,Suspense,useContext,useEffect,useMemo,useRef,useState,type CSSProperties,type ReactNode} from 'react';
import {createPortal} from 'react-dom';
import {Button,type ButtonProps} from '@/components/ui/button';
import {GlassItem} from '@/components/Glass';
import {IconDownload,IconEye,IconMinus,IconPencil,IconPlus} from '@/components/icons';
import {useCoarse} from '@/hooks/use-coarse';
import {TaskActions} from '@/components/ui/dialog';
import {downloadableResource,saveResource} from '@/lib/resource-download';
import {usePinch} from '@/hooks/use-pinch';
import {PreviewZoom} from '@/components/PreviewZoom';
import {ImageAnnotationSource} from '@/components/ImageAnnotationTarget';
import {readImageAnnotation,watchImageAnnotation,type ImageAnnotation} from '@/lib/image-annotations';
import {askOpenSession} from '@/lib/composer-handoff';
import './image-annotation.css';
const Editor=lazy(()=>import('@/components/ImageAnnotationEditor'));
export type ImageViewerActions={close:()=>void;extra?:ReactNode};
function ImageTool({grouped,...props}:ButtonProps&{grouped:boolean}){
 return grouped?<GlassItem tip={false} {...props}/>:<Button size="icon" variant="ghost" {...props}/>;
}
export function ImagePreview({source,name,kind='image',onStaged,toolbarSeat,viewerActions,fit=false}:{source:string;name:string;kind?:string;onStaged?:()=>void;toolbarSeat?:HTMLElement|null;viewerActions?:ImageViewerActions;fit?:boolean}){
 const coarse=useCoarse();
 const [viewerTools,setViewerTools]=useState<HTMLDivElement|null>(null);
 const toolSeat=viewerActions?viewerTools:toolbarSeat;
 const ownedKey=useContext(ImageAnnotationSource)?.annotation;
 const [record,setRecord]=useState<ImageAnnotation|null>(null),[editing,setEditing]=useState(false),[original,setOriginal]=useState(false);
 const [loading,setLoading]=useState(true),[attempt,setAttempt]=useState(0);
 const [error,setError]=useState('');
 const [ratio,setRatio]=useState(1),[saving,setSaving]=useState(false),[saveError,setSaveError]=useState('');
 const writer=useRef<AbortController|null>(null);
 const shown=record?(original?record.source:record.rendered):source;
 const bytes=useMemo(()=>{const match=/^data:([^;,]+);base64,([\s\S]*)$/.exec(shown);return match&&downloadableResource(match[2])?{mime:match[1],data:match[2]}:null;},[shown]);
 useEffect(()=>{setSaveError('');setSaving(false);return()=>{writer.current?.abort();writer.current=null;};},[shown]);
 const save=async()=>{
  if(!bytes||writer.current)return;const controller=new AbortController();writer.current=controller;setSaving(true);setSaveError('');
  try{await saveResource(bytes.data,bytes.mime,controller.signal);}catch(reason){if(!controller.signal.aborted)setSaveError(`图片未能保存：${reason instanceof Error?reason.message:String(reason)}`);}
  finally{if(writer.current===controller){writer.current=null;setSaving(false);}}
 };
 const zoom=useRef<((factor:number)=>void)|null>(null),pinch=usePinch(zoom);
 useEffect(()=>{
  if(editing)return;
  if(!ownedKey){setRecord(null);setOriginal(false);setLoading(false);setError('');return;}
  let generation=0,live=true;
  const refresh=()=>{
   const ticket=++generation;setLoading(true);setRecord(null);setOriginal(false);setError('');
   void readImageAnnotation(ownedKey).then(value=>{if(live&&ticket===generation){setRecord(value);setLoading(false);}},()=>{if(live&&ticket===generation){setError('已保存的标注未能读取');setLoading(false);}});
  };
  refresh();const unwatch=watchImageAnnotation(ownedKey,refresh);
  return()=>{live=false;unwatch();};
 },[source,ownedKey,attempt,editing]);
 const annotateButton=useRef<HTMLButtonElement|null>(null),returnFocus=useRef(false);
 useEffect(()=>{
  if(editing)returnFocus.current=true;
  else if(!editing&&returnFocus.current&&annotateButton.current&&!annotateButton.current.disabled){annotateButton.current.focus({preventScroll:true});returnFocus.current=false;}
 },[editing,toolSeat,loading]);
 const grouped=!!toolSeat?.closest('[data-glass-capsule],[data-image-lightbox-actions]');
 const fullscreen=!!toolSeat?.closest('[data-image-lightbox-actions]');
 const tools=<div data-image-preview-tools role="group" aria-label="图片操作" className="flex flex-none items-center gap-xxs">
  {fullscreen&&!coarse&&<>
   <ImageTool grouped aria-label="缩小" title="缩小" onClick={()=>zoom.current?.(.8)}><IconMinus/></ImageTool>
   <ImageTool grouped aria-label="放大" title="放大" onClick={()=>zoom.current?.(1.25)}><IconPlus/></ImageTool>
  </>}
  <ImageTool ref={annotateButton} grouped={grouped} data-image-annotate aria-label={record?'继续标注':'标注'} title={record?'继续标注':'标注'} disabled={loading||!!error} onClick={()=>setEditing(true)}><IconPencil/></ImageTool>
  {bytes&&<ImageTool grouped={grouped} data-image-save aria-label="保存图片" title="保存图片" disabled={loading||!!error} loading={saving} onClick={()=>void save()}><IconDownload/></ImageTool>}
  {record&&<ImageTool grouped={grouped} aria-label={original?'查看标注':'查看原图'} title={original?'查看标注':'查看原图'} onClick={()=>setOriginal(!original)}><IconEye/></ImageTool>}
 </div>;
 return <div data-image-preview data-image-editing={editing||undefined} data-image-fit={fit||undefined} className="image-preview-surface relative flex min-h-0 min-w-0 flex-1 flex-col" style={{'--image-preview-ratio':ratio} as CSSProperties}>
  {viewerActions&&!editing&&<TaskActions close={<Button size="icon" onClick={viewerActions.close}>关闭</Button>} headerTools={<><div ref={setViewerTools} className="flex items-center"/>{viewerActions.extra}</>}/>}
  {!editing&&(toolSeat?createPortal(tools,toolSeat):toolSeat===undefined?<div className="flex flex-none justify-end px-row py-in">{tools}</div>:null)}
  {error&&<span role="status" className="px-row text-caption text-muted-foreground">{error} <button className="underline" onClick={()=>setAttempt(value=>value+1)}>重试</button></span>}
  {saveError&&<p role="alert" className="px-row text-caption text-destructive">{saveError}</p>}
  <div data-image-viewport aria-hidden={editing||undefined} inert={editing||undefined} className={`${editing?'invisible absolute inset-0':'relative flex-1'} flex min-h-0 items-center justify-center overflow-hidden p-row`}>
   <img key={original?'original':'marked'} ref={pinch} data-look={kind} src={shown} alt={name} onLoad={event=>{const image=event.currentTarget;if(image.naturalHeight)setRatio(image.naturalWidth/image.naturalHeight);}}
    className="max-h-full max-w-full object-contain data-[image-pan=ready]:cursor-grab data-[image-pan=dragging]:cursor-grabbing"/>
   {!fullscreen&&<PreviewZoom onZoom={step=>zoom.current?.(step>0?1.25:.8)}/>}
  </div>
  {editing&&<Suspense fallback={<div role="status" className="px-row py-in text-caption text-muted-foreground">加载中{viewerActions?<TaskActions cancel={<Button onClick={()=>setEditing(false)}>取消</Button>}/>:<Button onClick={()=>setEditing(false)}>取消</Button>}</div>}><Editor taskChrome={!!viewerActions} source={record?.source??source} name={record?.name??name} existing={record} onClose={()=>setEditing(false)}
   onStaged={target=>{setEditing(false);setRecord(null);setOriginal(false);onStaged?.();askOpenSession(target.id);}}/></Suspense>}
 </div>;
}
