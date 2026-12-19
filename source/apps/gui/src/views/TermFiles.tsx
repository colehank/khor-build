/** An attachment selection panel with the existing file browser and preview. */
import {useEffect,useLayoutEffect,useMemo,useRef,useState,type RefObject} from 'react';
import {createPortal} from 'react-dom';
import {fetchDevices,nativeFolders,said,termDropForget,termPickFolders,type DeviceRow} from '@/api';
import {MachineAvatar} from '@/components/Avatar';
import {IconBack,IconFile,IconFiles,IconClose} from '@/components/icons';
import {AttachmentPanelTabs} from '@/components/AttachmentPanelTabs';
import {ScrollArea} from '@/components/ScrollArea';
import {ContentSearch} from '@/components/ContentSearch';
import {ContentDeck,ContentPill,PillFace} from '@/components/ContentDeck';
import {MachineFace} from '@/components/SessionFace';
import {Button} from '@/components/ui/button';
import {ContentOverlay} from '@/components/ContentOverlay';
import {GlassCircle} from '@/components/Glass';
import {gui} from '@/gen/catalog';
import type {DirListing} from '@/gen/bindings/DirListing';
import {deviceAttachments,deviceFolderEntries,includesAttachment,pathAttachment,type Attachment} from '@/lib/term-attachments';
import {keyboardCover,keyboardHeight,holdFoot,footHeld} from '@/lib/viewport';
import {lowerKeyboard,raiseKeyboard} from '@/lib/soft-keyboard';
import {isDown} from '@/lib/topology';
import {hopWord} from '@/words';
import {cn} from '@/lib/utils';
import {useNarrow} from '@/hooks/use-narrow';
import {FilesPane} from '@/views/FilesPane';
import {AttachmentList} from '@/views/AttachmentList';
import {AttachmentFile} from '@/views/AttachmentFile';
import {SendInto} from '@/views/chat-files';
export type FilesRoad = {
  machine: string | null; cwd: string | null;
  selected: Attachment[];
  add: (entries: Attachment[]) => void;
  remove: (entry: Attachment) => void;
  replace?: (entry: Attachment, file: File) => void;
  open?: () => void; close?: () => void; opened?: boolean;
  into?: string | null; onInto?: (path: string | null) => void;
  filesOnly?: boolean;
  onKeys?:()=>void;
  /** Draft pickers already retain the selection; only terminal pickers send it. */
  send?: (entries: Attachment[], into?: string | null) => Promise<boolean>;
  dropFiles: (files: File[]) => void;
  busy: boolean; stopping?: boolean; progress: number | null; cancel?: () => void;
};
export function machinesFor(devices: DeviceRow[], machine: string | null): DeviceRow[] {
  const ours = (d: DeviceRow) => (machine === null ? d.me : d.name === machine);
  const hosting = devices.filter((d) => d.hosts);
  return [...hosting.filter(ours), ...hosting.filter((d) => !ours(d))];
}

type Place={machine:Pick<DeviceRow,'id'|'name'|'me'|'shown'|'face'|'vitals'>;path:string;root?:Attachment};
export type AttachmentPlace=Place;
type PickerProps = {
 id?:string;
 keyboardManaged?:boolean;
 open: boolean;
 onClose: () => void;
 road: FilesRoad;
 onSent: () => void;
 viewport?: RefObject<HTMLElement | null>;
 /** GUI panels follow the visible input column; terminal height keeps its viewport owner. */
 alignTo?: RefObject<HTMLElement | null>;
 terminalOverlay?: boolean;
 keyboardBand?: number;
 onBeforeSend?: () => void;
};

