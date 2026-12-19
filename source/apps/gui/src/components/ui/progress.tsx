import { forwardRef, type ComponentProps } from "react";
import { Progress as GlisseProgress } from "glisse";
import { cn } from "@/lib/utils";

export type ProgressProps = ComponentProps<typeof GlisseProgress>;
export const Progress = forwardRef<HTMLDivElement, ProgressProps>(function Progress({className,...props},ref) {
  return <GlisseProgress ref={ref} data-khor-glisse="" className={cn("khor-glisse-control",className)} {...props}/>;
});
