import type {ComponentType} from "react";
import {SidebarContent,SidebarGroup,SidebarGroupContent,SidebarMenu,SidebarMenuButton,SidebarMenuItem} from 'glisse';
import {IconAppearance, IconChevronRight, IconFiles, IconInfo, IconNetwork, IconPulse, IconSessions, IconShield, IconStore} from "@/components/icons";
import {NarrowHead,SideSeat} from "@/components/SideHead";
import type {MorePage} from "@/lib/more-navigation";
import {walkList} from "@/lib/shortcuts";
import {cn} from "@/lib/utils";
import {menu} from "@/gen/catalog";
import {moreName} from "./MorePage";

type NavigationPage = Exclude<MorePage,"me"|"terminal">;
const glyphs:Record<NavigationPage,ComponentType<{className?:string;'data-more-glyph'?:string}>> = {
  appearance:IconAppearance,session:IconSessions,workspace:IconFiles,
  connection:IconNetwork,security:IconShield,about:IconInfo,
  store:IconStore,doctor:IconPulse,
};
const groups = [["session","workspace","appearance"],["connection","security","store","doctor"],["about"]] as const;

/** The same grouped navigation stays beside every More page. */
export function MoreNavigation({page,narrow,onPage}: {
  page:MorePage|null;narrow:boolean;
  onPage:(page:MorePage)=>void;
}) {
  const selected = narrow ? null : page === "terminal" ? "session" : page;
  const tabStop = selected ?? groups[0][0];
  const row = (key:NavigationPage) => {
    const Glyph = glyphs[key];
    return <SidebarMenuItem key={key}><SidebarMenuButton data-khor-glisse="sidebar-menu" data-setting-row="nav" data-more-open={key}
      data-on={selected === key}
      isActive={selected===key} size={narrow?'lg':'default'} tabIndex={tabStop === key ? 0 : -1}
      onClick={()=>onPage(key)}
    >
      <Glyph data-more-glyph={key}/>
      <span>{moreName(key)}</span>
      {narrow && <IconChevronRight className="text-tertiary"/>}
    </SidebarMenuButton></SidebarMenuItem>;
  };
  return <SidebarContent data-more-list role="navigation" aria-label={menu.settings} data-khor-glisse="sidebar-content"
    onKeyDown={narrow?event=>walkList(event,"[data-more-open]"):undefined}
    className={cn(narrow && "pb-[var(--nav-room)]")}>
    {narrow ? <NarrowHead>{()=><h1 data-list-title className="min-w-0 flex-1 truncate text-title-lg">{menu.settings}</h1>}</NarrowHead>
      : <SideSeat><h1 data-list-title className="min-w-0 flex-1 truncate text-title-lg">{menu.settings}</h1></SideSeat>}
    <div data-settings-navigation className="flex min-w-0 flex-col gap-group pb-pane">
      {groups.map((items,index)=><SidebarGroup key={index} data-more-group={index}>
        <SidebarGroupContent><SidebarMenu data-more-card data-settings-card={narrow ? "" : undefined}>{items.map(row)}</SidebarMenu></SidebarGroupContent>
      </SidebarGroup>)}
    </div>
  </SidebarContent>;
}
