import {useState} from 'react';
import {createRoot} from 'react-dom/client';
import {SegmentedControl} from '@/components/ui/segmented-control';
import {ScrollArea} from '@/components/ScrollArea';
import {IconFiles,IconSessions,IconNetwork,IconPulse} from '@/components/icons';

/** Dev-only hosts exercise production controls at intrinsic, filled and
 * constrained widths. No substitute selection or scrolling controller. */
function Fixture(){
  const icons=[IconFiles,IconSessions,IconNetwork,IconPulse];
  return <div data-geometry-fixture style={{display:'grid',gap:24,padding:20}}>
    {[2,3,4].flatMap(count=>[false,true].flatMap(glass=>['intrinsic','fill','constrained'].map(layout=><Case key={`${count}-${glass}-${layout}`} count={count} glass={glass} layout={layout} icons={icons}/>)))}
    <ScrollArea data-geometry-reader viewportClassName="flex flex-col gap-in px-row" style={{height:180,flex:'none'}}>
      {Array.from({length:40},(_,index)=><div key={index} data-geometry-row={index}>Reading row {index}</div>)}
    </ScrollArea>
  </div>;
}
function Case({count,glass,layout,icons}:{count:number;glass:boolean;layout:string;icons:typeof IconFiles[]}){
  const [value,setValue]=useState('0');
  return <div data-geometry-case={`${count}-${glass}-${layout}`} style={{display:'flex',flexDirection:'column',alignItems:layout==='intrinsic'?'flex-start':'stretch',width:layout==='constrained'?180:'100%',minWidth:0}}>
    <SegmentedControl label="Geometry choices" appearance={glass?'glass':'standard'} value={value} onChange={setValue}
      options={Array.from({length:count},(_,index)=>{const Icon=icons[index];return{key:String(index),label:['文件','会话','浏览器','指标'][index],icon:glass?<Icon/>:undefined};})}/>
  </div>;
}
export function mountControlGeometry(host:HTMLElement){const root=createRoot(host);root.render(<Fixture/>);return()=>root.unmount();}
