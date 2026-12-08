import {useEffect,useRef,useState} from 'react';
import {fetchDevices,nativeFolders,said,termPickFolders,termDropForget,type DeviceRow} from '@/api';
import {addAttachments,deviceAttachments,includesAttachment,pathAttachment,type Attachment} from '@/lib/term-attachments';
import {ContentOverlay} from '@/components/ContentOverlay';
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
export function ComposerAttachmentPicker({open,machine,initial,existing,into,onInto,onCancel,onConfirm}:{
 open:boolean;machine:string|null;initial:Attachment[];existing:Attachment[];into:string|null;onInto:(path:string|null)=>void;onCancel:()=>void;onConfirm:(entries:Attachment[])=>void;
}){
 return open?<Picker key="picker" {...{machine,initial,existing,into,onInto,onCancel,onConfirm}}/>:null;
}
function Picker({machine,initial,existing,into,onInto,onCancel,onConfirm}:Omit<Parameters<typeof ComposerAttachmentPicker>[0],'open'>){
 const narrow=useWindowNarrow(),files=useRef<HTMLInputElement>(null),folders=useRef<HTMLInputElement>(null);
 const [selected,setSelected]=useState(()=>initial),[devices,setDevices]=useState<DeviceRow[]>([]),[place,setPlace]=useState<AttachmentPlace|null>(null),[preview,setPreview]=useState<Attachment|null>(null),[error,setError]=useState<string|null>(null),[picking,setPicking]=useState(false);
 const owned=useRef<Attachment[]>([]),committed=useRef(false),mounted=useRef(true);
 useEffect(()=>{let live=true;void fetchDevices().then(rows=>{if(live)setDevices(rows);},error=>{if(live)setError(said(error));});return()=>{live=false;mounted.current=false;if(!committed.current)void termDropForget(owned.current.filter(source=>source.native).map(source=>source.path)).catch(()=>{});};},[]);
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
 const needsTransfer=selected.some(source=>source.device||source.native||source.from!==machine);
 const sources=machinesFor(devices,machine).filter(device=>!device.me);
 return <ContentOverlay open title="添加附件" onClose={onCancel} data-attachment-picker data-file-transfer-dialog>
  <header className="flex min-h-touch shrink-0 items-center gap-in px-row py-in">
   <Button variant="ghost" data-file-picker-cancel onClick={onCancel}>取消</Button>
   <span className="min-w-0 flex-1 truncate text-center text-headline">添加附件</span>
   <Button variant="primary" data-file-picker-confirm disabled={!selected.length||picking} onClick={()=>{committed.current=true;onConfirm(selected);}}>确认</Button>
  </header>
  {place?<DirectoryBody key={place.machine.id+' '+(place.root?.key??'')} place={place} onClose={()=>setPlace(null)} selected={own} inherited={entry=>inherited(entry)||fixed(entry)} onToggle={toggle} onOpen={setPreview} busy={false} addressTop={!narrow}/>:
   <ScrollArea className="min-h-0 flex-1" bar={0} viewportClassName="px-row">
    <section className="pb-row" aria-label="本机">
     <h3 className="py-in text-caption text-muted-foreground">本机</h3>
     <div className="grid grid-cols-2 gap-row"><AttachmentEntry label="文件" icon={<IconFile/>} mark="device" disabled={false} onClick={()=>files.current?.click()}/><AttachmentEntry label="文件夹" icon={<IconFiles/>} mark="folder" disabled={picking} onClick={()=>void pickFolders()}/></div>
    </section>
    <section className="pb-row" aria-label="其他设备"><h3 className="pb-in text-caption text-muted-foreground">其他设备</h3>
     {sources.map(device=><button key={device.id} type="button" data-files-machine={device.name} onClick={()=>setPlace({machine:device,path:''})} className="flex min-h-touch w-full items-center gap-row rounded-md px-in py-in text-left text-body hover:bg-fill"><MachineAvatar face={device.face} className="size-kind-mark flex-none"/><span className="min-w-0 flex-1 truncate">{device.shown}</span></button>)}
    </section>
    {selected.length>0&&<section aria-label="已选文件"><AttachmentList items={selected.map(source=>({...source,source,detail:source.device?'待传输':source.shown+' · '+source.path}))} onOpen={key=>{const source=selected.find(item=>item.key===key);if(source)setPreview(source);}} onRemove={key=>setSelected(now=>now.filter(item=>item.key!==key))}/></section>}
   </ScrollArea>}
  {needsTransfer&&<div data-files-destination className="shrink-0 px-row py-in"><AttachmentDestination machineLabel machine={machine} into={into} onInto={onInto}/></div>}
  {error&&<p role="alert" className="px-row py-in text-caption text-destructive">{error}</p>}
  <input type="file" data-files-input multiple hidden ref={files} onChange={event=>{addFiles([...event.target.files??[]],false);event.target.value='';}}/>
  <input type="file" data-files-folder-input multiple hidden {...{webkitdirectory:''}} ref={folders} onChange={event=>{addFiles([...event.target.files??[]],true);event.target.value='';}}/>
  <AttachmentFile entry={preview} devices={devices} onClose={()=>setPreview(null)}/>
 </ContentOverlay>;
}
