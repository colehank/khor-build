import {readPerformance} from '@/lib/read-performance';
import {useLayoutEffect,type ReactNode} from "react";
import { RadioGroup, SegmentedControl as GlisseSegmentedControl } from "glisse";

import { useCoarse } from "@/hooks/use-coarse";
import { feel } from "@/lib/haptics";
import { cn } from "@/lib/utils";

export const SEGMENTS_MAX = 4;
export type Segment<K extends string = string> = {
  key: K;
  label: ReactNode;
  icon?: ReactNode;
  disabled?: boolean;
  title?: string;
  mark?: Record<string, string | boolean | undefined>;
};

export function SegmentedControl<K extends string>({ label, value, options, onChange, mark, className, appearance = "standard" }: {
  label: string;
  value: K | null;
  options: Segment<K>[];
  onChange: (key: K) => void;
  mark?: Record<string, string | boolean | undefined>;
  className?: string;
  appearance?: "standard" | "glass";
}) {
  const coarse = useCoarse();
  useLayoutEffect(()=>{readPerformance('selection.commit')},[value]);
  const icons=options.length>0&&options.every(option=>option.icon!=null);
  const items = options.map(option => ({ value: option.key, disabled: option.disabled,
    label: <span data-segment={option.key} data-on={option.key === value} title={option.title}
      {...(!icons?option.mark:undefined)} ref={icons?node=>{
        // SDK lens copies are presentation only. Put icon-switch anchors on
        // the real controller so callers never target a duplicate label.
        const control=node?.closest('.lg-tab')??node?.closest('.lg-radio')?.querySelector('input');
        if(!control)return;
        for(const key of (control.getAttribute('data-segment-marks')??'').split(' ').filter(Boolean))control.removeAttribute(key);
        const marks=Object.entries(option.mark??{}).filter(([,v])=>v!==undefined);
        for(const [key,v]of marks)control.setAttribute(key,String(v));
        control.setAttribute('data-segment-marks',marks.map(([key])=>key).join(' '));
        const title=option.title??(typeof option.label==='string'?option.label:undefined);
        if(title)control.setAttribute('title',title);else control.removeAttribute('title');
      }:undefined}>{option.icon&&<span data-segment-icon aria-hidden>{option.icon}</span>}<span className={icons?'sr-only':undefined}>{option.label}</span></span> }));
  const props = {
    "aria-label": label, "data-segmented": "", "data-khor-glisse": "", "data-appearance": appearance,
    "data-icon-segments":icons||undefined,
    ...mark, value, items,
    onValueChange: (next: string) => { if (next !== value) { feel("selection"); onChange(next as K); } },
    className: cn("khor-glisse-control max-w-full min-w-0", className),
  };
  // The SDK segmented lens has no disabled-item API. Its native RadioGroup
  // preserves this contract and keyboard/form behavior for those groups.
  return options.some(option => option.disabled)
    ? <RadioGroup {...props} orientation="horizontal" />
    : <GlisseSegmentedControl {...props} size={coarse ? "lg" : "md"} />;
}