export function AttachmentPicker({open,...props}:PickerProps){
 return open?<TermFiles {...props}/>:null;
}
export function TermFiles({road,onClose,onSent,viewport,alignTo,id,keyboardManaged=false,terminalOverlay=false,keyboardBand=0,onBeforeSend}:Omit<PickerProps,'open'>){
 const narrow=useNarrow();
 const picker=useRef<HTMLInputElement>(null),folders=useRef<HTMLInputElement>(null),panel=useRef<HTMLDivElement>(null);
 const [devices,setDevices]=useState<DeviceRow[]>([]),[error,setError]=useState<string|null>(null),[picking,setPicking]=useState(false);
 const [at,setAt]=useState<Place|null>(null),[look,setLook]=useState<Attachment|null>(null);
 const sending=useRef(false),mounted=useRef(true);
 const restore=useRef<HTMLElement|null>(null),oldHold=useRef<number|null>(null);
 const [height]=useState(()=>keyboardBand || keyboardCover()||footHeld()||keyboardHeight());
 useLayoutEffect(()=>{
  const sheet=panel.current;if(!sheet)return;
  let watched:HTMLElement[]=[];
  const sync=()=>{
   const host=viewport?.current??null;
   const anchor=alignTo?.current??null,targets=[...new Set([host,anchor].filter((node):node is HTMLElement=>!!node))];
   for(const node of watched)if(!targets.includes(node))observer.unobserve(node);
   for(const node of targets)if(!watched.includes(node))observer.observe(node);
   watched=targets;
   const rect=host?.getBoundingClientRect(),bounds=anchor?.getClientRects().length?anchor.getBoundingClientRect():rect;
   const left=Math.max(0,bounds?.left??0),right=Math.min(window.innerWidth,bounds?.right??window.innerWidth);
   const width=right-left;
   sheet.style.left=(width>0?left:0)+'px';sheet.style.width=(width>0?width:window.innerWidth)+'px';
   // With no reserved keyboard space, cover part of the terminal while
   // keeping its key row reachable and its viewport at full height.
   if(terminalOverlay&&!keyboardBand&&rect){
    const panelHeight=Math.min(height,rect.height);
    sheet.style.top=`${rect.bottom-panelHeight}px`;
    sheet.style.height=`${panelHeight}px`;
    sheet.style.setProperty('--attachment-panel-height',`${panelHeight}px`);
   }
  };
  const observer=new ResizeObserver(sync);sync();
  const frame=requestAnimationFrame(sync);
  window.addEventListener('resize',sync);window.addEventListener('transitionend',sync,true);window.addEventListener('animationend',sync,true);window.visualViewport?.addEventListener('resize',sync);
  return()=>{cancelAnimationFrame(frame);observer.disconnect();window.removeEventListener('resize',sync);window.removeEventListener('transitionend',sync,true);window.removeEventListener('animationend',sync,true);window.visualViewport?.removeEventListener('resize',sync);};
 },[height,keyboardBand,terminalOverlay,viewport,alignTo]);
 useLayoutEffect(()=>{
  if(terminalOverlay||keyboardManaged)return;
  const field=document.activeElement;oldHold.current=footHeld();
  // Move chrome to the keyboard's edge while the terminal retains its grid.
  // The terminal's fit guard covers this hold and every nested content page.
  const covered=keyboardCover()>0;
  if(narrow||matchMedia('(pointer: coarse)').matches)holdFoot(height);
  if(covered&&field instanceof HTMLElement){restore.current=field;lowerKeyboard(field);}
  else if(field instanceof HTMLElement&&field.matches('input,textarea'))field.blur();
  return()=>{holdFoot(oldHold.current);};
 },[height,narrow,terminalOverlay,keyboardManaged]);
 const finish=(sent=false)=>{if(!keyboardManaged&&!terminalOverlay&&restore.current?.isConnected)raiseKeyboard(restore.current);sent?onSent():onClose();};
 useEffect(()=>{mounted.current=true;let live=true;void fetchDevices().then(rows=>{if(live)setDevices(rows);},e=>{if(live)setError(said(e));});return()=>{live=false;mounted.current=false;};},[]);
 const sources=machinesFor(devices,road.machine).filter(device=>!device.me);
 const own=(entry:Attachment)=>road.selected.some(item=>item.key===entry.key);
 const inherited=(entry:Attachment)=>road.selected.some(item=>includesAttachment(item,entry));
 const toggle=(entry:Attachment)=>{if(road.busy||inherited(entry))return;own(entry)?road.remove(entry):road.add([entry]);};
 const addDevice=(files:File[],dirs:boolean)=>{if(!files.length||road.busy)return;try{road.add(deviceAttachments(files,dirs,gui.machine_here));setError(null);}catch(e){setError(said(e));}};
 const pickFolders=async()=>{
  if(!nativeFolders()){folders.current?.click();return;}
  setPicking(true);try{const paths=await termPickFolders();if(!mounted.current){void termDropForget(paths).catch(()=>{});return;}road.add(paths.map(p=>pathAttachment(p,null,gui.machine_here,true,null,true)));}catch(e){if(mounted.current)setError(said(e));}finally{if(mounted.current)setPicking(false);}
 };
 const machineFor=(entry:Attachment)=>devices.find(d=>entry.from?d.name===entry.from:d.me);
 const browse=(entry:Attachment)=>{const machine=machineFor(entry);if(machine)setAt({machine,path:entry.device?'/':entry.path,root:entry.device?entry:undefined});};
 const send=async()=>{
  if(road.busy||sending.current||!road.selected.length||!road.send)return;
  sending.current=true;setError(null);
  try{
   // A native picker or preview can have taken focus. Restore it during
   // the send press, while the browser can still open the soft keyboard.
   onBeforeSend?.();
   if(await road.send(road.selected,road.into)){if(mounted.current)finish(true);}
   else if(mounted.current)setError('附件未能发送，已保留所选文件，可重试');
  }catch(e){if(mounted.current)setError(said(e));}
  finally{sending.current=false;}
 };
 // GUI uses the conversation canvas, including the input shadow below it.
 // Painting another opaque rectangle here cuts that shadow into a hard seam.
 return <>
{createPortal(<div ref={panel} id={id} role="region" aria-label="附件" data-attachment-picker data-attachment-busy={road.busy ? "" : undefined} data-files-panel style={{height,'--attachment-panel-height':height+'px','--band-h':'0rem'} as import('react').CSSProperties} className={cn("fixed z-40 flex min-h-0 flex-col pt-in pb-safe-bottom",terminalOverlay?"bg-background":"bg-transparent",alignTo?"px-0":"px-base",(!terminalOverlay||keyboardBand>0)&&"bottom-0")} onMouseDown={event=>{
  if(!terminalOverlay||event.button!==0||!document.activeElement?.matches('.xterm-helper-textarea'))return;
  if(event.target instanceof Element&&!event.target.closest('input,textarea,select,[contenteditable=true]'))event.preventDefault();
 }} onKeyDown={e=>{if(e.key==='Escape'&&!road.busy){e.preventDefault();finish();}}}>
  <div data-files-actions className="flex min-h-touch min-w-0 flex-none items-center gap-in pb-in">
   {road.onKeys?<AttachmentPanelTabs value="files" onFiles={()=>{}} onKeys={road.onKeys}/>:<span className="text-headline">添加附件</span>}
   <span className="min-w-0 flex-1"/>
   {road.send?<>
    {road.busy&&road.cancel&&<Button data-files-cancel variant="ghost" disabled={road.stopping} onClick={road.cancel}>取消传输</Button>}
    <Button data-files-send variant={road.selected.length?'primary':'default'} disabled={road.busy||picking||!road.selected.length} onClick={()=>void send()}>{road.busy?'正在发送':`发送${road.selected.length?' ('+road.selected.length+')':''}`}</Button>
   </>:road.selected.length>0&&<span className="flex-none text-caption text-muted-foreground">已选 {road.selected.length}</span>}
   {(!keyboardManaged||terminalOverlay&&!keyboardBand)&&<Button variant="ghost" size="icon" data-files-done aria-label={gui.close} onClick={()=>finish()} icon={<IconClose/>}/>}
  </div>
  <div data-attachment-split data-files-body className="flex min-h-0 flex-1 flex-col overflow-hidden">
   <ScrollArea data-files-source className="min-h-0 flex-1" bar={0}>
      <section data-files-local aria-label="本机" className="pb-in">
       <h3 className="pb-xxs text-caption text-muted-foreground">本机</h3>
       <div className={cn('grid gap-row',road.filesOnly?'grid-cols-1':'grid-cols-2')}>
        <AttachmentEntry label="文件" icon={<IconFile/>} mark="device" disabled={road.busy} onClick={()=>picker.current?.click()}/>
        {!road.filesOnly&&<AttachmentEntry label="文件夹" icon={<IconFiles/>} mark="folder" disabled={road.busy||picking} onClick={()=>void pickFolders()}/>}
       </div>
      </section>
      <section data-files-machines aria-label="其他设备" className="pb-in">
       <h3 className="pb-xxs text-caption text-muted-foreground">其他设备</h3>
       {sources.map(device=><button key={device.id} type="button" data-files-machine={device.name} disabled={road.busy} onClick={()=>setAt({machine:device,path:''})}
         className="flex min-h-touch w-full items-center gap-row rounded-md px-in py-in text-left text-body hover:bg-fill focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-40">
         <MachineAvatar face={device.face} className="size-kind-mark flex-none"/><span className="min-w-0 flex-1 truncate">{device.shown}</span>
         {device.hop==='quiet'&&isDown(device.down_ms)&&<span className="text-caption text-muted-foreground">{hopWord('down')}</span>}
       </button>)}
       {!sources.length&&<p className="py-in text-callout text-muted-foreground">没有可用的设备</p>}
      </section>
      {road.send&&road.selected.length>0&&<section data-files-selection className="pb-in">
        <ScrollArea data-files-selection-scroll viewportClassName="overscroll-contain rounded-md" className="min-h-0 max-h-[calc(var(--attachment-panel-height)/3)]">
          <AttachmentList items={road.selected.map(entry=>({...entry,source:entry,detail:entry.shown}))} busy={road.busy} onOpen={key=>{const entry=road.selected.find(item=>item.key===key);if(entry)entry.dir?browse(entry):setLook(entry);}} onRemove={key=>{const entry=road.selected.find(item=>item.key===key);if(entry)toggle(entry);}}/>
        </ScrollArea>
      </section>}
    </ScrollArea>
  </div>
  <section data-files-destination className="flex min-h-touch min-w-0 flex-none items-center gap-in border-t" aria-label="发送到">
   <span className="flex-none text-caption text-muted-foreground">发送到</span>
   <AttachmentDestination className="min-w-0 flex-1 w-auto border-0" machineLabel machine={road.machine} into={road.into??null} onInto={road.onInto??(()=>{})} busy={road.busy}/>
  </section>
  <input data-files-input ref={picker} type="file" multiple hidden onChange={e=>{addDevice([...(e.target.files??[])],false);e.target.value='';}}/>
  <input data-files-folder-input ref={folders} type="file" multiple hidden {...{webkitdirectory:''}} onChange={e=>{addDevice([...(e.target.files??[])],true);e.target.value='';}}/>
  {error&&<p role="alert" className="text-caption text-destructive">{error}</p>}
  {road.busy&&<p data-files-transfer role="status" className="text-caption text-muted-foreground">{road.progress===null?'正在发送':`正在发送 · ${Math.round(road.progress*100)}%`}</p>}
 </div>,document.body)}
 <AttachmentDirectory place={at} onClose={()=>setAt(null)} selected={own} inherited={inherited} onToggle={toggle} onOpen={setLook} busy={road.busy} filesOnly={road.filesOnly}/>
 <AttachmentFile entry={look} devices={devices} onClose={()=>setLook(null)}/>
 </>;
}

