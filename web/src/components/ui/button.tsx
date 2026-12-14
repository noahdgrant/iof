// From shadcn/ui (MIT), cut to what the application uses.
import { Slot } from "@radix-ui/react-slot";
import { cva, type VariantProps } from "class-variance-authority";
import type { ComponentProps } from "react";

import { cn } from "../../lib/cn.ts";

const button = cva(
  "inline-flex min-h-8 cursor-pointer items-center justify-center gap-1 rounded-md px-3 py-1 font-medium whitespace-nowrap disabled:cursor-default disabled:opacity-40",
  {
    variants: {
      variant: {
        primary: "border border-primary bg-primary text-on-primary no-underline",
        danger: "border border-crit bg-crit text-surface",
        /* A button that starts something destructive, before its confirmation. */
        warning: "border border-crit/35 bg-surface text-crit enabled:hover:border-crit",
        secondary: "border border-line bg-surface text-ink no-underline enabled:hover:border-primary",
        /* Beside the buttons a page is for. */
        quiet: "border border-transparent text-ink-muted enabled:hover:border-line enabled:hover:text-ink",
        /* On the navigation rail. */
        rail: "border border-nav-line text-nav-ink hover:bg-nav-hover",
      },
    },
    defaultVariants: { variant: "secondary" },
  },
);

export function Button({
  className,
  variant,
  asChild = false,
  type = "button",
  ...props
}: ComponentProps<"button"> & VariantProps<typeof button> & { asChild?: boolean }) {
  const Element = asChild ? Slot : "button";
  return <Element type={asChild ? undefined : type} className={cn(button({ variant }), className)} {...props} />;
}
