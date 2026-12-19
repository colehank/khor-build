import {Children,cloneElement,forwardRef,type ComponentProps,type ReactElement,type ReactNode} from 'react';
import {Slot} from '@radix-ui/react-slot';
import type {GlassProps} from 'glisse';
import {GlassMaterial,GLASS_DECORATION_STYLE} from '@/components/GlassMaterial';
import {useNativeNavigationChrome} from '@/components/NavigationGlass';
import {cn} from '@/lib/utils';

/** Backing for domain surfaces without an SDK equivalent: attachment previews,
 * notifications, held decks and terminal overlays. Never wrap an SDK control.
 * The original DOM owner keeps its events, refs and gestures. Foreground text
 * and native editors stay outside the filtered material's backing layer. */
export const GlassSurface=forwardRef<HTMLDivElement,ComponentProps<'div'>&{
 asChild?:boolean;bare?:boolean;variant?:GlassProps['variant'];
}>(function GlassSurface({children,className,asChild=false,bare=false,variant,...props},ref){
 const native=useNativeNavigationChrome();
 const layer=!bare&&!native?<GlassMaterial data-app-glass-layer data-khor-glisse="surface-material" aria-hidden="true" variant={variant}
  style={GLASS_DECORATION_STYLE}/>:null;
 const classes=cn('relative isolate',native&&!bare&&'glass',className);
 if(asChild){
  const child=Children.only(children) as ReactElement<{children?:ReactNode}>;
  return <Slot {...props} ref={ref} data-khor-glisse={bare||native?undefined:'surface'} className={classes}>
   {cloneElement(child,undefined,<>{layer}{child.props.children}</>)}
  </Slot>;
 }
 return <div {...props} ref={ref} data-khor-glisse={bare||native?undefined:'surface'} className={classes}>{layer}{children}</div>;
});
