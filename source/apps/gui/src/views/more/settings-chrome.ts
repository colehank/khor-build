import {createContext} from 'react';

export type SettingsLeave = (proceed:()=>void)=>void;
/** The selected page owns its title, verbs and guarded back action. */
export const SettingsChrome = createContext<{
  seat:HTMLElement|null;
  exit:()=>void;
  register:(back:()=>void,beforeLeave?:SettingsLeave,showHeader?:boolean)=>()=>void;
}|null>(null);
