import type {NavigationFeedback} from '@/lib/navigation-feedback';
/** Wide primary navigation uses the same SDK selection and press as mobile. */
import {memo,type CSSProperties,type ReactNode} from 'react';
import {SidebarTrigger} from 'glisse';
import {AppMenu} from '@/components/ui/dropdown-menu';
import {GlassCircle} from '@/components/Glass';
import {NavigationTabs,useNativeNavigationChrome} from '@/components/NavigationGlass';
import {NavBadge} from '@/components/FloatNav';
import {IconMore} from '@/components/icons';
import {NavigationOverflow,navigationItems} from '@/components/NavigationOverflow';
import {gui} from '@/gen/catalog';
import {useCoarse} from '@/hooks/use-coarse';
export type StripSeat={key:string;name:string;glyph:ReactNode;badge?:number};
type OverflowProps={seats:StripSeat[];native:boolean;portalMenu:boolean;moreOn:boolean;onGo:(key:string)=>void;onMore:()=>void;onMe:()=>void};
// An ordinary landing switch does not change the overflow material or menu.
const LandingOverflow=memo(function LandingOverflow({seats,native,portalMenu,moreOn,onGo,onMore,onMe}:OverflowProps){
  return native||portalMenu?<NavigationOverflow seats={seats} onGo={onGo} onMore={onMore} onMe={onMe}>
    {native?<button type="button" data-rail-more data-rail-item data-on={moreOn} aria-label={gui.rail_more} className="glass grid size-glass-btn flex-none place-items-center rounded-full"><IconMore/></button>:<GlassCircle data-rail-more data-on={moreOn} aria-label={gui.rail_more} tip={false}><IconMore/></GlassCircle>}
  </NavigationOverflow>:<AppMenu data-khor-glisse="navigation-menu" data-rail-more data-on={moreOn} aria-label={gui.rail_more} icon={<IconMore/>} items={navigationItems({seats,onGo,onMore,onMe})}/>;
});
export function LandingStripBody({seats,more,active,feedback,moreOn,onGo,onMore,onMe,portalMenu=false,collapsed=false}:{
  seats:StripSeat[];more:StripSeat[];active:string|null;feedback?:NavigationFeedback;moreOn:boolean;onGo:(key:string)=>void;onMore:()=>void;onMe:()=>void;
  portalMenu?:boolean;collapsed?:boolean;
}){
  const native=useNativeNavigationChrome();
  const coarse=useCoarse();
  const tabWidth=`max(var(--gap-group),calc((100cqw - var(--glass-btn) - var(--gap-in) - 2 * var(--glass-pad)) / ${seats.length}))`;
  const current=[...seats,...more].find(seat=>seat.key===active);
  if(collapsed){
    // In the content toolbar this is an ordinary leading control. The SDK
    // owns its toggle/ARIA; flex layout keeps the next toolbar adjacent.
    return <SidebarTrigger data-landing-current={current?.key??'more'} data-rail-item data-on="true"
      data-slot="button" data-glass-circle data-khor-glisse="sidebar-trigger" size={coarse?'lg':'md'}
      aria-label={current?.name??gui.rail_more} className="khor-glisse-control"
      style={native?{backdropFilter:'none',WebkitBackdropFilter:'none','--lg-glass':'transparent'} as CSSProperties:undefined}
      icon={<span data-control-icon>{current?.glyph??<IconMore/>}<NavBadge count={current?.badge}/></span>}/>;
  }
  return <div data-landing-pair style={{containerType:'inline-size'}} className="flex min-w-0 flex-1 items-center justify-between gap-in">
    <NavigationTabs feedback={feedback} data-landing-strip aria-label={gui.nav} className="min-w-0" style={{'--lg-tab-width':tabWidth} as CSSProperties} value={active??''} onValueChange={onGo} items={seats.map(seat=>({value:seat.key,label:<span className="sr-only">{seat.name}</span>,icon:<span data-rail-item data-landing={seat.key} data-on={active===seat.key} title={seat.name} className="relative flex items-center justify-center">{seat.glyph}<NavBadge count={seat.badge}/></span>}))}/>
    <LandingOverflow seats={more} native={native} portalMenu={portalMenu} moreOn={moreOn} onGo={onGo} onMore={onMore} onMe={onMe}/>
  </div>;
}
export const LandingStrip=memo(LandingStripBody);
