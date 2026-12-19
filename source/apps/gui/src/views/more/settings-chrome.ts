import {createContext} from 'react';

/** Defer the whole navigation until the current draft owner allows it. */
export type SettingsLeave = (proceed:()=>void)=>void;
/** The selected page owns its title, verbs and guarded back action. */
export const SettingsChrome = createContext<{
  seat:HTMLElement|null;
  exit:()=>void;
  register:(back:()=>void,beforeLeave?:SettingsLeave,showHeader?:boolean)=>()=>void;
}|null>(null);
