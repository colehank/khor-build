import {useEffect,useRef,type ReactNode} from 'react';
import {GlassCapsule,GlassCircle,GlassItem} from '@/components/Glass';
import {IconClose,IconMore} from '@/components/icons';
import {ActionMenu,type ActionMenuEntry} from '@/components/ui/action-menu';
import type {MarkerControl,MarkerControls} from '@/lib/marker-controls';

/** These strings come exclusively from the bundled SDK's static SVG icons. */
function NativeIcon({html,small=false}:{html:string;small?:boolean}){
 return <span aria-hidden className={`annotation-sdk-icon ${small?'size-icon-mark':'size-ctl-glyph'}`} dangerouslySetInnerHTML={{__html:html}}/>;
}
function Control({control,disabled=false,command}:{control:MarkerControl;disabled?:boolean;command?:string}){
 return <GlassItem aria-label={control.label} data-annotation-command={command} title={control.label} tip={false} on={control.active||undefined} disabled={disabled||control.disabled} onClick={control.run}><NativeIcon html={control.icon}/></GlassItem>;
}

/** Top view/history actions and one bottom tool row over the same canvas. Commands delegate to upstream;
 * Glisse owns the shared materials, menus, focus and press feedback. */
export function ImageAnnotationControls({controls,busy,ready,cancel,stage,attributionSeat,attributionParking}:{controls:MarkerControls|null;busy:boolean;ready:boolean;cancel:()=>void;stage:ReactNode;attributionSeat:(node:HTMLSpanElement|null)=>void;attributionParking:(node:HTMLSpanElement|null)=>void}){
 const root=useRef<HTMLDivElement|null>(null);
 useEffect(()=>{
  const node=root.current;if(!node)return;const own=(event:Event)=>event.stopPropagation();
  node.addEventListener('pointerdown',own);node.addEventListener('touchstart',own);
  return()=>{node.removeEventListener('pointerdown',own);node.removeEventListener('touchstart',own);};
 },[]);
 const items:ActionMenuEntry[]=[];let group='';
 for(const tool of controls?.tools??[]){
  if(tool.group!==group){if(items.length)items.push('separator');group=tool.group??'';if(group)items.push({label:group,heading:true});}
  items.push({label:tool.label,icon:<NativeIcon html={tool.icon} small/>,checked:tool.active,disabled:busy||!ready||tool.disabled,mark:{'data-annotation-tool':tool.label},onSelect:tool.run});
 }
 const presets=['箭头','矩形','文字','画笔'].flatMap(label=>controls?.tools.find(tool=>tool.label===label)??[]);
 const disabled=busy||!ready;
 return <div ref={root} data-annotation-controls data-image-floating-controls className="annotation-controls">
  <GlassCircle data-annotation-cancel aria-label="取消" tip="取消" disabled={busy} onClick={cancel}><IconClose/></GlassCircle>
  {controls&&<>
   <GlassCapsule data-annotation-history role="group" aria-label="撤销、重做与保存">
    <Control command="undo" control={controls.actions.undo} disabled={disabled}/><Control command="redo" control={controls.actions.redo} disabled={disabled}/>
    <GlassItem data-annotation-save aria-label={controls.actions.save.label} title="保存图片" tip={false} disabled={disabled} onClick={controls.actions.save.run}><NativeIcon html={controls.actions.save.icon}/></GlassItem>
   </GlassCapsule>
   <GlassCapsule data-annotation-zoom role="group" aria-label="图片缩放">
    <Control command="out" control={controls.actions.out} disabled={disabled}/><Control command="fit" control={controls.actions.fit} disabled={disabled}/><Control command="in" control={controls.actions.in} disabled={disabled}/>
   </GlassCapsule>
  </>}
  <div data-annotation-bottom>
   {controls&&
   <div data-annotation-tool-row>
    <GlassCapsule data-annotation-presets role="group" aria-label="常用标注工具"><div className="annotation-tool-scroll">
     <Control command="select" control={controls.actions.select} disabled={disabled}/><Control command="delete" control={controls.actions.delete} disabled={disabled}/>
     {presets.map(tool=><Control key={tool.label} control={tool} disabled={disabled}/>)}
    </div></GlassCapsule>
    <ActionMenu label="更多标注工具" side="top" align="end" trigger={<GlassCircle data-annotation-more aria-label="更多标注工具" disabled={disabled} tip="更多标注工具"><IconMore/></GlassCircle>} items={items} contentProps={{'data-annotation-tool-menu':true}}
     footer={<div data-annotation-attribution-footer><span ref={attributionSeat} data-annotation-attribution/></div>}/>
   </div>}
   {stage&&<div data-annotation-finish>{stage}</div>}
  </div>
  <span ref={attributionParking} data-annotation-attribution-parking hidden/>
 </div>;
}
