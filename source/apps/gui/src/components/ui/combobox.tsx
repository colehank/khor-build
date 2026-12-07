import { forwardRef, type ComponentProps } from "react";
import { Combobox as GlisseCombobox } from "glisse";
import { cn } from "@/lib/utils";

export type ComboboxProps = ComponentProps<typeof GlisseCombobox>;
export const Combobox = forwardRef<HTMLInputElement, ComboboxProps>(function Combobox({className,...props},ref) {
  return <GlisseCombobox ref={ref} data-khor-glisse="" data-khor-combobox="" data-khor-field="" data-field-size={props.size} className={cn("khor-glisse-control",className)} {...props}/>;
});

export type {ComboboxItem} from "glisse";
