// From shadcn/ui (MIT), cut to what the application uses.
import { Slot } from "@radix-ui/react-slot";
import { cva, type VariantProps } from "class-variance-authority";
import type { ComponentProps } from "react";

import { cn } from "../../lib/cn.ts";

const button = cva(
  "inline-flex min-h-8 cursor-pointer items-center justify-center gap-1 rounded-md px-3 py-1 font-medium disabled:cursor-default disabled:opacity-60",
  {
    variants: {
      variant: {
        primary: "bg-primary text-on-primary no-underline",
        secondary: "border border-line bg-surface text-ink no-underline enabled:hover:border-primary",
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
