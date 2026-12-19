import type {AnnotationEditor} from '@markerjs/markerjs-ui';

/** Delegates to the pinned SDK's real controls. Its tools, icons and commands
 * remain the source of truth; this bridge only publishes their current state. */
export type MarkerControl={label:string;icon:string;active:boolean;disabled:boolean;run:()=>void;group?:string};
export type MarkerControls={tools:MarkerControl[];actions:Record<'select'|'delete'|'undo'|'redo'|'out'|'fit'|'in'|'save',MarkerControl>};
export function watchMarkerControls(editor:AnnotationEditor,normalize:(label:string)=>string,onChange:(value:MarkerControls)=>void){
 const root=editor.shadowRoot!;
 const actions={select:'选择',delete:'删除标记',undo:'撤销',redo:'重做',out:'缩小',fit:'适合图片',in:'放大',save:'下载图片'} as const;
 const buttons=[...root.querySelectorAll<HTMLButtonElement>('button[aria-label]')];
 const toolButtons=new Map<string,HTMLButtonElement>();
 for(const button of root.querySelectorAll<HTMLButtonElement>('#toolbarContainer details button[aria-label]')){
  const label=normalize(button.getAttribute('aria-label')!);if(!toolButtons.has(label))toolButtons.set(label,button);
 }
 const actionButtons=Object.fromEntries(Object.entries(actions).map(([key,label])=>{
  const button=buttons.find(node=>normalize(node.getAttribute('aria-label')!)===label);
  if(!button)throw Error(`图片编辑控件未就绪：${label}`);
  return[key,button];
 })) as Record<keyof typeof actions,HTMLButtonElement>;
 const disabled=(button:HTMLButtonElement)=>button.disabled||button.classList.contains('btn-disabled');
 const icons=new Map(buttons.map(button=>[button,button.innerHTML]));
 let previous='';
 const sync=()=>{
  const selected=new Set([...root.querySelectorAll<HTMLElement>('[data-marker-type].btn-active')].map(node=>normalize(node.getAttribute('aria-label')??'')));
  const control=(button:HTMLButtonElement,label:string,tool=false):MarkerControl=>({label,icon:icons.get(button)??'',disabled:disabled(button),active:tool?selected.has(label):button.classList.contains('btn-active'),
   group:tool?normalize(button.closest('details')?.parentElement?.getAttribute('aria-label')??''):undefined,
   run:()=>{if(!disabled(button))button.click();},
  });
  const value:MarkerControls={tools:[...toolButtons].map(([label,button])=>control(button,label,true)),actions:Object.fromEntries(Object.entries(actionButtons).map(([key,button])=>[key,control(button,actions[key as keyof typeof actions])])) as MarkerControls['actions']};
  const signature=[...value.tools,...Object.values(value.actions)].map(item=>`${item.active}:${item.disabled}`).join('|');
  if(signature!==previous){previous=signature;onChange(value);}
 };
 sync();const observer=new MutationObserver(sync);observer.observe(root,{subtree:true,attributes:true,attributeFilter:['class','disabled']});
 return()=>observer.disconnect();
}
