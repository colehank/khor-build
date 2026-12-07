import type {DeviceRow} from '@/api';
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
 const narrow=useWindowNarrow();
 const image=entry&&(kindOf(entry.path)==='image'||kindOf(entry.path)==='svg');
 const device=entry?devices.find(d=>entry.from?d.name===entry.from:d.me):undefined;
 return <ContentOverlay open={entry!==null} fit={!!image} title={entry?.name??''} onClose={onClose} data-attachment-file>{entry&&
  <FilePage key={entry.key} imageFit={!!image&&!narrow} embedded={!narrow} embeddedToolbar={!narrow?(actions,refresh)=><Toolbar data-file-viewer-toolbar aria-label={gui.file_actions} className="file-viewer-toolbar" items={[
   <Button key="back" data-file-back size="icon" variant="ghost" aria-label={gui.back} onClick={onClose}><IconBack/></Button>,
   <span key="title" data-file-viewer-title className="min-w-0 flex-1 truncate text-body font-label" title={entry.path}>{entry.name}</span>,
   <div key="actions" className="flex items-center gap-in">{refresh}{actions}</div>,
  ]}/>:undefined} machine={device?.name??entry.from??''} here={device?.me??entry.from===null} path={entry.path} localFile={entry.device?.files[0]?.file} more={false} onAnnotationStaged={onClose} onBack={onClose} onGone={onClose} onMoved={()=>{}}/>
 }</ContentOverlay>;
}
