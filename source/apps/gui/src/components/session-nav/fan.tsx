import {useMemo,useRef} from 'react';
import {createPortal} from 'react-dom';
import {TabAvatar,type TabFace} from '@/browse/TabStrip';
import {IconCheck} from '@/components/icons';
import {nearbySlots} from '@/lib/deck-scrub';
import {useDeckArcPosition,DeckRateCue} from '@/components/DeckExplore';
import type {FanState} from './state';
import {fanPoint,outerPoint,fanScale,type FanFrame as Frame} from './geometry';
import {FanActions} from './actions';
import {fanActionMotion} from './action-motion';
import './fan.css';

const titleOf=(face:TabFace|undefined)=>face?.label??'会话';
function fanItems(position:number,count:number,frame:Frame){
  const reach=frame.slots/2;
  // Render only the nearest occurrence of each session on a short cycle.
  const firstSlot=Math.round(position-(count-1)/2);
  const candidates=nearbySlots(position,count,3).filter(({slot})=>
    Math.abs(slot-position)<reach && slot>=firstSlot && slot<firstSlot+count);
  return candidates.map(({index,slot})=>{
    const offset=slot-position,focus=Math.exp(-offset*offset*.9),edge=Math.min(1,Math.max(0,(reach-Math.abs(offset))/.5));
    return {index,slot,...fanPoint(frame,offset),scale:fanScale(offset),opacity:edge*(.5+.5*focus)};
  });
}
function TitleWords({text}:{text:string}){
  const words=useMemo(()=>Array.from(new Intl.Segmenter('zh',{granularity:'word'}).segment(text),part=>part.segment),[text]);
  return <>{words.map((word,i)=>/\p{Script=Han}/u.test(word)?<span data-fan-word key={i}>{word}</span>:word)}</>;
}
/** A fresh layer owns one continuous cyclic position per contact. */
export function FanLayer({faces,state,frame,phase,duration,backdrop,create=true,overComposer=false}:{faces:TabFace[];state:FanState;frame:Frame;phase:string;duration:number;backdrop:Pick<Frame,'left'|'top'|'width'|'height'>&{clipPath:string};create?:boolean;overComposer?:boolean}){
  const {pullDown=false}=frame;
  const lastDirection=useRef(0);if(state.direction)lastDirection.current=state.direction;
  const closing=phase==='settling'||phase==='fading';
  const animated=useDeckArcPosition(closing?state.target:state.position,Math.max(1,state.ids.length),lastDirection.current,duration,!closing,false);
  const position=closing?animated:state.position;
  const items=fanItems(position,state.ids.length,frame),candidate=state.hot===null?null:faces.find(f=>f.id===state.ids[state.hot!]);
  const previewSlot=Math.round(state.target);
  const openedSlot=state.opened+Math.round((position-state.opened)/Math.max(1,state.ids.length))*Math.max(1,state.ids.length);
  const extent=frame.guideExtent;
  const motion=fanActionMotion(frame,state,create);
  const steering=state.cursor??(state.deflection??0)*2,neutral=outerPoint(frame,0);
  const guide=Array.from({length:41},(_,i)=>outerPoint(frame,extent*(-1+i/20))).map((p,i)=>`${i?'L':'M'} ${p.x} ${p.y}`).join(' ');
  const hint=motion.control.intent==='new'?'松手新建':motion.control.intent==='overview'?'松手查看全部':null;
  // Reflect the complete drawing, including the liquid handoff. Keep the far
  // action parked just above the composer even when the viewport has extra room.
  const bottomInset=Math.max(0,frame.target.y-frame.gap-frame.touch*.1);
  return createPortal(<>
    <div data-session-selector-backdrop aria-hidden="true" className="session-selector-backdrop" style={backdrop}/>
    <div data-deck-selector data-lab-left-fan data-over-composer={overComposer||undefined} data-fan-placement={frame.placement} data-fan-slots={frame.slots} data-fan-phase={phase} data-fan-lane={state.lane??undefined} data-fan-cancel={state.cancelArmed||undefined} data-fan-selected={candidate?.id} data-fan-position={position} data-fan-total={state.ids.length} data-fan-intent={motion.control.intent} data-fan-progress={motion.control.progress} data-fan-direction={state.direction} data-fan-tier={state.tier} data-fan-interval={state.interval} data-fan-pulse={state.pulse} data-fan-cursor={steering} data-fan-angle={Math.atan2(state.origin.y-state.point.y,state.origin.x-state.point.x)*180/Math.PI} data-fan-radius={Math.hypot(state.point.x-state.origin.x,state.point.y-state.origin.y)} data-compact={frame.compact||undefined} className="lab-thumb-fan" style={{left:frame.left,top:frame.top,width:frame.width,height:frame.height}}>
    <div className="absolute inset-0" data-fan-pull-down={pullDown||undefined}
      style={pullDown?{transform:`translateY(${bottomInset}px) scaleY(-1)`}:undefined}>
      <div className="lab-fan-identities" data-dimmed={motion.control.progress>0||undefined} style={{opacity:1-.7*motion.control.progress}} aria-hidden="true">
        {items.map(item=>{const id=state.ids[item.index],face=faces.find(f=>f.id===id);return face&&<span key={item.slot} data-lab-fan-session={id} data-selected={previewSlot===item.slot||undefined} data-opened={openedSlot===item.slot||undefined} className="lab-fan-item" style={frame.placement==='bottom'?{left:item.x-frame.titleWidth/2,top:item.y-frame.face/2,width:frame.titleWidth,opacity:item.opacity,transform:`scale(${item.scale})`,transformOrigin:`50% ${frame.face/2}px`,gap:frame.gap/3}:{left:item.x-frame.face/2,top:item.y,width:frame.face+frame.gap+frame.titleWidth,opacity:item.opacity,transform:`translateY(-50%) scale(${item.scale})`,transformOrigin:`${frame.face/2}px 50%`,gap:frame.horizontal?frame.gap/1.5:frame.gap}}>
          <span className="lab-fan-face"><span className="lab-fan-face-identity"><TabAvatar f={face} bare="size-list-face" seat="row"/>{openedSlot===item.slot&&<span className="lab-fan-current" data-lab-fan-opened><IconCheck/></span>}</span></span>
          <span className="lab-fan-label" data-lab-fan-title style={{width:frame.titleWidth}}><TitleWords text={titleOf(face)}/></span>
        </span>;})}
      </div>
      <div className="lab-fan-steering" aria-hidden="true">
        <svg className="lab-fan-guide" width={frame.width} height={frame.height}><path d={guide}/></svg>
        {[-1,1].map(side=>{const t=side*extent*.6,p=outerPoint(frame,t),q=outerPoint(frame,t+.02),rotation=Math.atan2(q.y-p.y,q.x-p.x)*180/Math.PI;return <span key={side} className="lab-fan-cue" style={{left:p.x,top:p.y,rotate:`${rotation}deg`}}><DeckRateCue side={side} state={{...state,direction:-state.direction,overview:state.armed}} x={0}/></span>;})}
        <span className="deck-selector-origin" data-lab-fan-neutral data-paused={state.direction===0||undefined} style={{left:neutral.x,top:neutral.y}}/>
        <span className="lab-fan-cursor" data-lab-fan-arc-anchor style={{left:motion.arc.x,top:motion.arc.y,opacity:motion.control.progress*.18}}/>

      </div>
      <FanActions motion={motion} create={create} pullDown={pullDown}/>
      {hint&&(!pullDown||frame.slots>1)&&<span data-lab-fan-hint className="lab-fan-cancel-hint" style={{left:frame.width/2,top:Math.max(frame.gap,frame.height-frame.touch*.5)}} aria-hidden="true"><span>{hint}</span></span>}
    </div>
  </div></>,document.body);
}
