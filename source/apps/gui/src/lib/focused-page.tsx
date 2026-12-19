import {createContext,useContext,useLayoutEffect} from 'react';

type Claim=()=>()=>void;
const Claims=createContext<Claim|null>(null);
export const FocusedPageProvider=Claims.Provider;

/** A page-level task keeps its own header and leaves home navigation.
 * Each mounted owner releases its claim on exit; inert screen copies use
 * a null provider so a gesture preview cannot change the active page. */
export function useFocusedPage(on=true):void{
 const claim=useContext(Claims);
 useLayoutEffect(()=>{if(on&&claim)return claim();},[on,claim]);
}
