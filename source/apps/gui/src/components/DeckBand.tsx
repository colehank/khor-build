/** Shared session controls. The header mirrors vertical travel into the bottom selector. */
import {useEffect,useLayoutEffect,useMemo,useRef,useState,type ReactNode,type PointerEvent} from 'react';
import {MidName,TabAvatar,type TabFace} from '@/browse/TabStrip';
import {PillFace} from '@/components/ContentDeck';
import {BellMark} from '@/components/BellMark';
import {NoticeLook} from '@/components/PillNotice';
import {gui} from '@/gen/catalog';
import {cn} from '@/lib/utils';
import {feel} from '@/lib/haptics';
import {stillMotion} from '@/lib/travel';
import {useDeckPosition} from '@/hooks/use-deck-position';
import {readDeckContactLayout,sameDeckContactLayout,type DeckContactLayout} from '@/lib/deck-contact';
import {DECK_ACTION_REACH} from '@/lib/deck-intent';
import {deckScrubber,DEFAULT_DECK_TUNING,holdTiming,nearbySlots,type DeckScrubState} from '@/lib/deck-scrub';
import {deckJoystick,DECK_JOYSTICK_DEFAULTS,type DeckJoystickState,type DeckJoystickTuning} from '@/lib/deck-joystick';
import {DeckExplore} from './SessionExplore';
import './deck-band.css';

