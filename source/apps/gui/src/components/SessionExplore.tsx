import {useLayoutEffect,useState} from 'react';
import {cssTimeMs} from '@/lib/css-time';
import {DeckExplore as DefaultExplore} from './DeckExplore';
import {FanLayer} from './session-nav/fan';
import {fanFrame} from './session-nav/geometry';
import type {FanState} from './session-nav/state';
type Props=Parameters<typeof DefaultExplore>[0] & {fromHeader?:boolean};
function exploreHost(band:HTMLElement){return band.closest<HTMLElement>('[data-session-screen]')??band.closest<HTMLElement>('[data-file-page],[data-deck-explore-host]')!;}
function composerIn(screen:HTMLElement){return screen.querySelector<HTMLElement>(':scope > [data-session-composer]');}
function PillExplore({band,faces,state,origin,reach,create,fromHeader}:Props){
  const measure=()=>{
    const trigger=band.current!,screen=exploreHost(trigger);
    const rect=trigger.getBoundingClientRect(),host=screen.getBoundingClientRect();
    const header=screen.querySelector('[data-session-header]')?.getBoundingClientRect();
    const viewport=window.visualViewport,css=getComputedStyle(trigger);
    const left=Math.max(host.left,viewport?.offsetLeft??0),top=Math.max(header?.bottom??host.top,viewport?.offsetTop??0);
    const width=Math.min(host.right,(viewport?.offsetLeft??0)+(viewport?.width??innerWidth))-left;
    const touch=parseFloat(css.getPropertyValue('--touch')),gap=parseFloat(css.getPropertyValue('--gap-row'));
    const composerTop=fromHeader?composerIn(screen)?.getBoundingClientRect().top??host.bottom:rect.top;
    // With a keyboard and a tall draft, borrow room over the composer for the held preview.
    const visibleBottom=Math.min(host.bottom,(viewport?.offsetTop??0)+(viewport?.height??innerHeight));
    const bottom=fromHeader?Math.min(visibleBottom,Math.max(composerTop,top+5*touch)):rect.top;
    const frame=fanFrame({left,top,width,height:Math.max(0,bottom-top),touch,gap,
      originX:origin-left,originY:(fromHeader?bottom:rect.y+rect.height/2)-top,placement:'bottom',pullDown:fromHeader});
    const backdropTop=Math.max(host.top,viewport?.offsetTop??0),height=Math.max(0,visibleBottom-backdropTop);
    // The held pill stays in its original DOM and keeps pointer capture. Cut
    // its real capsule out of the blur instead of moving or cloning it.
    const pill=trigger.closest<HTMLElement>('[data-deck-pill]')??trigger,source=pill.getBoundingClientRect();
    const radius=Math.min(source.width/2,source.height/2,parseFloat(getComputedStyle(pill).borderTopLeftRadius)||0);
    const x=source.left-left,y=source.top-backdropTop,right=x+source.width,bottomEdge=y+source.height,r=radius;
    const hole=`M ${x+r} ${y} H ${right-r} A ${r} ${r} 0 0 1 ${right} ${y+r} V ${bottomEdge-r} A ${r} ${r} 0 0 1 ${right-r} ${bottomEdge} H ${x+r} A ${r} ${r} 0 0 1 ${x} ${bottomEdge-r} V ${y+r} A ${r} ${r} 0 0 1 ${x+r} ${y} Z`;
    return {...frame,overComposer:fromHeader&&bottom>composerTop+1,
      backdrop:{left,top:backdropTop,width,height,clipPath:`path(evenodd, "M 0 0 H ${width} V ${height} H 0 Z ${hole}")`}};
  };
  const [frame,setFrame]=useState(measure);
  useLayoutEffect(()=>{
    const update=()=>setFrame(measure()),observer=new ResizeObserver(update);
    const host=exploreHost(band.current!);
    observer.observe(host);
    if(fromHeader){
      const composer=composerIn(host);
      if(composer)observer.observe(composer);
      observer.observe(band.current!);
    }
    window.addEventListener('resize',update);
    window.visualViewport?.addEventListener('resize',update);
    window.visualViewport?.addEventListener('scroll',update);
    return()=>{
      observer.disconnect();
      window.removeEventListener('resize',update);
      window.visualViewport?.removeEventListener('resize',update);
      window.visualViewport?.removeEventListener('scroll',update);
    };
  },[band,fromHeader]);
  const start={x:frame.originX,y:frame.originY};
  const action=state.intent==='new'?'new':state.overview?'overview':'fan';
  const fan:FanState={phase:action,lane:state.intent==='handoff'?'handoff':action,held:true,origin:start,point:{x:start.x+state.dx,y:start.y+state.dy},ids:faces.map(f=>f.id),hot:state.preview,position:state.position,target:state.target,armed:state.overview,cancelArmed:state.intent==='keep',direction:state.direction,tier:state.tier,interval:state.interval,pulse:state.pulse,deflection:Math.max(-1,Math.min(1,state.dx/reach)),cursor:state.cursor,acquired:true,opened:state.opened,intent:state.intent};
  return <FanLayer backdrop={frame.backdrop} overComposer={frame.overComposer} faces={faces} state={fan} frame={frame} phase={fan.phase} create={create} duration={cssTimeMs(getComputedStyle(band.current!).getPropertyValue('--dur-120'))}/>;
}
export function DeckExplore(props:Props){
  const screen=props.band.current&&exploreHost(props.band.current);
  const enabled=props.placement!=='top'&&!!screen;
  return enabled?<PillExplore {...props}/>:<DefaultExplore {...props}/>;
}
