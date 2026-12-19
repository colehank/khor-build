import { Switch as GlisseSwitch } from "glisse";

import { feel } from "@/lib/haptics";
import { cn } from "@/lib/utils";

export function Switch({ on, label, onToggle, disabled = false, mark, className }: {
  on: boolean;
  label: string;
  onToggle: () => void;
  disabled?: boolean;
  mark?: Record<string, string | boolean | undefined>;
  className?: string;
}) {
  return <span data-switch-control className="inline-flex h-(--switch-seat-h) w-switch-w flex-none items-center justify-center"><GlisseSwitch checked={on} aria-label={label} data-on={on}
    data-khor-glisse="" disabled={disabled} {...mark}
    onCheckedChange={() => { feel("selection"); onToggle(); }}
    className={cn("khor-glisse-control flex-none", className)} /></span>;
}
