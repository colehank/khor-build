import { forwardRef, type ComponentProps } from "react";
import { Stepper as GlisseStepper } from "glisse";
import { cn } from "@/lib/utils";

export type StepperProps = ComponentProps<typeof GlisseStepper>;
export const Stepper = forwardRef<HTMLDivElement, StepperProps>(function Stepper({className,...props},ref) {
  return <GlisseStepper ref={ref} data-khor-glisse="" className={cn("khor-glisse-control",className)} {...props}/>;
});
