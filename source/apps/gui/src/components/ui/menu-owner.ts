import {useCallback,useLayoutEffect,useRef,type RefObject} from 'react';

// Ownership only: the existing SDK/Radix controllers still close, animate and
// manage their own rows. A replacement retires the old surface immediately so
// its exit spring cannot cover the newly opened menu.
const owners=new WeakMap<Document,{source:HTMLElement;replace:()=>void}>();
export function anotherMenuOwns(source:HTMLElement|null){
 if(!source)return false;
 const owner=owners.get(source.ownerDocument);return !!owner&&owner.source!==source&&!owner.source.contains(source);
}
export function useMenuOwner(open:boolean,source:RefObject<HTMLElement|null>,replace:()=>void){
 const latest=useRef(replace),release=useRef<(()=>void)|null>(null);latest.current=replace;
 const claim=useCallback(()=>{
  const node=source.current;if(!node)return;
  if(owners.get(node.ownerDocument)?.source===node)return;
  release.current?.();
  const entry={source:node,replace:()=>latest.current()},document=node.ownerDocument,previous=owners.get(document);
  owners.set(document,entry);
  release.current=()=>{if(owners.get(document)===entry)owners.delete(document);};
  if(previous&&previous.source!==node)previous.replace();
 },[source]);
 useLayoutEffect(()=>{if(open)claim();return()=>{release.current?.();release.current=null;};},[open,claim]);
 return claim;
}

/** The pinned SDK Menu has no public close prop. Its existing Tab key path
 * dismisses without restoring old focus; springs and cleanup remain its own. */
export function retireSdkMenu(card:HTMLElement|null){
 if(!card)return;
 card.setAttribute('data-menu-superseded','');
 card.dispatchEvent(new KeyboardEvent('keydown',{key:'Tab'}));
}
