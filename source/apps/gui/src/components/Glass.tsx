import { forwardRef, useMemo, type ComponentProps, type ReactElement } from "react";
import { Glass, Button as GlisseButton } from "glisse";
import {Button, type ButtonProps} from '@/components/ui/button';

import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useCoarse } from "@/hooks/use-coarse";
import { cn } from "@/lib/utils";

type Tip = { tip?: string | false; tipSide?: "top" | "bottom" };
function tipped(button: ReactElement, tip: string | false | undefined, label: unknown, side: "top" | "bottom" = "bottom") {
  const words = tip === false ? null : (tip ?? (typeof label === "string" ? label : null));
  if (!words) return button;
  return <Tooltip><TooltipTrigger asChild>{button}</TooltipTrigger><TooltipContent side={side}>{words}</TooltipContent></Tooltip>;
}

type Size = { size?: "head" };
type GlassButtonProps = Omit<ComponentProps<typeof GlisseButton>, "size">;

export const GlassCircle = forwardRef<HTMLButtonElement, GlassButtonProps & Size & Tip>(function GlassCircle(
  { className, type = "button", size, tip, tipSide, children, ...props }, ref,
) {
  const coarse = useCoarse();
  // Glisse measures both widths to animate a changed icon. Keep its wrapper
  // stable when only a callback or other owner state has changed.
  const icon = useMemo(() => <span data-control-icon>{children}</span>, [children]);
  return tipped(<GlisseButton ref={ref} type={type} data-slot="button" data-glass-circle data-khor-glisse=""
    data-size-context={size} size={coarse ? "lg" : "md"} icon={icon}
    className={cn("khor-glisse-control flex-none", className)} {...props} />,
    tip, props["aria-label"], tipSide);
});

/** Complex children keep their actual refs, triggers and native event payloads.
 * One SDK surface owns the material; its children are ordinary group actions.
 * Toolbar custom slots don't create a shared material, so they aren't a group. */
export function GlassCapsule({ className, size, children, ...props }: ComponentProps<"div"> & Size) {
  return <Glass data-khor-glisse="control-group" data-glass-capsule data-size-context={size}
    className={cn("khor-glisse-control inline-flex flex-none items-center rounded-full px-glass-pad",size==='head'?"h-head-ctl":"h-glass-btn",className)} {...props}>{children}</Glass>;
}

export const GlassItem = forwardRef<HTMLButtonElement, ButtonProps & { on?: boolean } & Tip>(
  function GlassItem({ className, type = "button", on, tip, tipSide, children, ...props }, ref) {
    return tipped(<Button ref={ref} type={type} data-glass-item variant="ghost" size="auto"
      data-on={on || undefined} aria-pressed={on}
      className={cn("khor-glass-item flex-none",className)} {...props}>{children}</Button>,tip,props["aria-label"],tipSide);
  },
);
