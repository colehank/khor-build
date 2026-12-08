import {useEffect,useLayoutEffect,useRef,useState,type PointerEvent,type KeyboardEvent} from 'react';
import {stillMotion} from '@/lib/travel';

type Options<K extends string>={ids:readonly K[];onReorder:(ids:K[])=>void;enabled?:boolean};
type Drag<K extends string>={id:K;pointer:number;node:HTMLElement;host:HTMLElement;port:HTMLElement|null;grab:number;y:number;order:K[];frame:number};

/** Vertical setting lists share one pointer/keyboard owner. Movement is a
 * local preview; the existing settings store receives one order on release.
 * Neighbours use FLIP transforms, never a second layout or spring loop. */
export function useListReorder<K extends string>(options:Options<K>){
 const latest=useRef(options);latest.current=options;
 const ref=useRef<HTMLDivElement>(null),drag=useRef<Drag<K>|null>(null);
 const before=useRef(new Map<HTMLElement,number>()),animations=useRef(new Map<HTMLElement,Animation>());
 const [preview,setPreview]=useState<K[]|null>(null),[active,setActive]=useState<K|null>(null);
 const alive=useRef(true),turn=useRef(0);
 const idsKey=options.ids.join('\n');
 const order=preview&&preview.length===options.ids.length&&preview.every(id=>options.ids.includes(id))?preview:[...options.ids];
 const shown=useRef(order);shown.current=order;
 const rows=()=>[...ref.current?.querySelectorAll<HTMLElement>('[data-list-reorder-item]')??[]];
 const layoutTop=(node:HTMLElement)=>{
  const transform=getComputedStyle(node).transform;
  return node.getBoundingClientRect().top-(transform==='none'?0:new DOMMatrix(transform).m42);
 };
 const remember=()=>{before.current=new Map(rows().map(node=>[node,node.getBoundingClientRect().top]));};
 const stopAnimation=(node:HTMLElement)=>{animations.current.get(node)?.cancel();animations.current.delete(node);};
 const travel=(node:HTMLElement,offset:number)=>{
  stopAnimation(node);
  if(Math.abs(offset)<1||stillMotion())return;
  const duration=parseFloat(getComputedStyle(node).getPropertyValue('--dur-180'));
  const animation=node.animate([{transform:'translateY('+offset+'px)'},{transform:'translateY(0)'}],{duration,easing:'ease-out'});
  animations.current.set(node,animation);
  animation.onfinish=()=>{if(animations.current.get(node)===animation)animations.current.delete(node);};
 };
 const paint=(g:Drag<K>)=>{
  g.node.style.transform='';
  const r=g.node.getBoundingClientRect(),b=g.host.getBoundingClientRect();
  const top=Math.max(b.top,Math.min(b.bottom-r.height,g.y-g.grab));
  g.node.style.transform='translateY('+(top-r.top)+'px)';
 };
 useLayoutEffect(()=>{
  for(const node of rows()){
   if(node===drag.current?.node)continue;
   const from=before.current.get(node);
   if(from!==undefined)travel(node,from-layoutTop(node));
  }
  before.current.clear();
  if(drag.current)paint(drag.current);
 },[preview,idsKey]);
 const move=(g:Drag<K>)=>{
  if(!g.node.isConnected)return;
  const list=rows().filter(node=>node!==g.node),from=g.order.indexOf(g.id);
  const to=list.filter(node=>g.y>layoutTop(node)+node.getBoundingClientRect().height/2).length;
  if(from!==to){
   remember();
   for(const node of list)stopAnimation(node);
   const next=g.order.filter(id=>id!==g.id);next.splice(to,0,g.id);
   g.order=next;setPreview(next);
  }
  paint(g);
 };
 const autoScroll=(g:Drag<K>)=>{
  if(drag.current!==g)return;
  if(g.port){
   const box=g.port.getBoundingClientRect(),edge=parseFloat(getComputedStyle(g.host).getPropertyValue('--gap-pane'));
   const was=g.port.scrollTop;
   if(g.y<box.top+edge)g.port.scrollTop-=edge/3;
   else if(g.y>box.bottom-edge)g.port.scrollTop+=edge/3;
   if(was!==g.port.scrollTop)move(g);
  }
  g.frame=requestAnimationFrame(()=>autoScroll(g));
 };
 const release=(g:Drag<K>)=>{
  cancelAnimationFrame(g.frame);
  if(g.host.hasPointerCapture(g.pointer))g.host.releasePointerCapture(g.pointer);
 };
 const cancel=()=>{
  const g=drag.current;if(!g)return;drag.current=null;turn.current++;
  release(g);g.node.style.transform='';
  before.current.clear();for(const animation of animations.current.values())animation.cancel();animations.current.clear();
  if(alive.current){setActive(null);setPreview(null);}
 };
 const commit=(next:K[])=>{
  const current=++turn.current;
  try{latest.current.onReorder(next);}
  finally{if(alive.current&&turn.current===current)setPreview(null);}
 };
 useEffect(()=>{
  alive.current=true;
  const escape=(event:globalThis.KeyboardEvent)=>{if(event.key==='Escape'&&drag.current){event.preventDefault();event.stopImmediatePropagation();cancel();}};
  const hidden=()=>{if(document.hidden)cancel();};
  window.addEventListener('keydown',escape,true);window.addEventListener('blur',cancel);document.addEventListener('visibilitychange',hidden);
  return()=>{alive.current=false;cancel();for(const animation of animations.current.values())animation.cancel();window.removeEventListener('keydown',escape,true);window.removeEventListener('blur',cancel);document.removeEventListener('visibilitychange',hidden);};
 },[]);
 useEffect(()=>{const g=drag.current;if(g&&(options.enabled===false||g.order.length!==options.ids.length||g.order.some(id=>!options.ids.includes(id))))cancel();},[idsKey,options.enabled]);
 return {
  ref,order,
  item:(id:K)=>({'data-list-reorder-item':'','data-reorder-id':id,'data-reorder-active':active===id||undefined}),
  grip:(id:K)=>({
   onPointerDown:(event:PointerEvent<HTMLButtonElement>)=>{
    const host=ref.current,node=event.currentTarget.closest<HTMLElement>('[data-list-reorder-item]');
    if(!host||!node||event.button!==0||latest.current.enabled===false||latest.current.ids.length<2)return;
    event.preventDefault();event.stopPropagation();event.currentTarget.focus({preventScroll:true});cancel();
    let port:HTMLElement|null=host.parentElement;
    while(port&&!/auto|scroll/.test(getComputedStyle(port).overflowY))port=port.parentElement;
    stopAnimation(node);turn.current++;
    const g:Drag<K>={id,pointer:event.pointerId,node,host,port,grab:event.clientY-node.getBoundingClientRect().top,y:event.clientY,order:[...shown.current],frame:0};
    drag.current=g;host.setPointerCapture(event.pointerId);setActive(id);g.frame=requestAnimationFrame(()=>autoScroll(g));
   },
   onKeyDown:(event:KeyboardEvent<HTMLButtonElement>)=>{
    if(!['ArrowUp','ArrowDown'].includes(event.key)||latest.current.enabled===false)return;
    event.preventDefault();const ids=[...latest.current.ids],from=ids.indexOf(id),to=from+(event.key==='ArrowUp'?-1:1);
    if(from<0||to<0||to>=ids.length)return;
    remember();ids.splice(from,1);ids.splice(to,0,id);commit(ids);
    requestAnimationFrame(()=>ref.current?.querySelector<HTMLElement>('[data-reorder-id="'+CSS.escape(id)+'"] [data-reorder-grip]')?.focus({preventScroll:true}));
   },
   'data-reorder-grip':'',
  }),
  handlers:{
   onPointerMoveCapture:(event:PointerEvent<HTMLDivElement>)=>{const g=drag.current;if(!g||event.pointerId!==g.pointer)return;event.preventDefault();event.stopPropagation();g.y=event.clientY;move(g);},
   onPointerUpCapture:(event:PointerEvent<HTMLDivElement>)=>{
    const g=drag.current;if(!g||event.pointerId!==g.pointer)return;
    event.preventDefault();event.stopPropagation();drag.current=null;release(g);
    const from=g.node.getBoundingClientRect().top;g.node.style.transform='';travel(g.node,from-g.node.getBoundingClientRect().top);setActive(null);
    if(g.order.some((id,index)=>id!==latest.current.ids[index]))commit(g.order);else setPreview(null);
   },
   onPointerCancel:cancel,onLostPointerCapture:()=>{if(drag.current)cancel();},
  },
 };
}
