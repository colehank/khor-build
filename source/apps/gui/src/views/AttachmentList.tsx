import {useEffect,useMemo,useState} from 'react';
import {fetchFileStat} from '@/api';
import type {Attachment} from '@/lib/term-attachments';
import {FileChoiceRow,sizeWord} from '@/views/FilesPane';
import {FileKindIcon} from '@/components/FileKindIcon';
import {IconClose,IconFiles} from '@/components/icons';
import {gui} from '@/gen/catalog';

export type DraftAttachment={key:string;name:string;size:number|null;thumb?:string|null;dir?:boolean;detail?:string;source?:Attachment|null;error?:string|null;busy?:boolean};
/** A file or directory is one full-width row. Preview is optional;
 * selection and sending never require entering a preview. */
export function AttachmentList({items,onOpen,onRemove,busy=false}:{
 items:DraftAttachment[];onOpen:(key:string)=>void;onRemove:(key:string)=>void;
 busy?:boolean;
}){
 return <div data-attachment-list className="flex min-w-0 flex-col">
  {items.map(item=><AttachmentRow key={item.key} item={item} onOpen={()=>onOpen(item.key)} onRemove={()=>onRemove(item.key)} busy={busy}/>)}
 </div>;
}

/** A native drag carries a path, not bytes or a size. Fill that missing fact
 * from its source without staging a transfer or changing the selection. */
function useAttachmentSize(item: DraftAttachment) {
 const source=item.source;
 const [fact,setFact]=useState<{key:string;size:number}|null>(null);
 useEffect(()=>{
  if(item.size!==null||!source||source.dir||source.device)return;
  let live=true;
  void fetchFileStat(source.from??'',source.path).then(stat=>{if(live&&Number.isFinite(stat.total)&&stat.total>=0)setFact({key:source.key,size:stat.total});},()=>{});
  return()=>{live=false;};
 },[item.size,source?.key,source?.path,source?.from,source?.dir,source?.device]);
 return item.size??(fact?.key===source?.key?fact?.size??null:null);
}

function AttachmentRow({item,onOpen,onRemove,busy}:{item:DraftAttachment;onOpen:()=>void;onRemove:()=>void;busy:boolean}){
 const size=useAttachmentSize(item),dir=item.dir??item.source?.dir??false;
 return <div data-files-selected={item.name} data-chat-pending-file={item.name}>
  <FileChoiceRow name={item.name} dir={dir} size={size} detail={item.detail} selected disabled={busy||item.busy} onEnter={dir?onOpen:onRemove} onChoose={onRemove} onOpen={onOpen}/>
 </div>;
}

/** The pile and the open rows use the same cover so the icon keeps its proportions in flight. */
export function AttachmentCover({name, thumb, dir, stacked = false}: {
 name: string; thumb?: string | null; dir?: boolean; stacked?: boolean;
}) {
 return <span aria-hidden="true" data-attachment-chip-face={stacked || undefined} data-attachment-art={!stacked || undefined}>
   {thumb ? <img src={thumb} alt="" className="size-full object-cover"/> :
     dir ? <IconFiles/> : <FileKindIcon name={name}/>}
 </span>;
}

export function ComposerAttachmentRow({item, snippet, onOpen, onRemove, onRetry, disabled}: {
 item: DraftAttachment; snippet?: string; onOpen: () => void; onRemove: () => void; onRetry?: () => void; disabled: boolean;
}) {
 const fileSize = useAttachmentSize(item);
 const textSize = useMemo(() => snippet === undefined ? null : new Blob([snippet]).size, [snippet]);
 const size = fileSize ?? textSize;
 const dir = item.dir ?? item.source?.dir;
 return <li data-attachment-row data-files-selected={item.name} data-chat-pending-file={snippet === undefined ? item.name : undefined}
   data-chat-doc={snippet !== undefined || undefined} className="flex min-w-0 items-center">
   <button type="button" data-files-open aria-label={`预览 ${item.name}`} title={[item.name, item.detail].filter(Boolean).join(' · ')}
     onClick={onOpen} className="flex min-w-0 flex-1 items-center gap-row rounded-md px-in py-in text-left">
     <AttachmentCover name={item.name} dir={dir} thumb={item.thumb}/>
     <span className="flex min-w-0 flex-col">
       <span className="truncate text-body font-label">{item.name}</span>
       <span className="truncate text-caption text-muted-foreground tabular-nums">
         {dir ? '文件夹' : size !== null ? sizeWord(size) : null}
         {item.error && <span className="text-destructive">{dir || size !== null ? ' · ' : ''}发送失败</span>}
       </span>
     </span>
   </button>
   {item.error && onRetry && <button type="button" disabled={disabled} onClick={onRetry}
     className="min-h-touch shrink-0 rounded-md px-in text-callout">重试</button>}
   <button type="button" data-attachment-remove data-files-select={item.name} aria-label={`${gui.remove} ${item.name}`}
     disabled={disabled} onClick={onRemove} className="grid size-touch shrink-0 place-items-center rounded-full text-muted-foreground"><IconClose className="size-kind-mark"/></button>
 </li>;
}
