import {useCallback,useLayoutEffect,useRef} from 'react';

/** Stable event identity with the latest committed owner. An interrupted render
 * must not lend its machine, launch or creation state to an existing control. */
export function useCommittedCallback<Args extends unknown[],Result>(callback:(...args:Args)=>Result):(...args:Args)=>Result{
 const committed=useRef(callback);
 useLayoutEffect(()=>{committed.current=callback;});
 return useCallback((...args:Args)=>committed.current(...args),[]);
}
