import type {NavigationFeedback} from '@/lib/navigation-feedback';
/** Narrow navigation: SDK TabBar owns selection travel, press and keyboard. */
import {memo,useRef,useState,type CSSProperties,type ReactNode} from 'react';
import {IconMore} from '@/components/icons';
import {NavigationOverflow} from '@/components/NavigationOverflow';
import {NavigationTabs} from '@/components/NavigationGlass';
import {gui} from '@/gen/catalog';
import {cn} from '@/lib/utils';

export type NavSeat={key:string;name:string;glyph:ReactNode;badge?:number};
export function NavBadge({count}:{count?:number}){
  return count!==undefined&&count>0?<span data-nav-badge className="absolute -top-1 -right-2 min-w-4 rounded-full bg-badge px-1 text-center text-caption leading-4 tabular-nums text-badge-foreground">{count}</span>:null;
}
export const FloatNav=memo(function FloatNav({seats,more,active,feedback,moreOn,onGo,onMore,onMe,className}:{
  seats:NavSeat[];more:NavSeat[];active:string|null;feedback?:NavigationFeedback;moreOn:boolean;onGo:(key:string)=>void;onMore:()=>void;onMe:()=>void;className?:string;
}){
  const [overflow,setOverflow]=useState(false);
  const tabs=useRef<HTMLDivElement>(null);
  return <div data-floating-navigation className={cn('relative max-w-[calc(100%-2*var(--nav-gap))]',className)}>
    <NavigationTabs feedback={feedback} ref={tabs} data-float-nav aria-label={gui.nav} style={{'--lg-tab-width':'min(calc(var(--nav-item) + var(--gap-in)),calc((100vw - 2 * var(--nav-gap) - 2 * var(--lg-tab-inset)) / 5))'} as CSSProperties} value={overflow?'more':active??(moreOn?'more':'')} onValueChange={key=>key==='more'?setOverflow(open=>!open):onGo(key)} items={[
      ...seats.map(seat=>({value:seat.key,label:<span data-nav-item={seat.key} data-landing={seat.key} data-on={active===seat.key}>{seat.name}</span>,icon:<span className="relative">{seat.glyph}<NavBadge count={seat.badge}/></span>})),
      {value:'more',label:<span data-nav-more data-on={moreOn}>{gui.rail_more}</span>,icon:<IconMore/>},
    ]}/>
    {/* Menu has no controlled/custom trigger API. Keep the existing popup as
        the explicit adapter for the fifth SDK tab, anchored to its segment. */}
    <NavigationOverflow seats={more} onGo={onGo} onMore={onMore} onMe={onMe} mobile open={overflow} onOpenChange={setOverflow} onCloseFocus={()=>Array.from(tabs.current?.querySelectorAll<HTMLElement>('[role="tab"]')??[]).filter(tab=>!tab.closest('[aria-hidden="true"],[inert]')&&tab.getClientRects().length>0).at(-1)?.focus({preventScroll:true})}>
      <button type="button" aria-hidden="true" tabIndex={-1} className="pointer-events-none absolute top-0 right-0 h-full w-1/5 opacity-0"/>
    </NavigationOverflow>
  </div>;
});
