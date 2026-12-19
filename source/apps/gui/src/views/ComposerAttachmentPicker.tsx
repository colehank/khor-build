import {useEffect,useRef,useState} from 'react';
import {fetchDevices,nativeFolders,said,termPickFolders,termDropForget,type DeviceRow} from '@/api';
import {addAttachments,deviceAttachments,includesAttachment,pathAttachment,type Attachment} from '@/lib/term-attachments';
import {ImageAnnotationTarget} from '@/components/ImageAnnotationTarget';
import {Dialog,DialogTitle,TaskOverlay} from '@/components/ui/dialog';
import './composer-attachment-picker.css';
import {ScrollArea} from '@/components/ScrollArea';
import {MachineAvatar} from '@/components/Avatar';
import {Button} from '@/components/ui/button';
import {IconFile,IconFiles} from '@/components/icons';
import {useWindowNarrow} from '@/hooks/use-narrow';
import {AttachmentList} from '@/views/AttachmentList';
import {AttachmentFile} from '@/views/AttachmentFile';
import {AttachmentDestination,AttachmentEntry,DirectoryBody,machinesFor,type AttachmentPlace} from '@/views/TermFiles';

/** Selection is private until Confirm. Cancellation never starts delivery or
 * edits the retained draft; the confirmed per-file jobs outlive this picker. */
