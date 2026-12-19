import { forwardRef, type ComponentProps, type ComponentRef } from "react";
import { Checkbox as GlisseCheckbox } from "glisse";
import { cn } from "@/lib/utils";

export type CheckboxProps = ComponentProps<typeof GlisseCheckbox>;
export const Checkbox = forwardRef<ComponentRef<typeof GlisseCheckbox>, CheckboxProps>(function Checkbox({className,...props},ref) {
  return <GlisseCheckbox ref={ref} data-khor-glisse="" className={cn("khor-glisse-control",className)} {...props}/>;
});
