import {createContext,useContext,type ReactNode} from 'react';
import {createPortal} from 'react-dom';

/** Rich pickers that need Radix's listbox/menu semantics must live inside
 * the owning native dialog's top layer, rather than its inert page. */
export const OverlayPortalContext=createContext<HTMLElement|null>(null);
export function useOverlayPortalContainer(){
  return useContext(OverlayPortalContext)??undefined;
}

/** Candidates must escape sticky/filtered toolbar stacking contexts, while
 * remaining in the owning native dialog's top layer when there is one. */
export function OverlayPortal({children}:{children:ReactNode}){
 const owner=useOverlayPortalContainer();
 return typeof document==='undefined'?null:createPortal(children,owner??document.body);
}
