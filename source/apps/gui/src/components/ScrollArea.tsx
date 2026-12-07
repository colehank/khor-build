import {forwardRef, useContext, useImperativeHandle, useLayoutEffect, useRef, type ComponentProps,type CSSProperties} from 'react';
import {ScrollArea as GlisseScrollArea} from 'glisse';
import {ListReadingRegistrationContext} from '@/hooks/use-list-reading';
import {ownGlisseScrollbar} from '@/lib/glisse-scroll';

/** One native reading viewport. SDK edges and its scrollbar observe that
 * viewport; refs, events, virtual rows and scroll memory all address it.
 * Its own band owner supplies measured depth. Unowned nested readers start
 * at zero rather than inheriting a different toolbar's depth. */
export const ScrollArea=forwardRef<HTMLDivElement,ComponentProps<typeof GlisseScrollArea>>(
  function ScrollArea(props,ref){
    const view=useRef<HTMLDivElement>(null);
    const register=useContext(ListReadingRegistrationContext);
    useImperativeHandle(ref,()=>view.current!,[]);
    useLayoutEffect(()=>{
      const element=view.current;
      if(!element)return;
      register?.(element);
      const release=ownGlisseScrollbar(element);
      return ()=>{release();register?.(null);};
    },[register]);
    return <GlisseScrollArea data-glisse-scroll-edges="" data-glisse-backdrop="" {...props} style={{'--band-h':'0px',...props.style} as CSSProperties} ref={view}/>;
  },
);
