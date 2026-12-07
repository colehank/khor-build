import type { ReactNode } from "react";
import { Slider as GlisseSlider } from "glisse";

export function Slider({ label, min, max, step = 1, value, ticks, onChange, small, large, mark }: {
  label: string;
  min: number;
  max: number;
  step?: number;
  value: number;
  /** Retained as metadata; the SDK draws the track and thumb. */
  ticks: number;
  onChange: (value: number) => void;
  small: ReactNode;
  large: ReactNode;
  mark?: Record<string, string>;
}) {
  return <div data-slider data-slider-ticks={ticks} {...mark} className="flex min-w-0 flex-1 items-center gap-row">
    <span aria-hidden="true" className="flex w-6 flex-none justify-center">{small}</span>
    <GlisseSlider data-khor-glisse="" aria-label={label} min={min} max={max} step={step}
      value={value} onValueChange={onChange} className="khor-glisse-control min-w-0 flex-1" />
    <span aria-hidden="true" className="flex w-6 flex-none justify-center">{large}</span>
  </div>;
}
