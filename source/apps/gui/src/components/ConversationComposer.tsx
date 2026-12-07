import {useLayoutEffect,useState,type ReactNode,type RefObject} from 'react';
import {BarSeat} from '@/components/SessionBar';
import {ConversationGlassContext} from '@/components/ConversationGlass';
import '@/styles/session-layout.css';
import '@/styles/conversation-glass.css';

/** A single floating input surface. Its measured room remains in the
 * transcript, so the last answer clears the glass without moving the viewport. */
export function ConversationComposer({children,readingViewport}:{children:ReactNode;readingViewport:RefObject<HTMLDivElement|null>}){
 const [element,seat]=useState<HTMLDivElement|null>(null);
 useLayoutEffect(()=>{
  if(!element)return;
  const screen=element.closest<HTMLElement>('[data-session-screen]')??element.closest<HTMLElement>('[data-chat-surface]');
  if(!screen)return;
  const footer=element.closest<HTMLElement>('[data-session-composer]')??element;
  const measure=()=>{
   // The reading viewport can exclude a turn rail or a neighboring panel.
   // A portalled composer must share that viewport, not the whole deck width.
   const viewport=readingViewport.current;
   if(viewport?.getClientRects().length){
    const view=viewport.getBoundingClientRect(),frame=element.getBoundingClientRect();
    const left=view.left+viewport.clientLeft,right=left+viewport.clientWidth;
    const insets={paddingLeft:`${Math.max(0,left-frame.left)}px`,paddingRight:`${Math.max(0,frame.right-right)}px`};
    for(const key of ['paddingLeft','paddingRight'] as const)if(element.style[key]!==insets[key])element.style[key]=insets[key];
   }
   const height=footer.querySelector('[data-chat-box]')?footer.getBoundingClientRect().height:0;
   const value=`${height}px`;if(screen.style.getPropertyValue('--chat-composer-room')!==value)screen.style.setProperty('--chat-composer-room',value);
  };
  measure();const observer=new ResizeObserver(measure);observer.observe(footer);
  if(readingViewport.current)observer.observe(readingViewport.current);
  const content=new MutationObserver(measure);content.observe(footer,{childList:true,subtree:true});
  return()=>{observer.disconnect();content.disconnect();screen.style.removeProperty('--chat-composer-room')};
 },[element,readingViewport]);
 return <BarSeat at="above"><ConversationGlassContext.Provider value={true}><div ref={seat} data-conversation-composer>{children}</div></ConversationGlassContext.Provider></BarSeat>;
}
