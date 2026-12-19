import {useState,type CSSProperties,type ReactNode,type Ref} from 'react';
import {Sidebar,SidebarContent,SidebarHeader,SidebarInset,SidebarProvider} from 'glisse';
import {GlassMaterial,GLASS_DECORATION_STYLE} from '@/components/GlassMaterial';
import {useNativeNavigationChrome} from '@/components/NavigationGlass';
import type {PaneWidth} from '@/hooks/use-list-width';
import {gui} from '@/gen/catalog';
import {band} from '@/lib/scroll-edge';
import {SidebarHeadExtensionContext} from './SidebarHeadExtension';
const sidebarMaterialStyle:CSSProperties={...GLASS_DECORATION_STYLE,backgroundImage:'none',boxShadow:'none'};

/** The persisted seam remains the only width/open state. The SDK owns the
 * sidebar's floating panel, offcanvas motion and content reservation. */
export function AppSidebar({pane,hidden=false,header,listRef,list,children}:{
  pane:PaneWidth;hidden?:boolean;header:ReactNode;listRef:Ref<HTMLDivElement>;
  list?:ReactNode;children:ReactNode;
}){
  const native=useNativeNavigationChrome();
  const [headExtension,setHeadExtension]=useState<HTMLDivElement|null>(null);
  const open=!pane.collapsed&&!hidden;
  return <SidebarHeadExtensionContext.Provider value={headExtension}><SidebarProvider data-app-sidebar-layout data-khor-glisse="sidebar-layout"
    open={open} onOpenChange={pane.show} shortcut={false} breakpoint={0}
    style={{height:'100%',minHeight:0,'--lg-sidebar-width':`${pane.width}px`,'--lg-sidebar-inset':'var(--gap-in)','--lg-sidebar-glass':'var(--glass-control-medium-fill)'} as CSSProperties}>
    <Sidebar data-app-sidebar data-side data-side-block data-search-glass data-khor-glisse="app-sidebar" aria-label={gui.nav}
      data-app-sidebar-material-host={!native||undefined}
      inert={!open} aria-hidden={!open||undefined}
      data-glisse-refraction={!open||native?'off':undefined}
      // Sequoia's native window already owns this material. Keep the SDK
      // layout/controller mounted while preserving that capability path.
      style={{'--list-w':`${pane.width}px`,...(native?{backdropFilter:'none',WebkitBackdropFilter:'none','--lg-sidebar-glass':'transparent'}:{backgroundColor:'transparent',backgroundImage:'none',backdropFilter:'none',WebkitBackdropFilter:'none',isolation:'isolate'})} as CSSProperties & Record<`--${string}`,string>}>
      {/* Like the GUI composer, frost lives behind the content rather than
          on its ancestor. An ancestor backdrop root cuts off child glass. */}
      {!native&&<GlassMaterial data-app-sidebar-material data-khor-glisse="sidebar-material" aria-hidden="true"
        style={sidebarMaterialStyle}/>}
      <SidebarHeader ref={band} data-band data-wide-band data-app-sidebar-header style={{padding:0,gap:0}}>{header}<div ref={setHeadExtension} data-app-sidebar-extension className="contents"/></SidebarHeader>
      {/* Clip only the reading layer. Header controls and their menus retain
          their own overflow; the host rim stays above both layers. */}
      <SidebarContent ref={listRef} data-side-list-seat style={{padding:0,gap:0,overflow:'hidden',borderRadius:'inherit',flexDirection:'row'}}>{list}</SidebarContent>
    </Sidebar>
    <SidebarInset data-main data-glisse-backdrop className="min-h-0 bg-background"
      style={{paddingBlock:'var(--gap-in)'}}>{children}</SidebarInset>
  </SidebarProvider></SidebarHeadExtensionContext.Provider>;
}
