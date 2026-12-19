import {SegmentedControl} from '@/components/ui/segmented-control';

/** Both keyboard-band pages keep the same header and height. */
export function AttachmentPanelTabs({value,onFiles,onKeys}:{value:'files'|'keys';onFiles:()=>void;onKeys:()=>void}){
  return <SegmentedControl label="输入面板" value={value} options={[{key:'files',label:'附件'},{key:'keys',label:'快捷键'}]}
    onChange={value=>value==='files'?onFiles():onKeys()} mark={{'data-attachment-tabs':true}}/>;
}
