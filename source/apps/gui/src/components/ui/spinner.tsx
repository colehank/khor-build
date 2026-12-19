import { forwardRef, type ComponentProps } from "react";
import { Spinner as GlisseSpinner } from "glisse";
import { cn } from "@/lib/utils";

export type SpinnerProps = ComponentProps<typeof GlisseSpinner>;
export const Spinner = forwardRef<HTMLSpanElement, SpinnerProps>(function Spinner({className,...props},ref) {
  return <GlisseSpinner ref={ref} data-khor-glisse="" className={cn("khor-glisse-control",className)} {...props}/>;
});