type Drag={pointer:number;touch:boolean;touchId:number|null;title:boolean;x:number;y:number;verticalScale:number;layout:DeckContactLayout;route:'joystick'|'swipe'};
export function DeckBand({faces,active,onFocus,onTitle,onOverview,onNew,tuning=DECK_JOYSTICK_DEFAULTS,renderFace,placement='bottom'}: {
  faces:TabFace[];active:string;onFocus:(id:string)=>void;onTitle?:()=>void;onOverview?:()=>void;onNew?:()=>void;
  /** Isolated fixtures can tune one contact; the App uses the approved defaults. */
  tuning?:DeckJoystickTuning;
  renderFace?:(face:TabFace,role:'prev'|'cur'|'next')=>ReactNode;
  placement?:'top'|'bottom'|'header';
}) {
  const header=placement==='header';
  const upward=placement==='bottom';
  const gesture=upward?gui.deck_gesture:gui.deck_gesture_down;
  const band=useRef<HTMLDivElement>(null),drag=useRef<Drag|null>(null),pendingTap=useRef(false),touchContact=useRef<number|null>(null);
  const latest=useRef({faces,active,onFocus,onTitle,onOverview,onNew,tuning});latest.current={faces,active,onFocus,onTitle,onOverview,onNew,tuning};
  const at=Math.max(0,faces.findIndex(f=>f.id===active));
  const [state,setState]=useState<DeckScrubState>({opened:at,preview:at,position:at,mode:'idle',source:'swipe',direction:0,holding:false,...holdTiming(0,250)});
  const [steering,setSteering]=useState<DeckJoystickState>({phase:'idle',preview:at,dx:0,dy:0,direction:0,interval:tuning.slowMs,overview:false,tier:0,pulse:0,position:at,target:at,opened:at,intent:'keep'});
  const alive=useRef(true),prior=useRef(at),focusDirection=useRef(0);
  const priorIntent=useRef<DeckJoystickState['intent']>('keep');
  const focus=(index:number)=>{const now=latest.current,f=now.faces[index];if(f&&f.id!==now.active)now.onFocus(f.id);};
  const engine=useMemo(()=>deckScrubber(faces.length,at,s=>{
    if(!alive.current)return;
    if(s.preview!==prior.current&&s.mode==='swipe')feel('threshold');
    prior.current=s.preview;setState(s);
  },focus,undefined,()=>({...DEFAULT_DECK_TUNING,longPressMs:Infinity})),[faces.length]);
  const steer=useMemo(()=>deckJoystick(faces.length,at,s=>{
    if(s.phase==='idle'||s.intent==='keep')priorIntent.current='keep';
    if(s.phase==='steering'&&s.intent!=='handoff'&&s.intent!=='keep'){
      if(s.intent!==priorIntent.current&&(s.intent!=='switch'||priorIntent.current==='new'||priorIntent.current==='overview'))feel('threshold');
      priorIntent.current=s.intent;
    }
    if(!alive.current)return;
    if(s.preview!==prior.current&&s.phase==='steering')feel('threshold');
    prior.current=s.preview;
    if((s.phase==='steering'||s.phase==='pull')&&engine.read().mode==='pending')engine.cancel();
    setSteering(s);
  },focus,()=>latest.current.onOverview?.(),undefined,()=>latest.current.tuning,onNew?()=>latest.current.onNew?.():undefined),[faces.length,at,!!onNew]);
  const clearCapture=()=>{
    const d=drag.current;drag.current=null;touchContact.current=null;
    // WebKit can retire capture before delivering the contact's final event.
    // Capture cleanup must never interrupt the engine's release/cancel below.
    try{if(d&&band.current?.hasPointerCapture(d.pointer))band.current.releasePointerCapture(d.pointer);}catch{}
  };
  const cancel=()=>{pendingTap.current=false;clearCapture();steer.cancel();engine.select(Math.max(0,latest.current.faces.findIndex(f=>f.id===latest.current.active)));};
  const ids=JSON.stringify(faces.map(f=>f.id));
  useLayoutEffect(()=>{cancel();},[engine,steer,active,ids,placement]);
  useEffect(()=>{alive.current=true;return()=>{alive.current=false;steer.dispose();engine.cancel();};},[engine,steer]);
  const finish=(id:number)=>{
    const d=drag.current;if(!d||id!==d.pointer)return;
    // Viewport metrics can change before its resize event is delivered.
    // Releasing in that interval must still cancel the old contact.
    if(!band.current||!sameDeckContactLayout(d.layout,readDeckContactLayout(band.current))){cancel();return;}
    // A touch tap opens on its compatibility click. Opening on pointerup
    // would let that click hit the newly mounted sheet's scrim instead.
    clearCapture();
    if(d.route==='joystick')engine.cancel();
    pendingTap.current=(d.route==='swipe'?engine.release(stillMotion()):steer.release())==='tap'&&d.title;
  };
  useEffect(()=>{
    const b=band.current;if(!b)return;
    let width=b.clientWidth;
    const measure=()=>b.style.setProperty('--deck-band-width',`${b.clientWidth}px`);measure();
    const resize=new ResizeObserver(()=>{if(width!==b.clientWidth){cancel();width=b.clientWidth;measure();}});resize.observe(b);
    const blur=()=>cancel(),hidden=()=>{if(document.visibilityState!=='visible')cancel();};
    const viewport=()=>{if(drag.current)cancel();};
    const key=(e:KeyboardEvent)=>{if(e.key==='Escape'&&drag.current){cancel();e.preventDefault();e.stopPropagation();}};
    const multi=(e:globalThis.PointerEvent)=>{if(!e.isPrimary||drag.current)cancel();};
    const pointerEnd=(e:globalThis.PointerEvent)=>{
      if(drag.current?.pointer!==e.pointerId)return;
      if(e.type==='pointercancel')cancel();else finish(e.pointerId);
    };
    const start=(e:TouchEvent)=>{
      if(e.touches.length>1){cancel();return;}
      const t=Array.from(e.changedTouches).find(t=>t.target instanceof Node&&b.contains(t.target));if(!t)return;
      // The native touchstart can precede React's pointerdown, or follow it.
      touchContact.current=t.identifier;
      const d=drag.current;if(d?.touch&&d.touchId===null)d.touchId=t.identifier;
    };
    const end=(e:TouchEvent)=>{
      const d=drag.current,remaining=Array.from(e.touches);
      if(!remaining.some(t=>t.identifier===touchContact.current))touchContact.current=null;
      if(!d?.touch)return;
      if(Array.from(e.changedTouches).some(t=>t.identifier===d.touchId)){
        if(e.type==='touchcancel')cancel();else finish(d.pointer);
      }else if(d.touchId===null?remaining.length===0:!remaining.some(t=>t.identifier===d.touchId)){
        // The owner vanished without a matching end: discard the uncertain
        // selection instead of leaving a held layer or committing another finger.
        cancel();
      }
    };
    const move=(e:TouchEvent)=>{if(drag.current&&(steer.read().phase==='steering'||steer.read().phase==='pull'))e.preventDefault();};
    window.addEventListener('touchstart',start,{capture:true,passive:true});window.addEventListener('touchend',end,{capture:true,passive:true});window.addEventListener('touchcancel',end,{capture:true,passive:true});window.addEventListener('touchmove',move,{passive:false,capture:true});
    window.addEventListener('pointerup',pointerEnd,true);window.addEventListener('pointercancel',pointerEnd,true);
    window.addEventListener('pointerdown',multi,true);window.addEventListener('blur',blur);window.addEventListener('pagehide',blur);document.addEventListener('visibilitychange',hidden);window.addEventListener('keydown',key,true);
    window.addEventListener('resize',viewport);window.visualViewport?.addEventListener('resize',viewport);
    return()=>{resize.disconnect();window.removeEventListener('touchstart',start,true);window.removeEventListener('touchend',end,true);window.removeEventListener('touchcancel',end,true);window.removeEventListener('touchmove',move,true);window.removeEventListener('pointerup',pointerEnd,true);window.removeEventListener('pointercancel',pointerEnd,true);window.removeEventListener('pointerdown',multi,true);window.removeEventListener('blur',blur);window.removeEventListener('pagehide',blur);document.removeEventListener('visibilitychange',hidden);window.removeEventListener('keydown',key,true);window.removeEventListener('resize',viewport);window.visualViewport?.removeEventListener('resize',viewport);clearCapture();};
  },[engine,steer]);
  const down=(e:PointerEvent)=>{
    if(!e.isPrimary){cancel();return;}if(e.button!==0||drag.current||!band.current)return;
    if(engine.read().mode==='settling'){engine.arrive();return;}
    if(e.target instanceof Element&&e.target.closest('input,textarea,[contenteditable=true],[data-band-control]'))return;
    if(window.getSelection()?.isCollapsed===false)return;
    pendingTap.current=false;
    const cs=getComputedStyle(band.current),step=parseFloat(cs.getPropertyValue('--glass-btn'))+3*parseFloat(cs.getPropertyValue('--gap-pane'));
    const touch=parseFloat(cs.getPropertyValue('--touch'))||44;
    let verticalScale=1;
    if(header){
      // On a landscape phone the software keyboard can sit closer than the far detent.
      const viewport=window.visualViewport;
      const viewportBottom=(viewport?.offsetTop??0)+(viewport?.height??innerHeight);
      const screenBottom=band.current.closest('[data-session-screen]')?.getBoundingClientRect().bottom??viewportBottom;
      const available=Math.min(screenBottom,viewportBottom)-e.clientY-touch/2;
      verticalScale=Math.max(1,DECK_ACTION_REACH.bottom.overview*touch/Math.max(touch,available));
    }
    drag.current={pointer:e.pointerId,touch:e.pointerType==='touch',touchId:e.pointerType==='touch'?touchContact.current:null,title:header||!!(e.target instanceof Element&&e.target.closest('[data-band-seg="cur"]')),
      x:e.clientX,y:e.clientY,verticalScale,layout:readDeckContactLayout(band.current),route:'joystick'};
    engine.start(e.clientX,e.clientY,band.current.clientWidth,step);
    steer.start(e.clientX,0,touch);e.preventDefault();
    try{band.current.setPointerCapture(e.pointerId);}catch{cancel();}
  };
  const moving=(e:PointerEvent)=>{
    const d=drag.current;if(!d||d.pointer!==e.pointerId)return;
    if(d.route==='joystick'){
      const dy=(e.clientY-d.y)*(upward?1:-1);
      steer.move(e.clientX,dy*(steer.read().phase==='steering'?d.verticalScale:1));
      const phase=steer.read().phase;
      if(header&&(phase==='swipe'||phase==='pull')){cancel();return;}
      if(phase==='swipe'){
        d.route='swipe';steer.cancel();
        engine.move(e.clientX,e.clientY);
      }else if(steer.read().phase==='idle')cancel();
    }else engine.move(e.clientX,e.clientY);
  };
  const lost=(e:PointerEvent)=>{if(e.type==='lostpointercapture'&&e.target!==e.currentTarget&&band.current?.hasPointerCapture(e.pointerId))return;if(drag.current?.pointer===e.pointerId)cancel();};
  const onTitleClick=(e:{detail:number})=>{if(e.detail===0||pendingTap.current){pendingTap.current=false;const now=latest.current;(now.onTitle??now.onOverview)?.();}};
  const body = (f: TabFace, role: "prev" | "cur" | "next") =>
    // **What stops this session takes the pill's look** (NOTICE-BRIEF):
    // the kind's mark in the face's seat, the short line in the name's
    // room — each tab its own, so a swipe works the same with one showing.
    renderFace ? (role === "cur" && onTitle ? <button type="button" aria-description={onOverview?gesture:undefined} data-deck-title className="flex h-full min-h-touch min-w-0 flex-1 items-center text-left" onClick={e=>{onTitleClick(e);}}>{renderFace(f,role)}</button> : renderFace(f,role)) : f.interaction?.notices?.length ? (
      role === "cur" && onTitle ? (
        <button
          type="button"
          aria-description={onOverview?gesture:undefined} data-deck-title
          data-deck-notice={f.interaction?.notices[0].kind}
          onClick={(e) => {
            onTitleClick(e);
          }}
          className="flex h-full min-h-touch min-w-0 flex-1 items-center gap-in text-left text-body"
        >
          <NoticeLook list={f.interaction?.notices} seat="size-glass-item-h" />
        </button>
      ) : (
        <span data-deck-notice={f.interaction?.notices[0].kind} className="flex h-full min-w-0 flex-1 items-center gap-in text-body">
          <NoticeLook list={f.interaction?.notices} seat="size-glass-item-h" />
        </span>
      )
    ) : (
    <>
      <PillFace data-deck-face>
        <TabAvatar f={f} bare="size-tab-face" seat="tab" />
      </PillFace>
      {f.rang && <BellMark />}
      {role === "cur" && onTitle ? (
        <button
          type="button"
          aria-description={onOverview?gesture:undefined} data-deck-title
          onClick={(e) => {
            onTitleClick(e);
          }}
          // The finger's floor on the title (the 44 touch rule): the band
          // row is 36 tall, so the button wears it and the row clips it.
          className={cn("flex min-h-touch items-center text-left text-body", f.interaction?.drop && "min-w-0 flex-1")}
        >
          {f.interaction?.drop ? <MidName text={f.interaction?.drop.name} even /> : f.label}
        </button>
      ) : (
        <span aria-description={onOverview?gesture:undefined} data-deck-title={role === "cur" ? "" : undefined} className={cn("text-body", f.interaction?.drop && "flex min-w-0 flex-1")}>
          {f.interaction?.drop ? <MidName text={f.interaction?.drop.name} even /> : f.label}
        </span>
      )}
    </>
    );

  const exploring=steering.phase==='steering';
  const following=state.mode==='swipe'||state.mode==='settling';
  const position=useDeckPosition(exploring?steering.preview:state.preview,faces.length,exploring?steering.direction:focusDirection.current,exploring?steering.position:following?state.position:undefined,ids);
  const anchor=Math.round(position),slots=nearbySlots(position,faces.length,1),past=state.mode==='swipe'&&state.preview!==state.opened;
  const previewing=state.mode==='swipe'&&!state.holding,selecting=state.mode==='swipe';
  return <>
    <div ref={band} data-deck-band data-band-size={faces.length} data-band-past={past||undefined} data-band-phase={exploring?'rail':steering.phase==='pending'?'pending':state.mode}
      data-band-steer-phase={steering.phase} data-band-direction={exploring?steering.direction:state.direction} data-band-preview={faces[exploring?steering.preview:state.preview]?.id}
      data-band-tier={steering.tier} data-band-interval={steering.interval} data-band-pulse={steering.pulse} data-band-overview={steering.overview}
      data-sheet-hold={!!onOverview||exploring||undefined} className={cn("deck-band relative min-w-0",header?"flex h-full flex-1 items-center max-w-full":"h-full flex-1 overflow-hidden")}
      tabIndex={onOverview&&!onTitle?0:undefined} role={onOverview&&!onTitle?'button':undefined} aria-label={onOverview&&!onTitle?gui.switch_tabs(faces.length):undefined}
      aria-description={onOverview&&!onTitle?gesture:undefined}
      style={{touchAction:'none'}} onPointerDown={down} onPointerMove={moving} onPointerUp={e=>finish(e.pointerId)} onPointerCancel={lost} onLostPointerCapture={lost}
      onClick={e=>{if(pendingTap.current||e.detail===0&&!onTitle)onTitleClick(e);}}
      onKeyDown={e=>{if(e.target instanceof Element&&e.target.closest('input,textarea,[contenteditable=true]'))return;
        if(onOverview&&(e.key===(upward?'ArrowUp':'ArrowDown')||!onTitle&&(e.key==='Enter'||e.key===' '))){e.preventDefault();onOverview();}
        else if(faces.length&&(e.key==='ArrowLeft'||e.key==='ArrowRight')){e.preventDefault();focusDirection.current=e.key==='ArrowRight'?1:-1;focus((at+focusDirection.current+faces.length)%faces.length);}}}
      onContextMenu={e=>{if(state.mode!=='idle'||steering.phase!=='idle')e.preventDefault();}}>
      {header && faces[at] && <button type="button" data-session-identity data-deck-title
        aria-label={gui.session_header_open(faces[at].label)} aria-description={gui.session_header_hold}
        onClick={onTitleClick} className="flex h-full min-h-touch min-w-0 w-full items-center gap-in text-left text-body">
        {renderFace?.(faces[at],'cur')}
      </button>}
      {!header&&faces.length>0&&slots.map(({slot,index})=>{
        const f=faces[index],role=slot===anchor?'cur':slot<anchor?'prev':'next',offset=slot-position;
        return <div key={slot} data-band-id={f.id} data-band-seg={role} aria-hidden={f.id!==active||undefined}
          className="deck-band-face absolute inset-0 flex items-center overflow-hidden text-foreground will-change-transform"
          style={{visibility:Math.abs(offset)>=1?'hidden':undefined,transform:`translate3d(calc(${offset} * var(--deck-band-width)),0,0)`,opacity:previewing&&((past&&index===state.opened)||(!past&&index!==state.opened)) ? .4 : 1}}>
          <div data-band-body className="flex h-full flex-none items-center gap-in overflow-hidden whitespace-nowrap pe-row" style={{width:'var(--deck-band-width)'}}>{body(f,f.id===active?'cur':slot<state.opened?'prev':'next')}</div>
        </div>;
      })}
      {selecting&&<span data-band-count className="deck-band-count" aria-hidden="true">{state.preview+1}/{faces.length}</span>}
    </div>
    {exploring&&<DeckExplore fromHeader={header} placement={placement==='header'?'bottom':placement} band={band} faces={faces} state={steering} origin={drag.current?.x??0} reach={tuning.reach} overview={!!onOverview} create={!!onNew}/>}
  </>;
}
