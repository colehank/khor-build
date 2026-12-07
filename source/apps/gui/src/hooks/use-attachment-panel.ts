import {useCallback,useId,useLayoutEffect,useRef,useState,type RefObject} from 'react';
import {useCoarse} from '@/hooks/use-coarse';
import {footHeld,holdFoot,keyboardCover,keyboardHeight,keyboardShown,waitForKeyboardReturn} from '@/lib/viewport';
import {lowerKeyboard,raiseKeyboard,onKeyboardChange} from '@/lib/soft-keyboard';

/** GUI drafts and terminal transfers share one keyboard-band lifetime.
 * Field focus stays with the owner; a panel is not a modal or a second draft. */
export function useAttachmentPanel({field,viewport,scope,active=true,terminal=false}:{
  field:()=>HTMLElement|null|undefined;
  viewport:RefObject<HTMLElement|null>;
  scope:string;
  active?:boolean;
  terminal?:boolean;
}){
  const coarse=useCoarse(),id=useId();
  const current=useRef(field);current.current=field;
  const [open,setOpen]=useState(false),[height,setHeight]=useState(0);
  const keyboard=useRef(false),release=useRef<(()=>void)|null>(null),waiting=useRef<(()=>void)|null>(null);
  const inputMode=useRef<{field:HTMLElement;value:string|null}|null>(null);
  const releaseFoot=useCallback(()=>{
    waiting.current?.();waiting.current=null;
    const done=release.current;release.current=null;done?.();
  },[]);
  const restoreMode=useCallback(()=>{
    const saved=inputMode.current;inputMode.current=null;
    if(!saved||terminal)return;
    if(saved.value===null)saved.field.removeAttribute('inputmode');else saved.field.setAttribute('inputmode',saved.value);
  },[terminal]);
  useLayoutEffect(()=>{
    setOpen(false);keyboard.current=false;
    return()=>{releaseFoot();restoreMode();};
  },[scope,active,releaseFoot,restoreMode]);
  const show=useCallback((resumeKeyboard=false)=>{
    if(open||!active)return;
    releaseFoot();
    const element=current.current(),covered=coarse?keyboardCover():0,previous=coarse?footHeld():null;
    const size=Math.max(covered,previous??0,covered?0:keyboardHeight());
    keyboard.current=(covered>0||resumeKeyboard)&&!!element;
    if(coarse){
      holdFoot(size);
      release.current=()=>{if(footHeld()===size)holdFoot(previous);};
      if(element){inputMode.current={field:element,value:element.getAttribute('inputmode')};lowerKeyboard(element);}
    }else if(!terminal){
      const host=viewport.current?.closest<HTMLElement>('[data-session-screen]')??viewport.current;
      if(host){
        const old=host.style.getPropertyValue('--attachment-panel-room');
        host.style.setProperty('--attachment-panel-room',`${size}px`);
        release.current=()=>{if(old)host.style.setProperty('--attachment-panel-room',old);else host.style.removeProperty('--attachment-panel-room');};
      }
    }
    setHeight(size);setOpen(true);
  },[open,active,coarse,releaseFoot,viewport,terminal]);
  const close=useCallback((returnKeyboard=true)=>{
    const element=current.current();
    if(returnKeyboard&&coarse&&keyboard.current&&element?.isConnected){
      raiseKeyboard(element);waiting.current?.();waiting.current=waitForKeyboardReturn(releaseFoot);
    }else{
      if(element?.isConnected&&coarse){if(terminal)lowerKeyboard(element);else element.blur();}
      releaseFoot();restoreMode();
      if(returnKeyboard&&!coarse&&terminal&&element?.isConnected)element.focus({preventScroll:true});
    }
    keyboard.current=false;setOpen(false);
  },[coarse,releaseFoot,restoreMode,terminal]);
  useLayoutEffect(()=>{
    if(!open||!coarse)return;
    let lowering=keyboardCover()>0,finished=false;
    const check=()=>{
      if(finished)return;
      if(lowering){if(!keyboardCover())lowering=false;return;}
      if(keyboardShown()&&document.activeElement===current.current()){
        finished=true;setOpen(false);releaseFoot();restoreMode();
      }
    };
    const stop=onKeyboardChange(check);
    window.visualViewport?.addEventListener('resize',check);
    return()=>{stop();window.visualViewport?.removeEventListener('resize',check);};
  },[open,coarse,releaseFoot,restoreMode]);
  useLayoutEffect(()=>{
    if(!open)return;
    const outside=(event:PointerEvent)=>{
      const target=event.target;if(!(target instanceof Element))return;
      if(target.closest('[data-attachment-picker],[data-attachment-file],[data-lab-add],[data-term-key="attach"]'))return;
      const element=current.current();
      if(target===element||terminal&&target.closest('.xterm-screen')){keyboard.current=true;close();}
      else if(target.closest('[data-chat-scroll],[data-machine-chat-scroll],.xterm-screen'))close(false);
    };
    const escape=(event:KeyboardEvent)=>{
      if(event.key!=='Escape'||event.isComposing||event.target instanceof Element&&event.target.closest('[role="dialog"],[role="menu"],[data-attachment-file]'))return;
      event.preventDefault();event.stopPropagation();close();
    };
    document.addEventListener('pointerdown',outside,true);
    document.addEventListener('keydown',escape,true);
    return()=>{document.removeEventListener('pointerdown',outside,true);document.removeEventListener('keydown',escape,true);};
  },[open,close,terminal]);
  return{id,open,height,keyboard,show,close};
}
