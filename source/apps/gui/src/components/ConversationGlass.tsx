import {createContext, forwardRef, useContext, type ComponentProps} from 'react';
import {Button as GlassButton, type GlassProps} from 'glisse';
import {GlassMaterial} from '@/components/GlassMaterial';
import {Tooltip, TooltipContent, TooltipTrigger} from '@/components/ui/tooltip';
import {cn} from '@/lib/utils';
import {useCoarse} from '@/hooks/use-coarse';

/** Only the floating conversation uses this material. Notes and terminal
 * controls retain their own layout and interaction owners. */
export const ConversationGlassContext = createContext(false);
export const useConversationGlass = () => useContext(ConversationGlassContext);
/** Keep text and the native editor out of the filtered material's backing
 * layer. The decoration alone receives blur/refraction; the existing root
 * still owns layout, measurement, focus and gestures. */
export const ConversationGlass = forwardRef<HTMLDivElement,GlassProps>(function ConversationGlass(
  {children,className,variant,interactive,tint,...props},ref,
){
  return <div {...props} ref={ref} className={cn('conversation-glass',className)}>
    <GlassMaterial data-session-glass-material data-session-glass-decoration aria-hidden="true" variant={variant} interactive={interactive} tint={tint}/>
    {children}
  </div>;
});

type CircleProps=ComponentProps<'button'>&{tip?:string|false;tipSide?:'top'|'bottom';size?:'head'};
/** The same material on round conversation controls, with the existing
 * Khor geometry and tooltip. Other pages keep their own glass controls. */
export const ConversationGlassCircle=forwardRef<HTMLButtonElement,CircleProps>(function ConversationGlassCircle(
  {children,className,tip,tipSide='bottom',size,...props},ref,
){
  const coarse=useCoarse();
  const words=tip===false?null:tip??props['aria-label'];
  const button=<GlassButton {...props} ref={ref} icon={<span data-control-icon>{children}</span>} size={size==='head'||coarse?'lg':'md'} data-size-context={size} data-slot="button" data-khor-glisse data-glass-circle data-session-glass data-session-glass-material
    className={cn('flex-none',className)}/>;
  return words?<Tooltip><TooltipTrigger asChild>{button}</TooltipTrigger><TooltipContent side={tipSide}>{words}</TooltipContent></Tooltip>:button;
});
