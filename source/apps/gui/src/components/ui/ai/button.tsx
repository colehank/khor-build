// AI Elements shares the App's actual Glisse button and its interaction owner.
import type {ComponentProps} from 'react';
import {Button as AppButton} from '@/components/ui/button';
type Variant='default'|'outline'|'secondary'|'ghost'|'destructive'|'link';
type Size='default'|'xs'|'sm'|'lg'|'icon'|'icon-xs'|'icon-sm'|'icon-lg';
type Props=Omit<ComponentProps<typeof AppButton>,'variant'|'size'>&{variant?:Variant;size?:Size};
const sizes={default:'default',xs:'sm',sm:'sm',lg:'lg',icon:'icon','icon-xs':'icon','icon-sm':'icon','icon-lg':'icon'} as const;
export function Button({variant='default',size='default',...props}:Props){
 return <AppButton {...props} variant={variant==='outline'?'default':variant} size={sizes[size]}/>;
}
/** Registry compatibility: actual material and size belong to the component. */
export function buttonVariants({className}:Partial<Props>={}){return className??'';}
