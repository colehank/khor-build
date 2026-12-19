import {createContext,useCallback,useContext,useRef} from 'react';

/** The pane owns its viewport even when its header is portalled elsewhere. */
export const ListReadingContext=createContext<HTMLElement|null>(null);
/** A composite pane delegates its one scrollport to the displayed body. */
export const ListReadingRegistrationContext=createContext<((view:HTMLDivElement|null)=>void)|null>(null);
export function useListReading(){
 const viewport=useContext(ListReadingContext),saved=useRef<{element:HTMLElement;top:number;left:number}|null>(null);
 const capture=useCallback(()=>{saved.current=viewport?{element:viewport,top:viewport.scrollTop,left:viewport.scrollLeft}:null;},[viewport]);
 const restore=useCallback(()=>{
  const at=saved.current;saved.current=null;
  if(at?.element.isConnected){at.element.scrollTop=at.top;at.element.scrollLeft=at.left;}
 },[]);
 return {capture,restore};
}
