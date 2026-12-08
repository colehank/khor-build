import {useCallback,useId,useLayoutEffect,useRef,useState} from 'react';
import {useCoarse} from '@/hooks/use-coarse';
import {lowerKeyboard,raiseKeyboard} from '@/lib/soft-keyboard';

/** A modal selection owns its focus boundary. It reserves no keyboard band or
 * conversation space; the terminal's nonmodal key panel keeps its own owner. */
export function useComposerFilePicker({field,scope,active=true}:{field:()=>HTMLElement|null|undefined;scope:string;active?:boolean}){
 const coarse=useCoarse(),saved=useRef<{field:HTMLElement;mode:string|null}|null>(null);
 const restore=useCallback(()=>{const previous=saved.current;saved.current=null;if(previous){if(previous.mode===null)previous.field.removeAttribute('inputmode');else previous.field.setAttribute('inputmode',previous.mode);}},[]);
 const id=useId(),[open,setOpen]=useState(false),current=useRef(field),resume=useRef(false);
 current.current=field;
 useLayoutEffect(()=>{setOpen(false);resume.current=false;return restore;},[scope,active,restore]);
 const show=useCallback(()=>{
  if(!active)return;
  const element=current.current();resume.current=!!element&&(element===document.activeElement||element.contains(document.activeElement));
  if(element){if(coarse){saved.current={field:element,mode:element.getAttribute('inputmode')};lowerKeyboard(element);}else element.blur();}
  setOpen(true);
 },[active,coarse]);
 const close=useCallback(()=>{
  setOpen(false);restore();
  const element=current.current();if(resume.current&&element?.isConnected){if(coarse)raiseKeyboard(element);else element.focus({preventScroll:true});}
  resume.current=false;
 },[coarse,restore]);
 return {id,open,show,close};
}
