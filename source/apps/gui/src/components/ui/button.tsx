import * as React from "react";
import { Slot } from "@radix-ui/react-slot";
import { Button as GlisseButton, Spinner } from "glisse";
import { cva, type VariantProps } from "class-variance-authority";

import { cn } from "@/lib/utils";
import { useCoarse } from "@/hooks/use-coarse";

// Content actions and controls inside shared glass stay quiet. Only explicit
// floating glass and prominent actions acquire an SDK surface of their own.
const buttonVariants = cva("khor-button inline-flex items-center justify-center gap-xxs whitespace-nowrap rounded-full text-body font-body focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring disabled:pointer-events-none [&_svg]:pointer-events-none [&_svg]:shrink-0", {
  variants: {
    variant: {
      default: "bg-fill text-foreground hover:bg-fill-strong",
      primary: "bg-primary text-primary-foreground hover:bg-primary/90",
      secondary: "bg-secondary text-secondary-foreground hover:bg-fill-strong",
      ghost: "text-muted-foreground hover:bg-fill hover:text-foreground",
      destructive: "bg-destructive text-destructive-foreground hover:bg-destructive/90",
      link: "text-primary underline-offset-4 hover:underline",
      glass: "text-foreground", filled: "bg-primary text-primary-foreground hover:bg-primary/90",
    },
    size: { default: "h-ctl-md px-row", sm: "h-ctl-sm px-in text-callout", md: "h-ctl-md px-row", lg: "h-ctl-lg px-base", icon: "h-ctl-md w-ctl-md", auto: "h-auto" },
  },
  defaultVariants: { variant: "default", size: "default" },
});

export type ButtonProps = React.ComponentProps<"button"> & VariantProps<typeof buttonVariants> & {
  asChild?: boolean;
  compactTouch?: boolean;
  icon?: React.ReactNode;
  loading?: boolean;
  tint?: string;
};

const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(function Button({
  className, variant = "default", size = "default", asChild = false,
  compactTouch = false, icon, loading, tint, children, type = "button", style, ...props
}, ref) {
  const coarse = useCoarse();
  const busy=loading ?? (props["aria-busy"] === true || props["aria-busy"] === "true");
  const iconOnly=size === "icon" || (icon != null && children == null);
  const glyph=icon ?? (iconOnly ? children : undefined);
  const content=iconOnly ? undefined : children;
  const compact=compactTouch ? variant === "primary" ? "brand" : "neutral" : undefined;
  const ownGlass=!asChild && (variant === "glass" || variant === "primary" || variant === "filled" || variant === "destructive");
  if(!ownGlass){
    const Component=asChild ? Slot : "button";
    return <Component ref={ref} type={asChild?undefined:type} data-slot="button" data-khor-action="" data-control-size={size} data-icon-only={iconOnly||undefined}
      data-compact-primary={compact} aria-busy={busy||undefined} {...props}
      disabled={props.disabled||busy} style={tint?{...style,color:tint}:style}
      className={cn(buttonVariants({variant,size}),iconOnly&&["px-0",coarse&&"min-w-touch min-h-touch",size==="lg"?"w-ctl-lg":size==="sm"?"w-ctl-sm":"w-ctl-md"],className)}>
      {asChild?children:<>{busy?<Spinner size="sm" aria-hidden="true"/>:glyph!=null?<span data-control-icon>{glyph}</span>:null}{content}</>}
    </Component>;
  }
  return <GlisseButton ref={ref} data-slot="button" data-khor-glisse=""
    data-khor-button="" data-control-size={size} data-compact-primary={compact}
    variant={variant === "primary" || variant === "filled" ? "filled" : "glass"}
    destructive={variant === "destructive"}
    size={coarse?"lg":size==="lg"?"md":"sm"} type={type} tint={tint} style={style}
    icon={glyph!=null?<span data-control-icon>{glyph}</span>:undefined} loading={busy}
    className={cn("khor-glisse-control",className)} {...props}>
    {content}
  </GlisseButton>;
});

export { Button, buttonVariants };
