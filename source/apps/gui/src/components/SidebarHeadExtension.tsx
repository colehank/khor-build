import {createContext,useContext,type ReactNode} from 'react';
import {createPortal} from 'react-dom';

export const SidebarHeadExtensionContext=createContext<HTMLElement|null>(null);

/** Keep subordinate sidebar controls in the one measured header. A narrow
 * page without that seat retains its own in-flow head and scroll owner. */
export function SidebarHeadExtension({children}:{children:ReactNode}){
  const seat=useContext(SidebarHeadExtensionContext);
  return seat?createPortal(children,seat):children;
}
