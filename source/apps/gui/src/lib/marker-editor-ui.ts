/** Thin integration around the upstream UI, with its icons and all tools intact. */
import type {AnnotationEditor} from '@markerjs/markerjs-ui';
import {IMAGE_DOWNLOAD_PATH} from '@/components/icons';
import editorStyles from './marker-editor-ui.css?inline';
import {watchMarkerControls,type MarkerControls} from './marker-controls';
const labels:Record<string,string>={
 Font:'字体',Stroke:'边线',Fill:'填充',Select:'选择',Delete:'删除标记',OK:'下载图片',Close:'关闭',Undo:'撤销',Redo:'重做','Zoom In':'放大','Zoom Out':'缩小','Zoom Reset':'适合图片','Zoom to Fit':'适合图片',
 'Basic shapes':'基础形状',Rectangle:'矩形','Cover (filled rectangle)':'实心矩形',Highlight:'高亮',Ellipse:'椭圆','Ellipse (filled)':'实心椭圆',
 Lines:'线条',Arrow:'箭头',Line:'直线',Measure:'测量',Curve:'曲线',Text:'文字',Callout:'标注气泡','Captioned frame':'标题框',
 'Advanced shapes':'自由形状',Freehand:'画笔',Highlighter:'荧光笔',Polygon:'多边形',Emojis:'表情','All markers':'所有标记',
 Smiley:'笑脸','Disappointed face':'失望','Crying face':'哭脸','Angry face':'生气','Exclamation mark':'感叹号','Question mark':'问号','Check mark':'对勾','Cross mark':'叉号',Heart:'爱心','Thumbs up':'赞','Thumbs down':'踩',
 'Stroke color':'边线颜色','Fill color':'填充颜色','Stroke width':'线宽','Stroke style':'线型','Font family':'字体','Font size':'字号','Font style':'字形','Text color':'文字颜色',Opacity:'不透明度',Notes:'备注', 'Arrow type':'箭头样式',
};
export function adaptMarkerEditor(editor:AnnotationEditor,onControls?:(value:MarkerControls)=>void){
 const root=editor.shadowRoot!;
 // The pinned upstream UI has an open shadow root but no action-icon or
 // stylesheet slots. Keep its controllers/layout, and adapt only this boundary.
 const style=document.createElement('style');style.textContent=editorStyles;root.appendChild(style);
 const download=root.querySelector<HTMLButtonElement>('#toolbarContainer button[aria-label="OK"]');
 if(download){
  download.setAttribute('data-annotation-download','');
  download.innerHTML=`<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${IMAGE_DOWNLOAD_PATH}"/></svg>`;
 }
 root.querySelector('#toolbarContainer button[aria-label="Close"]')?.remove();
 // Hidden per-marker metadata is not part of Khor's image/AI handoff.
 root.querySelector('#toolboxContainer summary[aria-label="Notes"]')?.closest('details')?.remove();
 const translate=()=>{
  for(const node of root.querySelectorAll<HTMLElement>('[title],[aria-label]'))for(const attribute of ['title','aria-label']){
   const value=node.getAttribute(attribute),next=value&&labels[value];if(next)node.setAttribute(attribute,next);
  }
  // Keep undo, redo and fit reachable on touch screens as well.
  for(const node of root.querySelectorAll<HTMLElement>('[aria-label="重做"],[aria-label="适合图片"]'))node.classList.remove('hidden','@xl:flex');
  for(const summary of root.querySelectorAll('summary'))if(!summary.hasAttribute('aria-label'))summary.setAttribute('aria-label',`${summary.parentElement?.parentElement?.getAttribute('aria-label')??'标记属性'}选项`);
 };
 const observer=new MutationObserver(translate);translate();observer.observe(root,{subtree:true,childList:true,attributes:true,attributeFilter:['title','aria-label']});
 const stopControls=onControls?watchMarkerControls(editor,label=>labels[label]??label,onControls):undefined;
 const theme=()=>{const scheme=getComputedStyle(editor).colorScheme;const next=scheme==='dark'||document.documentElement.classList.contains('dark')?'dark':'light';if(editor.theme!==next)editor.theme=next;};
 const appearance=new MutationObserver(theme);theme();appearance.observe(document.documentElement,{attributes:true,attributeFilter:['class','data-theme','style']});
 // Upstream's tool selectors are div[role=button]; supply their native keyboard equivalent.
 const key=(event:Event)=>{const e=event as KeyboardEvent,node=e.target instanceof Element?e.target.closest<HTMLElement>('div[role=button]'):null;if(node&&(e.key==='Enter'||e.key===' ')){e.preventDefault();node.click();}};
 root.addEventListener('keydown',key);
 return()=>{stopControls?.();observer.disconnect();appearance.disconnect();root.removeEventListener('keydown',key);style.remove();};
}

/** Upstream property panels apply their inputs on the native details toggle.
 * Settle that event before deselecting or reading pixels, including Khor's outer Save. */
export async function commitMarkerEditor(editor:AnnotationEditor){
 const panels=[...editor.shadowRoot!.querySelectorAll<HTMLDetailsElement>('details[open]')];
 await Promise.all(panels.map(panel=>new Promise<void>(resolve=>{
  panel.addEventListener('toggle',()=>resolve(),{once:true});panel.open=false;
 })));
}

/** The pinned markerjs3 3.10.0 exposes no attribution slot. Keep its original
 * backlink/icon intact, temporarily laying that same node into our menu seat.
 * Restore its native owner on cleanup, before any retained pane can reconnect.
 * No license flags, package changes, positioning loop or duplicate logo. */
export function seatMarkerAttribution(editor:AnnotationEditor,seat:HTMLElement,label?:string){
 const logo=(editor.markerArea as unknown as {_logoUI?:HTMLElement})._logoUI;
 const parent=logo?.parentElement;if(!logo||!parent)return;
 const next=logo.nextSibling,position=logo.style.position;
 const link=logo.querySelector('a'),linkStyle=link?.style.cssText;
 const caption=label?document.createElement('span'):null;
 if(caption&&link){caption.textContent=label??'';link.appendChild(caption);Object.assign(link.style,{display:'inline-flex',width:'auto',height:'auto',padding:'0'});}
 logo.style.position='static';seat.appendChild(logo);
 return()=>{
  caption?.remove();
  if(link&&linkStyle!==undefined)link.style.cssText=linkStyle;
  logo.style.position=position;
  if(next?.parentNode===parent)parent.insertBefore(logo,next);else parent.appendChild(logo);
 };
}

/** Wide editors retain the upstream toolbar; its left group owns history. */
export function seatWideMarkerAttribution(editor:AnnotationEditor){
 const group=editor.shadowRoot?.querySelector('#toolboxContainer>div>div:first-child');
 if(!group)return;
 const seat=document.createElement('span');seat.setAttribute('data-annotation-attribution-wide','');group.appendChild(seat);
 const restore=seatMarkerAttribution(editor,seat);
 if(!restore){seat.remove();return;}
 return()=>{restore();seat.remove();};
}
