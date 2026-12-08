import { forwardRef, type ComponentProps } from "react";
import { RadioGroup as GlisseRadioGroup } from "glisse";
import { cn } from "@/lib/utils";

export type RadioGroupProps = ComponentProps<typeof GlisseRadioGroup>;
export const RadioGroup = forwardRef<HTMLDivElement, RadioGroupProps>(function RadioGroup({className,...props},ref) {
  return <GlisseRadioGroup ref={ref} data-khor-glisse="" className={cn("khor-glisse-control",className)} {...props}/>;
});

export type {RadioGroupItem} from "glisse";
