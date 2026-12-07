import {useContext,useEffect,useLayoutEffect,useRef,useState,type CSSProperties,type KeyboardEvent as ReactKeyboardEvent} from 'react';
import {AnnotationEditor} from '@markerjs/markerjs-ui';
import {Renderer,TextMarkerEditor,type MarkerArea} from '@markerjs/markerjs3';
import {Dialog,DialogHeader,DialogTitle,DialogBody,TaskActions,DialogContent,DialogFooter} from '@/components/ui/dialog';
import {Button} from '@/components/ui/button';
import {Select} from '@/components/ui/select';
import {fetchSessions} from '@/api';
import {ImageAnnotationSource,useImageAnnotationTarget,annotationTarget,type AnnotationTarget} from '@/components/ImageAnnotationTarget';
import {type ImageAnnotation} from '@/lib/image-annotations';
import {saveResource} from '@/lib/resource-download';
import {stageImageAnnotation} from '@/lib/annotation-draft';
import {adaptMarkerEditor,commitMarkerEditor,seatMarkerAttribution,seatWideMarkerAttribution} from '@/lib/marker-editor-ui';
import type {MarkerControls} from '@/lib/marker-controls';
import {ImageAnnotationControls} from '@/components/ImageAnnotationControls';
import {useWindowNarrow} from '@/hooks/use-narrow';
type SaveIntent='stage'|'download';
/** The complete upstream UI owns tools, icons and property panels; Khor owns the document and handoff. */
export default function ImageAnnotationEditor({source,name,existing,onClose,onStaged,taskChrome=false}:{source:string;name:string;existing:ImageAnnotation|null;onClose:()=>void;onStaged:(target:AnnotationTarget)=>void;taskChrome?:boolean}){
 const narrow=useWindowNarrow();
 const [documentKey]=useState(()=>existing?.key??crypto.randomUUID());
 const home=useImageAnnotationTarget(),draftSource=useContext(ImageAnnotationSource),[target,setTarget]=useState<AnnotationTarget|null>(home),[choices,setChoices]=useState<AnnotationTarget[]>([]);
 const [host,setHost]=useState<HTMLDivElement|null>(null),areaRef=useRef<MarkerArea|null>(null),uiRef=useRef<AnnotationEditor|null>(null),baseline=useRef('');
 const [ready,setReady]=useState(false),[dirty,setDirty]=useState(false);
 const [surface,setSurface]=useState({ratio:1,chrome:0});
 const [controls,setControls]=useState<MarkerControls|null>(null);
 const [attributionSeat,setAttributionSeat]=useState<HTMLSpanElement|null>(null);
 const [attributionParking,setAttributionParking]=useState<HTMLSpanElement|null>(null);
 const [busy,setBusy]=useState(false),[error,setError]=useState(''),[discard,setDiscard]=useState(false),[targetsError,setTargetsError]=useState(''),[targetAttempt,setTargetAttempt]=useState(0);
 const alive=useRef(true),lock=useRef(false),download=useRef<AbortController|null>(null);
 const actions=useRef<{save:(intent:SaveIntent)=>Promise<void>}>({save:async()=>{}});
 useEffect(()=>{alive.current=true;return()=>{alive.current=false;download.current?.abort();};},[]);
 useEffect(()=>{if(home)return;let live=true;setTargetsError('');void fetchSessions('').then(rows=>{if(live)setChoices(rows.filter(row=>row.can_control&&!row.dead&&(row.kind==='gui'||row.kind==='broadcast')).map(annotationTarget));},()=>{if(live)setTargetsError('会话未能读取');});return()=>{live=false;};},[home,targetAttempt]);
 useEffect(()=>{
  if(!host)return;setReady(false);setControls(null);
  const ui=new AnnotationEditor(),img=new Image(),area=ui.markerArea;areaRef.current=area;uiRef.current=ui;
  ui.className='image-annotation-area';ui.setAttribute('aria-label','图片标注编辑器');ui.tabIndex=-1;
  if(narrow)ui.setAttribute('data-annotation-floating','');
  // The shared native/browser writer owns export and failures; the adapter supplies its download icon.
  ui.settings.renderOnSave=false;ui.settings.autoZoomIn=true;ui.settings.autoZoomOut=true;
  img.src=source;ui.targetImage=img;
  const update=()=>setDirty(JSON.stringify(area.getState())!==baseline.current);
  let measure=0;
  const show=()=>{
   if(existing)area.restoreState(existing.state,false);
   // areashow can fire before the wrapper has attached its two toolbars.
   // Measure their real size once after that layout, rather than guessing it.
   measure=requestAnimationFrame(()=>{
    const chrome=['toolbarContainer','toolboxContainer'].reduce((height,id)=>height+(ui.shadowRoot?.getElementById(id)?.getBoundingClientRect().height??0),0);
    // Target dimensions are finalized by the wrapper after areashow as well.
    // That initialization is the baseline, not a user edit.
    baseline.current=JSON.stringify(area.getState());
    setSurface({ratio:img.naturalWidth/img.naturalHeight||1,chrome});setReady(true);update();
   });
  };
  const exportImage=()=>void actions.current.save('download');
  area.addEventListener('areashow',show);area.addEventListener('areastatechange',update);
  ui.addEventListener('editorsave',exportImage);
  // Stop at the native boundary, before Sheet's native pointer listener. React's delegated handler is too late.
  const ownGesture=(event:Event)=>event.stopPropagation();
  host.addEventListener('pointerdown',ownGesture);host.addEventListener('touchstart',ownGesture);
  img.onerror=()=>setError('图片未能打开');host.appendChild(ui);
  const detach=adaptMarkerEditor(ui,narrow?setControls:undefined);
  return()=>{cancelAnimationFrame(measure);detach();host.removeEventListener('pointerdown',ownGesture);host.removeEventListener('touchstart',ownGesture);area.removeEventListener('areashow',show);area.removeEventListener('areastatechange',update);ui.removeEventListener('editorsave',exportImage);img.onerror=null;ui.remove();areaRef.current=null;uiRef.current=null;};
 },[host,source,existing,narrow]);
 useLayoutEffect(()=>{
  const ui=uiRef.current;if(!ready||!ui)return;
  if(!narrow)return seatWideMarkerAttribution(ui);
  const seat=attributionSeat??attributionParking;if(seat)return seatMarkerAttribution(ui,seat,'marker.js');
 },[narrow,ready,attributionSeat,attributionParking]);
 useEffect(()=>{if(ready)uiRef.current?.focus({preventScroll:true});},[ready]);
 // Retained session panes move their DOM host when hidden. Disconnect the SDK
 // before asking that owner to close: its connectedCallback rebuilds on a move.
 const release=()=>{uiRef.current?.remove();uiRef.current=null;areaRef.current=null;};
 const finish=()=>{release();onClose();};
 const close=()=>{if(lock.current)return;if(dirty)setDiscard(true);else finish();};
 const save=async(intent:SaveIntent)=>{
  const area=areaRef.current;if(!area||!ready||lock.current||intent==='stage'&&!target)return;
  lock.current=true;setBusy(true);setError('');
  try{
   if(uiRef.current)await commitMarkerEditor(uiRef.current);
   if(!alive.current)return;
   area.switchToSelectMode();
   const state=area.getState(),renderer=new Renderer();renderer.targetImage=area.targetImage;renderer.naturalSize=true;renderer.imageType='image/png';
   const rendered=await renderer.rasterize(state);
   const record:ImageAnnotation={key:documentKey,source,rendered,state,name,note:existing?.note,updated:Date.now()};
   if(intent==='stage'&&target)await stageImageAnnotation(target,record,home?.id===target.id&&home.kind===target.kind?draftSource?.pendingKey:undefined);
   if(intent==='download'){
    const controller=new AbortController();download.current=controller;
    try{await saveResource(rendered.slice(rendered.indexOf(',')+1),'image/png',controller.signal);baseline.current=JSON.stringify(state);if(alive.current)setDirty(false);}finally{download.current=null;}
   }
   if(!alive.current||intent==='download')return;
   release();
   if(target)onStaged(target);onClose();
  }catch(reason){if(alive.current)setError(`标注未能完成：${reason instanceof Error?reason.message:String(reason)}`);}
  finally{lock.current=false;if(alive.current)setBusy(false);}
 };
 actions.current={save};
 const cancelButton=<Button disabled={busy} onClick={close}>取消</Button>;
 const stageButton=<Button data-annotation-stage variant="primary" compactTouch disabled={!ready||!target} loading={busy} onClick={()=>void save('stage')}>加入草稿</Button>;
 const historyKey=(event:ReactKeyboardEvent<HTMLElement>)=>{
  const typing=event.nativeEvent.composedPath().some(node=>node instanceof Element&&node.matches('input,textarea,select,[contenteditable=true]'))||areaRef.current?.currentMarkerEditor?.is(TextMarkerEditor);
  if((event.metaKey||event.ctrlKey)&&event.key.toLowerCase()==='z'&&!typing){event.preventDefault();event.stopPropagation();if(event.shiftKey)areaRef.current?.redo();else areaRef.current?.undo();}
 };
 return <>
  <section data-image-annotation data-annotation-inline data-annotation-floating={narrow||undefined} data-overlay-presentation="inline" data-task-chrome={taskChrome||undefined} role="region" aria-label="图片标注" className="image-annotation-inplace" style={{'--annotation-ratio':surface.ratio,'--annotation-chrome':`${surface.chrome}px`} as CSSProperties} onKeyDownCapture={historyKey} onKeyDown={event=>{if(!taskChrome&&event.key==='Escape'&&!event.defaultPrevented&&!(event.target as Element).closest('[role="menu"],[role="listbox"]')){event.preventDefault();event.stopPropagation();close();}}}>
   <DialogBody className="image-annotation-body">
    {!home&&<label data-annotation-target className="flex flex-none items-center gap-in text-callout">加入会话<Select aria-label="接收标注的会话" value={target?.id??''} onValueChange={id=>setTarget(choices.find(choice=>choice.id===id)??null)} items={[{value:'',label:'选择会话'},...choices.map(choice=>({value:choice.id,label:choice.title}))]} disabled={busy}/></label>}
    <div ref={setHost} data-annotation-canvas className="image-annotation-canvas" inert={!ready||busy} aria-busy={!ready||busy}/>
    {targetsError&&<p role="status" className="text-caption text-muted-foreground">{targetsError} <button className="underline" onClick={()=>setTargetAttempt(value=>value+1)}>重试</button></p>}
    {error&&<p role="alert" className="text-callout text-destructive">{error}</p>}
   </DialogBody>
   {narrow?<>
    <ImageAnnotationControls controls={controls} busy={busy} ready={ready} cancel={close} stage={stageButton} attributionSeat={setAttributionSeat} attributionParking={setAttributionParking}/>
    {taskChrome&&<TaskActions customChrome busy={busy} cancel={cancelButton}/>}
   </>:taskChrome?<TaskActions busy={busy} cancel={cancelButton} primary={stageButton}/>:<DialogFooter>{cancelButton}{stageButton}</DialogFooter>}
  </section>
  <Dialog open={discard} onOpenChange={setDiscard}><DialogContent><DialogHeader><DialogTitle>放弃这次修改？</DialogTitle></DialogHeader><p>这次标注还没有加入草稿</p><DialogFooter><Button onClick={()=>setDiscard(false)}>继续编辑</Button><Button variant="destructive" onClick={finish}>放弃修改</Button></DialogFooter></DialogContent></Dialog>
 </>;
}
