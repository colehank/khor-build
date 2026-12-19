/** The session content deck's visual slots, without navigation state. */
import {forwardRef,type ComponentProps} from 'react';
import {NavigationGlass} from '@/components/NavigationGlass';
import {cn} from '@/lib/utils';
import './deck-layout.css';

export function ContentDeck({className,safeArea=true,...props}:ComponentProps<'div'>&{safeArea?:boolean}){
 return <div data-content-deck data-deck-safe={safeArea||undefined} className={cn('deck-row',className)} {...props}/>;
}
/** Shared geometry; domain controllers still own slots, refs and gestures. */
export const PillRow=forwardRef<HTMLDivElement,ComponentProps<'div'>>(function PillRow({className,...props},ref){
 return <div ref={ref} className={cn('deck-pill-row',className)} {...props}/>;
});
export function ContentPill({className,...props}:ComponentProps<'div'>&{bare?:boolean}){
 return <NavigationGlass className={cn('deck-pill-row mobile-content-pill',className)} {...props}/>;
}
/** A tab face is centered in a full pill seat, including room for its halo. */
export function PillFace({className,...props}:ComponentProps<'span'>){
 return <span data-pill-face className={cn('grid size-glass-item-h flex-none place-items-center',className)} {...props}/>;
}