export function AttachmentEntry({label,icon,mark,disabled,onClick}:{label:string;icon:React.ReactNode;mark:string;disabled:boolean;onClick:()=>void}){
 return <button type="button" data-files-pick={mark} disabled={disabled} onClick={onClick}
   className="flex min-h-touch min-w-0 items-center justify-center gap-in rounded-xl bg-fill px-in text-callout hover:bg-fill-strong disabled:opacity-40">
   <span className="grid size-[var(--ctl-glyph)] place-items-center [&>svg]:size-full">{icon}</span><span>{label}</span>
 </button>;
}
function localEntry(root:Attachment,path:string,dir:boolean):Attachment{
 const relative=path.replace(/^\//,'');const name=relative.split('/').pop()??root.name;
 if(!relative)return root;
 const file=root.device!.files.find(item=>item.relative===relative)?.file;
 const prefix=relative+'/';
 return {key:root.key+'/'+relative,name,path,from:root.from,shown:root.shown,dir,size:file?.size??null,device:dir?{files:root.device!.files.filter(item=>item.relative.startsWith(prefix)).map(item=>({...item,relative:item.relative.slice(prefix.length)})),dirs:root.device!.dirs.filter(item=>item.startsWith(prefix)).map(item=>item.slice(prefix.length))}: {files:file?[{file,relative:name}]:[],dirs:[]}};
}
function AttachmentDirectory({place,onClose,selected,inherited,onToggle,onOpen,busy,filesOnly}:{place:Place|null;onClose:()=>void;selected:(a:Attachment)=>boolean;inherited:(a:Attachment)=>boolean;onToggle:(a:Attachment)=>void;onOpen:(a:Attachment)=>void;busy:boolean;filesOnly?:boolean}){
 return <ContentOverlay open={place!==null} title={place?place.machine.shown+'文件':''} onClose={onClose} data-attachment-directory>{place&&
  <DirectoryBody key={place.machine.id+' '+(place.root?.key??'')} place={place} onClose={onClose} selected={selected} inherited={inherited} onToggle={onToggle} onOpen={onOpen} busy={busy} filesOnly={filesOnly}/>
 }</ContentOverlay>;
}
export function DirectoryBody({place,onClose,selected=()=>false,inherited=()=>false,onToggle,onOpen,busy=false,filesOnly,addressTop=false,browsing=false,directoriesOnly=false,onDirectory,hideBack=false,showIdentity=true}:Omit<Parameters<typeof AttachmentDirectory>[0],'place'|'selected'|'inherited'|'onToggle'|'busy'>&Partial<Pick<Parameters<typeof AttachmentDirectory>[0],'selected'|'inherited'|'onToggle'|'busy'>>&{place:Place;addressTop?:boolean;browsing?:boolean;directoriesOnly?:boolean;onDirectory?:(path:string|null)=>void;hideBack?:boolean;showIdentity?:boolean}){
 const [path,setPath]=useState(place.path),[query,setQuery]=useState(place.path?place.path.replace(/\/$/,'')+'/':''),[filter,setFilter]=useState('');
 const navigate=(path:string)=>{setPath(path);setQuery(path.replace(/\/$/,'')+'/');setFilter('');};
 const entry=(full:string,dir:boolean,size:number|null=null)=>place.root?localEntry(place.root,full,dir):pathAttachment(full,place.machine.me?null:place.machine.name,place.machine.shown,dir,size);
 const listing=useMemo<DirListing|undefined>(()=>place.root?{path,entries:deviceFolderEntries(place.root,path.replace(/^\//,'')).map(row=>({name:row.name,dir:row.dir,size:row.file?.size??0,at_ms:row.file?.lastModified??0,from:null,received_ms:null})),truncated:false}:undefined,[place.root,path]);
 const search=(<ContentSearch leading={showIdentity?<PillFace className="size-(--glass-btn)" data-files-directory-avatar role="img" aria-label={place.machine.shown} title={place.machine.shown}><MachineFace face={place.machine.face} system={place.machine.vitals?.vitals.system??null} size="field"/></PillFace>:undefined} label="搜索或输入路径" value={query} autoFocus={false} onEditing={()=>{}} onChange={value=>{setQuery(value);const split=value.lastIndexOf('/');if(split>=0){setPath(value.slice(0,split)||'/');setFilter(value.slice(split+1));}else setFilter(value);}} onEnter={()=>{if(query.endsWith('/'))navigate(query);if(document.activeElement instanceof HTMLElement)document.activeElement.blur();}}/>);
 const address=(<ContentDeck data-files-directory-deck>
   {!hideBack&&<GlassCircle aria-label="返回附件" data-files-directory-back onClick={onClose}><IconBack/></GlassCircle>}
   {showIdentity?<ContentPill bare data-files-search>{search}</ContentPill>:<div data-files-search className="min-w-0 flex flex-1">{search}</div>}
  </ContentDeck>);
 return <div data-files-directory-body className="flex min-h-0 flex-1 flex-col">
  {addressTop&&address}
  <div className="flex min-h-0 flex-1 flex-col"><FilesPane machine={place.machine.name} here={place.machine.me} path={path} directoriesOnly={directoriesOnly} onReady={onDirectory} onPath={navigate} onLanded={resolved=>{if(!query)navigate(resolved);}} onFile={path=>{if(path)onOpen(entry(path,false));}} open={null} sourceListing={listing} filter={filter} readOnly={browsing} selection={browsing?undefined:{filesOnly,state:(full,dir)=>{const item=entry(full,dir);return {selected:selected(item)||inherited(item),disabled:busy||inherited(item)};},toggle:(full,dir,size)=>onToggle?.(entry(full,dir,size)),open:(full,dir)=>onOpen(entry(full,dir))}}/></div>
  {!addressTop&&address}
 </div>;
}
/** Destination is contextual to the open conversation, not another form. */
export function AttachmentDestination({machine,into,onInto,busy=false,className,showLabel=false,machineLabel=false}:{machine:string|null;into:string|null;onInto:(path:string|null)=>void;busy?:boolean;className?:string;showLabel?:boolean;machineLabel?:boolean}){
 const [target,setTarget]=useState<DeviceRow|null>(null);
 useEffect(()=>{let live=true;void fetchDevices().then(rows=>{if(live)setTarget(rows.find(row=>machine?row.name===machine:row.me)??null);},()=>{});return()=>{live=false;};},[machine]);
 return <SendInto machine={machine??''} name={target?.name??machine??''} into={into} onInto={onInto} render={({path,pick,reset})=><div data-attachment-destination className={cn("flex w-full min-w-0 flex-none items-center gap-in border-t",className)}>
  <div data-send-to-machine role="group" aria-label={`发送到 ${target?.shown??machine??'会话所在机器'}，保存文件夹：${path}`} title={`${target?.shown??machine??'会话所在机器'}：${path}`} className="flex min-w-0 flex-1 items-center gap-xxs text-callout text-muted-foreground">
   <MachineAvatar face={target?.face??null} className="size-kind-mark flex-none"/>
   {showLabel ? <span className="ml-xxs flex min-w-0 flex-1 flex-col">
     <span className="truncate text-caption">发送到 {target?.shown}</span>
     <span data-send-into-path className="truncate text-callout text-popover-foreground">{path}</span>
   </span> : <>{machineLabel&&<span className="max-w-[calc(2*var(--touch))] flex-none truncate">{target?.shown??machine??gui.machine_here}</span>}<span aria-hidden="true">{machineLabel?'·':'：'}</span><span data-send-into-path className="min-w-0 flex-1 truncate">{path}</span></>}
  </div>
  <Button variant="ghost" className="flex-none" data-send-into-change aria-label="更改附件保存位置" disabled={busy} onClick={pick}>更改</Button>
  {reset&&<Button variant="ghost" className="flex-none" data-send-into-reset disabled={busy} onClick={reset}>恢复默认</Button>}
 </div>}/>;
}
