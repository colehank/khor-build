import {useContext,useEffect,useState} from 'react';
import {fetchDevices,type DeviceRow} from '@/api';
import {ImageAnnotationSource} from '@/components/ImageAnnotationTarget';
import {DirectoryBody} from '@/views/TermFiles';
import {ContentOverlay} from '@/components/ContentOverlay';
import type {Attachment} from '@/lib/term-attachments';
import {FilePage} from '@/views/FilePage';
import {kindOf} from '@/views/FileView';
import {useWindowNarrow} from '@/hooks/use-narrow';
import {Toolbar} from 'glisse';
import {Button} from '@/components/ui/button';
import {IconBack} from '@/components/icons';
import {gui} from '@/gen/catalog';
export function AttachmentFile({entry,devices,onClose}:{entry:Attachment|null;devices:DeviceRow[];onClose:()=>void}){
 const narrow=useWindowNarrow(),annotation=useContext(ImageAnnotationSource);
 const [child,setChild]=useState<{owner:string;entry:Attachment}|null>(null),[known,setKnown]=useState<{owner:string;device:DeviceRow}|null>(null);
 const current=entry&&child?.owner===entry.key?child.entry:entry;
 useEffect(()=>{setChild(null);if(!entry?.dir)return;let live=true;void fetchDevices().then(rows=>{const device=rows.find(d=>entry.from?d.name===entry.from:d.me);if(live&&device)setKnown({owner:entry.key,device});},()=>{});return()=>{live=false;};},[entry?.key]);
 const image=current&&!current.dir&&(kindOf(current.path)==='image'||kindOf(current.path)==='svg');
 const device=entry?devices.find(d=>entry.from?d.name===entry.from:d.me)??(known?.owner===entry.key?known.device:undefined):undefined;
 const back=current!==entry?()=>setChild(null):onClose;
 return <ContentOverlay open={entry!==null} fit={!!image} title={current?.name??''} onClose={onClose} data-attachment-file>
  {entry?.dir&&<div className={current!==entry?'hidden':'flex min-h-0 flex-1 flex-col'} inert={current!==entry}>
   <DirectoryBody key={entry.key} place={{machine:device??{id:entry.from??'local',name:entry.from??'',me:entry.from===null,shown:entry.shown,face:null,vitals:null},path:entry.device?'/':entry.path,root:entry.device?entry:undefined}} browsing addressTop={!narrow} onClose={onClose} onOpen={file=>setChild({owner:entry.key,entry:file})}/>
  </div>}
  {current&&!current.dir&&<ImageAnnotationSource.Provider value={current!==entry?null:annotation}><FilePage key={current.key} imageFit={!!image&&!narrow} embedded={!narrow} embeddedToolbar={!narrow?(actions,refresh)=><Toolbar data-file-viewer-toolbar aria-label={gui.file_actions} className="file-viewer-toolbar" items={[
   <Button key="back" data-file-back size="icon" variant="ghost" aria-label={gui.back} onClick={back}><IconBack/></Button>,
   <span key="title" data-file-viewer-title className="min-w-0 flex-1 truncate text-body font-label" title={current.path}>{current.name}</span>,
   <div key="actions" className="flex items-center gap-in">{refresh}{actions}</div>,
  ]}/>:undefined} machine={device?.name??current.from??''} here={device?.me??current.from===null} path={current.path} localFile={current.device?.files[0]?.file} more={false} onAnnotationStaged={onClose} onBack={back} onGone={onClose} onMoved={()=>{}}/></ImageAnnotationSource.Provider>
 }</ContentOverlay>;
}
