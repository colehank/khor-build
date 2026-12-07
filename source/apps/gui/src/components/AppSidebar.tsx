import type {CSSProperties,ReactNode,Ref} from 'react';
import {Sidebar,SidebarContent,SidebarHeader,SidebarInset,SidebarProvider} from 'glisse';
import {useNativeNavigationChrome} from '@/components/NavigationGlass';
import type {PaneWidth} from '@/hooks/use-list-width';
import {gui} from '@/gen/catalog';
import {band} from '@/lib/scroll-edge';

/** The persisted seam remains the only width/open state. The SDK owns the
 * sidebar's floating panel, offcanvas motion and content reservation. */
export function AppSidebar({pane,hidden=false,header,listRef,list,children}:{
  pane:PaneWidth;hidden?:boolean;header:ReactNode;listRef:Ref<HTMLDivElement>;
  list?:ReactNode;children:ReactNode;
}){
  const native=useNativeNavigationChrome();
  const open=!pane.collapsed&&!hidden;
  return <SidebarProvider data-app-sidebar-layout data-khor-glisse="sidebar-layout"
    open={open} onOpenChange={pane.show} shortcut={false} breakpoint={0}
    style={{height:'100%',minHeight:0,'--lg-sidebar-width':`${pane.width}px`,'--lg-sidebar-glass':'var(--glass-control-medium-fill)'} as CSSProperties}>
    <Sidebar data-app-sidebar data-side data-side-block data-search-glass data-khor-glisse="app-sidebar" aria-label={gui.nav}
      inert={!open} aria-hidden={!open||undefined}
      data-glisse-refraction={!open||native?'off':undefined}
      // Sequoia's native window already owns this material. Keep the SDK
      // layout/controller mounted while preserving that capability path.
      style={{'--list-w':`${pane.width}px`,...(native?{backdropFilter:'none',WebkitBackdropFilter:'none','--lg-sidebar-glass':'transparent'}:{})} as CSSProperties}>
      <SidebarHeader ref={band} data-band data-wide-band data-app-sidebar-header style={{padding:0,gap:0}}>{header}</SidebarHeader>
      <SidebarContent ref={listRef} data-side-list-seat style={{padding:0,gap:0,overflow:'visible',flexDirection:'row'}}>{list}</SidebarContent>
    </Sidebar>
    <SidebarInset data-main data-glisse-backdrop className="min-h-0 bg-background"
      style={{paddingBlock:'var(--gap-in)'}}>{children}</SidebarInset>
  </SidebarProvider>;
}
