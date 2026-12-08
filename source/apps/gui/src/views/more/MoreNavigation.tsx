import type {ComponentType} from 'react';
import {SidebarContent,SidebarGroup,SidebarGroupContent,SidebarMenu,SidebarMenuButton,SidebarMenuItem} from 'glisse';
import {IconAppearance,IconChevronRight,IconFiles,IconInfo,IconNetwork,IconPulse,IconSessions,IconShield,IconStore} from '@/components/icons';
import type {MorePage} from '@/lib/more-navigation';
import {moreName} from './MorePage';
import {SideSeat} from '@/components/SideHead';
import {ScrollArea} from '@/components/ScrollArea';
import {menu} from '@/gen/catalog';
import {walkList} from '@/lib/shortcuts';
import {cn} from '@/lib/utils';

type NavigationPage=Exclude<MorePage,'me'|'terminal'>;
const glyphs:Record<NavigationPage,ComponentType<{className?:string}>>={
 appearance:IconAppearance,session:IconSessions,workspace:IconFiles,connection:IconNetwork,
 security:IconShield,about:IconInfo,store:IconStore,doctor:IconPulse,
};
const groups=[['session','workspace','appearance'],['connection','security','store','doctor'],['about']] as const;

/** Categories belong to the Sidebar; the active page owns its Toolbar. */
export function MoreNavigation({page,narrow,onPage}:{page:MorePage;narrow:boolean;onPage:(page:MorePage)=>void}){
 const selected=narrow?null:page==='terminal'?'session':page;
 const content=<div data-settings-navigation data-settings-narrow={narrow||undefined} className={cn("flex min-w-0 flex-col gap-group",narrow&&"mx-auto w-full max-w-[calc(var(--measure)+2*var(--page-inset))] px-page pt-in pb-[var(--nav-room)]")}>
  {groups.map((items,index)=><SidebarGroup key={index} data-more-group={index} className={narrow?"p-0":undefined}>
   <SidebarGroupContent><SidebarMenu data-more-card data-settings-card={narrow?"":undefined} className={narrow?"gap-0":undefined}>{items.map(key=>{
    const Glyph=glyphs[key];
    return <SidebarMenuItem key={key} data-setting-row={narrow?"nav":undefined}><SidebarMenuButton value={key} data-more-open={key}
      className={narrow?"w-full rounded-none px-row":undefined}
      data-on={selected===key} isActive={selected===key} size={narrow?'lg':'default'} onClick={()=>onPage(key)}>
     <span data-more-glyph={key}><Glyph/></span><span className="min-w-0 flex-1 truncate">{moreName(key)}</span>
     {narrow&&<IconChevronRight/>}
    </SidebarMenuButton></SidebarMenuItem>;
   })}</SidebarMenu></SidebarGroupContent>
  </SidebarGroup>)}
  </div>;
 return narrow?<ScrollArea data-more-list data-settings-categories-scroll bar="var(--band-h, 0px)" className="min-h-0 flex-1"
   onKeyDown={event=>walkList(event,'[data-more-open]')}>{content}</ScrollArea>
  :<><SideSeat><h1 data-list-title className="min-w-0 flex-1 truncate text-title-lg">{menu.settings}</h1></SideSeat><SidebarContent data-more-list className="min-h-0">{content}</SidebarContent></>;
}
