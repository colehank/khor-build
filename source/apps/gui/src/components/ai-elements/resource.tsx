import {attachmentName} from '@/lib/message-attachments';
import {Bubble,BubbleContent} from '@/components/ui/ai/bubble';
import {ImagePreview} from '@/components/ImagePreview';
import {useEffect,useMemo,useRef,useState} from 'react';
import {downloadableResource,saveResource} from '@/lib/resource-download';
import type {AcpResource} from '@/lib/acp-view';
import {inlineMediaSource,inlineMediaKind,resourceFilePath} from '@/lib/chat-media';
import {Button} from '@/components/ui/button';
import { Dialog, TaskOverlay, DialogHeader, DialogTitle, DialogBody } from '@/components/ui/dialog';
import {useWindowNarrow} from '@/hooks/use-narrow';
import {useLinkHome} from '@/views/linkHome';
import {linkIntent} from '@/lib/content-link-intent';
import {assertPageUrl,openSystemUrl} from '@/lib/client-opener';
export function AgentResource({item,onOpenFile}:{item:AcpResource;onOpenFile:(path:string)=>void}){
 const content=<ResourceContent item={item} onOpenFile={onOpenFile}/>;
 return item.author==='user'?<div role="article" aria-label="你" data-chat-user-message data-chat-resource-author="user" className="flex flex-col items-end py-row">
  <Bubble align="end" variant="muted" className="w-full max-w-[min(80%,var(--container-sm))]"><BubbleContent className="w-full p-0">{content}</BubbleContent></Bubble>
 </div>:<div data-chat-resource-author={item.author??'agent'}>{content}</div>;
}
export function ResourceContent({item,onOpenFile}:{item:AcpResource;onOpenFile:(path:string)=>void}){
 const kind=inlineMediaKind(item);
 const source=useMemo(()=>inlineMediaSource(item),[item.kind,item.mime,item.data]);
 const [open,setOpen]=useState(false),[failed,setFailed]=useState(false);
 const saving=useRef<AbortController|null>(null),[busy,setBusy]=useState(false),[saveError,setSaveError]=useState('');
 const save=()=>{if(saving.current||!item.data)return;const owner=new AbortController();saving.current=owner;setBusy(true);setSaveError('');
  void saveResource(item.data,item.mime,owner.signal).catch(error=>{if(!owner.signal.aborted&&!(error instanceof DOMException&&error.name==='AbortError')){setSaveError('附件未能存储，请重试');console.warn('Attachment save failed',String(error).slice(0,512));}}).finally(()=>{if(saving.current===owner){saving.current=null;setBusy(false);}});};
 const saveButton=downloadableResource(item.data)&&<Button size="sm" variant="ghost" disabled={busy} onClick={save}>{busy?'正在准备':'存储附件'}</Button>;
 const home=useLinkHome(),path=resourceFilePath(item.uri),name=item.name||'附件';
 useEffect(()=>{setFailed(false);setOpen(false);setSaveError('');setBusy(false);return()=>{saving.current?.abort();saving.current=null;};},[source,item.uri,item.data]);
 if(source&&kind==='audio'&&!failed)return <div><audio data-chat-audio controls preload="none" aria-label={name} src={source} onError={()=>setFailed(true)}/>{saveButton}{saveError&&<p role="alert" className="text-caption text-destructive">{saveError}</p>}</div>;
 if(source&&kind==='video'&&!failed)return <div className="max-w-sm"><video data-chat-video className="aspect-video w-full rounded-md bg-fill" controls playsInline preload="none" aria-label={name} src={source} onError={()=>setFailed(true)}/>{saveButton}{saveError&&<p role="alert" className="text-caption text-destructive">{saveError}</p>}</div>;
 if(source&&kind==='image')return <>
  <MessageImage source={source} name={name} onOpen={()=>setOpen(true)}/>
  <ResourcePreview item={item} open={open} onOpenChange={setOpen} onOpenFile={onOpenFile}/>
 </>;
 return <div data-chat-resource className="rounded-md bg-fill px-row py-in text-callout">
  <span>{name}</span>{saveButton}{saveError&&<p role="alert" className="text-caption text-destructive">{saveError}</p>}{failed&&<p role="status" className="text-caption text-muted-foreground">附件无法打开</p>}
  {path?<Button size="sm" variant="ghost" onClick={()=>onOpenFile(path)}>打开文件</Button>:item.uri&&/^https?:\/\//i.test(item.uri)?<Button size="sm" variant="ghost" onClick={event=>{
    const url=item.uri!;assertPageUrl(url);if(linkIntent(event)==='system')void openSystemUrl(url).catch(()=>setFailed(true));else if(home?.openPage)home.openPage(url);else void openSystemUrl(url).catch(()=>setFailed(true));
  }}>打开链接</Button>:<p className="text-caption text-muted-foreground">{item.data?'此媒体暂无法预览':'源内容不可用'}</p>}
 </div>;
}


/** Sent ACP/native attachments use the same viewer as standalone media. */
export function ResourcePreview({item,open,onOpenChange,onOpenFile}:{item:AcpResource;open:boolean;onOpenChange:(open:boolean)=>void;onOpenFile:(path:string)=>void}){
 const narrow=useWindowNarrow(),kind=inlineMediaKind(item),source=useMemo(()=>inlineMediaSource(item),[item.kind,item.mime,item.data]);
 const name=attachmentName(item),image=kind==='image'&&!!source;
 return <Dialog open={open} onOpenChange={onOpenChange}><TaskOverlay data-image-resource-preview={image||undefined} data-image-lightbox={image||undefined}
  className={image?'image-preview-dialog':undefined} purpose="preview" presentation={image?(narrow?'fullscreen':'modal'):undefined} initialHeight="fit" maxHeight="large">
  <DialogHeader><DialogTitle className="min-w-0 truncate">{name}</DialogTitle></DialogHeader>
  <DialogBody className={image?'image-preview-body overflow-hidden':undefined}>
   {image?<ImagePreview source={source!} name={name} fit={!narrow} onStaged={()=>onOpenChange(false)} viewerActions={{close:()=>onOpenChange(false)}}/>:<ResourceContent item={item} onOpenFile={onOpenFile}/>}
  </DialogBody>
 </TaskOverlay></Dialog>;
}


/** Embedded resources and machine files share one inline image presentation. */
export function MessageImage({source,name,onOpen,path}:{source:string;name:string;onOpen:()=>void;path?:string}){
 const [failed,setFailed]=useState(false),[decodedSource,setDecodedSource]=useState<string|null>(null);
 useEffect(()=>setFailed(false),[source]);
 return <button type="button" data-chat-media-preview data-chat-file={path} aria-label={`查看图片：${name}`} disabled={failed}
  className="relative grid aspect-[4/3] w-full max-w-sm place-items-center overflow-hidden rounded-md bg-fill" onClick={onOpen}>
  {failed?<span role="status" className="text-caption text-muted-foreground">附件无法打开</span>:
   <img data-chat-image loading="lazy" className={`absolute inset-0 h-full w-full rounded-md object-contain transition-opacity duration-150 motion-reduce:transition-none ${decodedSource===source?'opacity-100':'opacity-0'}`} alt={name} src={source} onLoad={()=>setDecodedSource(source)} onError={()=>setFailed(true)}/>}
 </button>;
}
