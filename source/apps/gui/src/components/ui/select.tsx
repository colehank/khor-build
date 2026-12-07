import { forwardRef, type ComponentProps, type ComponentRef } from "react";
import { Select as GlisseSelect } from "glisse";
import { cn } from "@/lib/utils";

export type SelectProps = ComponentProps<typeof GlisseSelect>;
export const Select = forwardRef<ComponentRef<typeof GlisseSelect>, SelectProps>(function Select({className,...props},ref) {
  return <GlisseSelect ref={ref} data-khor-glisse="" data-khor-field="" data-field-size={props.size} className={cn("khor-glisse-control",className)} {...props}/>;
});

export type {SelectItem} from "glisse";
