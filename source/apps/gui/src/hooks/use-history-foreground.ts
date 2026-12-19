import {useEffect,useState} from 'react';
/** All detail/index owners retire their own leases while the view is hidden. */
export function useHistoryForeground(){
 const [visible,setVisible]=useState(()=>!document.hidden);
 useEffect(()=>{const update=()=>setVisible(!document.hidden);document.addEventListener('visibilitychange',update);return()=>document.removeEventListener('visibilitychange',update)},[]);
 return visible;
}
