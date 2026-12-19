import {forwardRef,type ComponentProps} from 'react';
import {cn} from '@/lib/utils';

/** Content pages use the app's ground; their navigation owns the glass. */
export const ContentSheetSurface=forwardRef<HTMLDivElement,ComponentProps<'div'>>(function ContentSheetSurface({className,...props},ref){
 return <div ref={ref} data-content-sheet-surface className={cn('content-sheet-surface',className)} {...props}/>;
});
