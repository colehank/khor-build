import type {MenuEntry} from "glisse";
import {useRef,type ReactElement} from "react";
import type {NavSeat} from "@/components/FloatNav";
import {IconGear,IconNetwork} from "@/components/icons";
import {ActionMenu} from "@/components/ui/action-menu";
import {gui,menu} from "@/gen/catalog";

export function navigationItems({seats,onGo,onMore,onMe}:{seats:NavSeat[];onGo:(key:string)=>void;onMore:()=>void;onMe:()=>void}):MenuEntry[]{
  return [
    {label:<span data-nav-me>{gui.my_khor}</span>,icon:<IconNetwork/>,onSelect:onMe},
    ...seats.map(seat=>({label:<span data-more-landing={seat.key}>{seat.name}{!!seat.badge&&<span className="ml-2 tabular-nums">{seat.badge}</span>}</span>,icon:seat.glyph,onSelect:()=>onGo(seat.key)})),
    {label:<span data-nav-more-page>{menu.settings}</span>,icon:<IconGear/>,onSelect:onMore},
  ];
}

/** Hidden landings and More are peers; each opens its own navigation. */
export function NavigationOverflow({seats,onGo,onMore,onMe,mobile=false,children,open,onOpenChange,onCloseFocus}: {
  seats:NavSeat[];onGo:(key:string)=>void;onMore:()=>void;onMe:()=>void;mobile?:boolean;children:ReactElement;open?:boolean;onOpenChange?:(open:boolean)=>void;onCloseFocus?:()=>void;
}) {
  const outside=useRef(false);
  return <ActionMenu trigger={children} label={gui.rail_more} items={navigationItems({seats,onGo,onMore,onMe})}
    open={open} onOpenChange={next=>{if(next)outside.current=false;onOpenChange?.(next);}}
    contentProps={{'data-nav-menu':true,className:'min-w-nav-menu'}} align="end" side={mobile?'top':'bottom'}
    onInteractOutside={event=>{const tab=(event.target as HTMLElement)?.closest?.('[data-float-nav] [role=tab]');if(mobile&&tab?.querySelector('[data-nav-more]'))event.preventDefault();else outside.current=true;}}
    onCloseAutoFocus={event=>{if(outside.current){outside.current=false;event.preventDefault();return;}if(onCloseFocus){event.preventDefault();onCloseFocus();}}}/>;
}