export function ComposerAttachmentPicker({open,id,machine,initial,existing,into,onInto,onCancel,onConfirm,destinationBusy=false}:{
 open:boolean;id?:string;machine:string|null;initial:Attachment[];existing:Attachment[];into:string|null;onInto:(path:string|null)=>void;onCancel:()=>void;onConfirm:(entries:Attachment[])=>void;destinationBusy?:boolean;
}){
 return open?<Picker key="picker" {...{id,machine,initial,existing,into,onInto,onCancel,onConfirm,destinationBusy}}/>:null;
}
function Picker({id,machine,initial,existing,into,onInto,onCancel,onConfirm,destinationBusy=false}:Omit<Parameters<typeof ComposerAttachmentPicker>[0],'open'>){
 const narrow=useWindowNarrow(),files=useRef<HTMLInputElement>(null),folders=useRef<HTMLInputElement>(null);
 const [selected,setSelected]=useState(()=>initial),[devices,setDevices]=useState<DeviceRow[]>([]),[place,setPlace]=useState<AttachmentPlace|null>(null),[preview,setPreview]=useState<Attachment|null>(null),[error,setError]=useState<string|null>(null),[picking,setPicking]=useState(false);
 const owned=useRef<Attachment[]>([]),committed=useRef(false),mounted=useRef(true);
 useEffect(()=>{mounted.current=true;let live=true;void fetchDevices().then(rows=>{if(live)setDevices(rows);},error=>{if(live)setError(said(error));});return()=>{live=false;mounted.current=false;if(!committed.current)void termDropForget([...initial,...owned.current].filter(source=>source.native).map(source=>source.path)).catch(()=>{});};},[]);
 const own=(entry:Attachment)=>selected.some(item=>item.key===entry.key)||existing.some(item=>item.key===entry.key);
 const inherited=(entry:Attachment)=>[...selected,...existing].some(item=>includesAttachment(item,entry));
 const fixed=(entry:Attachment)=>existing.some(item=>item.key===entry.key||includesAttachment(item,entry));
 const toggle=(entry:Attachment)=>{if(fixed(entry)||inherited(entry))return;setSelected(now=>now.some(item=>item.key===entry.key)?now.filter(item=>item.key!==entry.key):addAttachments(now,[entry]));};
 const add=(entries:Attachment[])=>{owned.current.push(...entries);setSelected(now=>addAttachments(now,entries));};
 const addFiles=(picked:File[],directory:boolean)=>{if(!picked.length)return;try{add(deviceAttachments(picked,directory,'这台设备'));setError(null);}catch(error){setError(said(error));}};
 const pickFolders=async()=>{
  if(!nativeFolders()){folders.current?.click();return;}
  setPicking(true);try{const paths=await termPickFolders();if(!mounted.current){void termDropForget(paths).catch(()=>{});return;}add(paths.map(path=>pathAttachment(path,null,'这台设备',true,null,true)));}catch(error){if(mounted.current)setError(said(error));}finally{if(mounted.current)setPicking(false);}
 };
 const browse=(source:Attachment)=>{const device=devices.find(device=>source.from?device.name===source.from:device.me);if(device)setPlace({machine:device,path:source.device?'/':source.path,root:source.device?source:undefined});};
 const needsTransfer=selected.some(source=>source.device||source.native||source.from!==machine);
 const sources=machinesFor(devices,machine).filter(device=>!device.me);
 return <Dialog open onOpenChange={open=>{if(!open)onCancel();}}><TaskOverlay id={id} purpose="selection" layout="content" initialHeight={place?'large':'fit'} maxHeight="large" data-attachment-picker data-file-transfer-dialog data-picker-browsing={!!place||undefined} className="gap-0 overflow-hidden" onOpenAutoFocus={event=>event.preventDefault()} onCloseAutoFocus={event=>event.preventDefault()}>
  <DialogTitle className="sr-only">添加附件</DialogTitle>
  <header className="flex min-h-touch shrink-0 items-center gap-in px-row py-in">
   <Button variant="ghost" data-file-picker-cancel onClick={onCancel}>取消</Button>
   <span className="min-w-0 flex-1 truncate text-center text-headline">添加附件</span>
   <Button variant="primary" data-file-picker-confirm disabled={!selected.length||picking} onClick={()=>{committed.current=true;void termDropForget([...initial,...owned.current].filter(source=>source.native&&!selected.some(item=>item.key===source.key)).map(source=>source.path)).catch(()=>{});onConfirm(selected);}}>确认</Button>
  </header>
  {place?<DirectoryBody key={place.machine.id+' '+(place.root?.key??'')} place={place} onClose={()=>setPlace(null)} selected={own} inherited={entry=>inherited(entry)||fixed(entry)} onToggle={toggle} onOpen={setPreview} busy={false} addressTop={!narrow}/>:
   <ScrollArea data-picker-sources className="min-h-0" bar={0} viewportClassName="px-row">
    <section className="pb-row" aria-label="本机">
     <h3 className="py-in text-caption text-muted-foreground">本机</h3>
     <div className="grid grid-cols-2 gap-row"><AttachmentEntry label="文件" icon={<IconFile/>} mark="device" disabled={false} onClick={()=>files.current?.click()}/><AttachmentEntry label="文件夹" icon={<IconFiles/>} mark="folder" disabled={picking} onClick={()=>void pickFolders()}/></div>
    </section>
    <section className="pb-row" aria-label="其他设备"><h3 className="pb-in text-caption text-muted-foreground">其他设备</h3>
     {sources.map(device=><button key={device.id} type="button" data-files-machine={device.name} onClick={()=>setPlace({machine:device,path:''})} className="flex min-h-touch w-full items-center gap-row rounded-md px-in py-in text-left text-body hover:bg-fill"><MachineAvatar face={device.face} className="size-kind-mark flex-none"/><span className="min-w-0 flex-1 truncate">{device.shown}</span></button>)}
    </section>
    {selected.length>0&&<section aria-label="已选文件"><AttachmentList items={selected.map(source=>({...source,source,detail:source.device?'待传输':source.shown+' · '+source.path}))} onOpen={key=>{const source=selected.find(item=>item.key===key);if(source)source.dir?browse(source):setPreview(source);}} onRemove={key=>setSelected(now=>now.filter(item=>item.key!==key))}/></section>}
   </ScrollArea>}
  {needsTransfer&&<div data-files-destination className="shrink-0 px-row py-in"><AttachmentDestination machineLabel machine={machine} into={into} onInto={onInto} busy={destinationBusy}/></div>}
  {error&&<p role="alert" className="px-row py-in text-caption text-destructive">{error}</p>}
  <input type="file" data-files-input multiple hidden ref={files} onChange={event=>{addFiles([...event.target.files??[]],false);event.target.value='';}}/>
  <input type="file" data-files-folder-input multiple hidden {...{webkitdirectory:''}} ref={folders} onChange={event=>{addFiles([...event.target.files??[]],true);event.target.value='';}}/>
  <ImageAnnotationTarget value={null}><AttachmentFile entry={preview} devices={devices} onClose={()=>setPreview(null)}/></ImageAnnotationTarget>
 </TaskOverlay></Dialog>;
}
