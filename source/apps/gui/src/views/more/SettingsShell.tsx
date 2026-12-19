import {useCallback,useLayoutEffect,useMemo,useRef,useState,type ReactNode,type RefObject} from 'react';
import {SettingsChrome,type SettingsLeave} from './settings-chrome';
import {MoreNavigation} from './MoreNavigation';
import {SettingsToolbar} from './MorePage';
import {SideSeat} from '@/components/SideHead';
import type {MorePage} from '@/lib/more-navigation';
import {menu} from '@/gen/catalog';
import {WINDOW_DRAG} from '@/components/shell';
import {useNarrow} from '@/hooks/use-narrow';
import {band} from '@/lib/scroll-edge';

/** The main app Sidebar owns categories. This shell owns nested back and
 * unsaved edits before a category change or an external App navigation. */
export function SettingsShell({page,onPage,onExit,onNavigationChange,backRef,navigateRef,requestRef,caption,children}: {
  page:MorePage;onPage:(page:MorePage)=>void;onExit:()=>void;
  onNavigationChange:(open:boolean)=>void;
  backRef:RefObject<(()=>void)|null>;caption?:ReactNode;children:ReactNode;
  navigateRef:RefObject<((page:MorePage)=>void)|null>;
  requestRef:RefObject<SettingsLeave|null>;
}) {
  const [seat,setSeat]=useState<HTMLDivElement|null>(null);
  const [headerVisible,setHeaderVisible]=useState(true);
  const narrow=useNarrow(),[categories,setCategories]=useState(true);
  useLayoutEffect(()=>onNavigationChange(narrow&&categories),[narrow,categories,onNavigationChange]);
  const guard=useRef<SettingsLeave|undefined>(undefined),exitOwner=useRef(onExit);
  exitOwner.current=onExit;
  const request=useCallback((proceed:()=>void)=>guard.current ? guard.current(proceed) : proceed(),[]);
  useLayoutEffect(()=>{
    requestRef.current=request;
    return()=>{if(requestRef.current===request)requestRef.current=null;};
  },[requestRef,request]);
  const exit=useCallback(()=>request(()=>{if(narrow)setCategories(true);else exitOwner.current();}),[request,narrow]);
  const register=useCallback((back:()=>void,beforeLeave?:SettingsLeave,showHeader=true)=>{
    setHeaderVisible(showHeader);
    backRef.current=back;guard.current=beforeLeave;
    return ()=>{
      if(backRef.current===back)backRef.current=exit;
      if(guard.current===beforeLeave)guard.current=undefined;
    };
  },[backRef,exit]);
  useLayoutEffect(()=>{
    if(narrow&&categories)backRef.current=()=>exitOwner.current();
    else if(!backRef.current)backRef.current=exit;
    const escape=(event:KeyboardEvent)=>{
      if(event.key!=='Escape'||event.defaultPrevented||event.isComposing||event.metaKey||event.ctrlKey||event.altKey||event.shiftKey)return;
      if([...document.querySelectorAll('dialog[open],[role="menu"],[role="listbox"]')].some(node=>node.getClientRects().length&&!node.closest('[inert],[aria-hidden="true"]')))return;
      event.preventDefault();event.stopImmediatePropagation();backRef.current?.();
    };
    // Fields and menus handle Escape first; the shell owns the remaining back.
    window.addEventListener('keydown',escape);
    return ()=>{window.removeEventListener('keydown',escape);backRef.current=null;};
  },[backRef,exit,narrow,categories]);
  const chrome=useMemo(()=>({seat,exit,register}),[seat,exit,register]);
  useLayoutEffect(()=>{navigateRef.current=next=>{if(next!==page||narrow&&categories)request(()=>{onPage(next);setCategories(false);});};return()=>{navigateRef.current=null;};},[navigateRef,page,onPage,request,narrow,categories]);
  return <SettingsChrome.Provider value={chrome}>
    <section data-settings-shell aria-label={menu.settings} className="flex h-full min-h-0 min-w-0 flex-col bg-background">
      {narrow&&categories?<>
        <SideSeat><h1 data-settings-categories-head data-list-title className="min-w-0 flex-1 truncate text-title-lg">{menu.settings}</h1></SideSeat>
        <MoreNavigation page={page} narrow onPage={next=>{onPage(next);setCategories(false);}}/>
      </>:<>
      <header ref={band} data-band data-band-reach={narrow||undefined} data-settings-window-head {...WINDOW_DRAG} style={{display:headerVisible||caption?undefined:'none'}} className="mx-auto flex w-full max-w-[calc(var(--measure)+2*var(--page-inset))] flex-none flex-col px-(--page-inset)">
        <div className="flex min-h-pane-head min-w-0 items-center">
          <div ref={setSeat} data-settings-head-seat className="min-w-0 flex-1 self-stretch empty:hidden"/>
          <div data-settings-head-fallback className="min-w-0 flex-1 self-stretch"><SettingsToolbar title={menu.settings} onBack={narrow?exit:undefined}/></div>
          {caption&&<span role="status" className="max-w-measure truncate ps-in text-caption text-tertiary">{caption}</span>}
        </div>
      </header>
      <div data-settings-pane className="min-h-0 min-w-0 flex-1">{children}</div>
      </>}
    </section>
  </SettingsChrome.Provider>;
}
