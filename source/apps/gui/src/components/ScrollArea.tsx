import {forwardRef, useCallback, useContext, useImperativeHandle, useLayoutEffect, useRef, type ComponentProps,type CSSProperties} from 'react';
import {ScrollArea as GlisseScrollArea} from 'glisse';
import {ListReadingRegistrationContext} from '@/hooks/use-list-reading';
import {ownGlisseScrollbar} from '@/lib/glisse-scroll';

/** One native reading viewport. SDK edges and its scrollbar observe that
 * viewport; refs, events, virtual rows and scroll memory all address it.
 * Its own band owner supplies measured depth. Unowned nested readers start
 * at zero rather than inheriting a different toolbar's depth. */
type ScrollAreaProps=ComponentProps<typeof GlisseScrollArea>&{
  /** Layout/spacing of the native reading viewport; SDK className/style size
   * the outer edge owner. Refs and events continue to address this viewport. */
  viewportClassName?:string;
};
export const ScrollArea=forwardRef<HTMLDivElement,ScrollAreaProps>(
  function ScrollArea({viewportClassName,...props},ref){
    const view=useRef<HTMLDivElement>(null);
    const capture=useCallback((node:HTMLDivElement|null)=>{
      view.current=node;
      // Glisse 1.0.2 exposes the viewport by ref, but its className prop is
      // the outer area. Keep this compatibility mapping in one boundary.
      if(node)node.className=['lg-scroll-view',viewportClassName].filter(Boolean).join(' ');
    },[viewportClassName]);
    const register=useContext(ListReadingRegistrationContext);
    useImperativeHandle(ref,()=>view.current!,[]);
    useLayoutEffect(()=>{
      const element=view.current;
      if(!element)return;
      register?.(element);
      const release=ownGlisseScrollbar(element);
      return ()=>{release();register?.(null);};
    },[register]);
    return <GlisseScrollArea data-glisse-scroll-edges="" data-glisse-backdrop="" {...props} style={{'--band-h':'0rem',...props.style} as CSSProperties} ref={capture}/>;
  },
);
