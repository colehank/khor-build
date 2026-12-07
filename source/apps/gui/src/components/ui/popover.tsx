// shadcn/ui popover (new-york) over Radix. Departures from stock:
// imports name the individual `@radix-ui/react-*` package (what the rest
// of this app already depends on); it wears the one floating language
// (docs/design-system guidelines/20-states 浮层: `popover` + the `float`
// shadow + `radius-lg`, a hairline around it) instead of stock's
// `rounded-md shadow-md`; motion rides our tokens; and the parts this app
// has no use for yet (a close button) are left out rather than vendored
// unused.
//
// **Non-modal, and that is Radix's default rather than a choice made
// here**: nothing behind it is inert, focus is not trapped, a press
// outside or Esc closes it, and focus goes back to the trigger that
// opened it. It holds facts to read, not a form — a trap would be the
// wrong promise.
import * as React from "react";
import {Glass} from "glisse";
import {useOverlayPortalContainer} from "./overlay-portal";
import * as PopoverPrimitive from "@radix-ui/react-popover";

import { cn } from "@/lib/utils";

function Popover({ ...props }: React.ComponentProps<typeof PopoverPrimitive.Root>) {
  return <PopoverPrimitive.Root data-slot="popover" {...props} />;
}

function PopoverTrigger({ ...props }: React.ComponentProps<typeof PopoverPrimitive.Trigger>) {
  return <PopoverPrimitive.Trigger data-slot="popover-trigger" {...props} />;
}

const PopoverAnchor = PopoverPrimitive.Anchor;

function PopoverContent({
  className,
  align = "center",
  sideOffset = 6,
  children,
  ...props
}: React.ComponentProps<typeof PopoverPrimitive.Content>) {
  const container = useOverlayPortalContainer();
  // Glisse has no Popover API. Keep the nonmodal anchor/focus semantics,
  // with the SDK material and no second hand-built blur layer.
  return <PopoverPrimitive.Portal container={container}>
    <PopoverPrimitive.Content asChild data-slot="popover-content" align={align} sideOffset={sideOffset} {...props}>
      <Glass data-khor-glisse data-glisse-component="popover-compat" data-glisse-exception="nonmodal-popover"
        className={cn("z-50 w-max max-w-64 rounded-lg px-row py-in outline-none", className)}>{children}</Glass>
    </PopoverPrimitive.Content>
  </PopoverPrimitive.Portal>;

}


export { Popover, PopoverAnchor, PopoverTrigger, PopoverContent };
