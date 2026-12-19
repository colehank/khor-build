import {useSyncExternalStore} from 'react';

// A material capability only needs the root attributes and their event. Keep
// it independent of native IPC/bootstrap so shared controls stay SSR-safe.
const nativeChrome=()=>typeof document!=='undefined'&&document.documentElement.hasAttribute('data-window-transparent')&&document.documentElement.hasAttribute('data-window-native-chrome');
const serverChrome=()=>false;
const subscribe=(run:()=>void)=>{
  window.addEventListener('khor:window-surface',run);
  return()=>window.removeEventListener('khor:window-surface',run);
};
export const useNativeNavigationChrome=()=>useSyncExternalStore(subscribe,nativeChrome,serverChrome);
