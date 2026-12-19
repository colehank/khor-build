import * as React from 'react';
import {Menu,type MenuProps} from 'glisse';
import {cn} from '@/lib/utils';
import {assignRef,useMenuPlacement} from './menu-placement';
import {retireSdkMenu,useMenuDismiss,useMenuOwner,useMenuReleaseGuard} from './menu-owner';

/** Standard action trigger, backed by the same SDK Menu as ActionMenu. */
export const AppMenu = React.forwardRef<HTMLDivElement, MenuProps>(function AppMenu({className,...props}, ref) {
  const root=React.useRef<HTMLDivElement|null>(null),reopening=React.useRef(false),[source,setSource]=React.useState<HTMLElement|null>(null),[active,setActive]=React.useState(false),[retired,setRetired]=React.useState(false);
  const trigger=React.useMemo(()=>({current:source}),[source]);
  const cardRef=React.useRef<HTMLElement|null>(null);
  const {placement,refresh}=useMenuPlacement(trigger,active&&!retired,props.align,undefined,cardRef);
  useMenuDismiss(active&&!retired,trigger,cardRef,()=>cardRef.current?.dispatchEvent(new KeyboardEvent('keydown',{key:'Tab'})));
  useMenuReleaseGuard(cardRef,active&&!retired);
  const claim=useMenuOwner(active&&!retired,root,()=>{setRetired(true);retireSdkMenu(root.current?.querySelector<HTMLElement>(':scope > .lg-menu-card')??null);});
  React.useLayoutEffect(()=>{if(!active)setRetired(false);},[active]);
  React.useEffect(()=>{
    if(!root.current)return;
    const sync=()=>{
      // SDK material/context updates can replace the trigger DOM node.
      const button=root.current?.querySelector<HTMLElement>(':scope > button')??null;setSource(old=>old===button?old:button);
      const card=root.current?.querySelector<HTMLElement>(':scope > .lg-menu-card');
      const fresh=card!==cardRef.current;cardRef.current=card??null;if(card&&fresh)refresh();
      const showing=card?.dataset.phase==='open'||button?.getAttribute('aria-expanded')==='true';
      // Reopening an exit reuses the SDK's mounted card. Its mount-only focus
      // setup won't run again, so return focus to that same live menu.
      if(reopening.current&&card?.dataset.phase==='open'){reopening.current=false;card.querySelector<HTMLElement>('.lg-menu-item:not(:disabled)')?.focus({preventScroll:true});}
      setActive(old=>old===showing?old:showing);
    };
    const watch=new MutationObserver(sync);watch.observe(root.current!,{subtree:true,childList:true,attributes:true,attributeFilter:['aria-expanded','data-phase']});sync();return()=>watch.disconnect();
  },[source,refresh]);
  const bind=React.useCallback((node:HTMLDivElement|null)=>{root.current=node;setSource(node?.querySelector<HTMLElement>(':scope > button')??null);assignRef(ref,node);},[ref]);
  return <Menu {...props} ref={bind} data-slot="app-menu" data-khor-glisse data-glisse-component="menu"
    data-menu-retired={retired||undefined}
    data-menu-expansion-scope={placement.scope}
    data-menu-side={placement.side}
    align={placement.align==='center'?'end':placement.align} style={{...placement.style,...props.style}}
    onClickCapture={event=>{props.onClickCapture?.(event);const button=root.current?.querySelector<HTMLElement>(':scope > button');if(!event.defaultPrevented&&button?.contains(event.target as Node)){if(button.getAttribute('aria-expanded')!=='true'){const card=root.current?.querySelector<HTMLElement>(':scope > .lg-menu-card');reopening.current=card?.dataset.phase==='leaving';card?.removeAttribute('data-menu-superseded');setRetired(false);claim();}if(button===source)refresh();else setSource(button);}}}
    className={cn('khor-glisse-menu',className)}/>;
});
