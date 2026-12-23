// From shadcn/ui (MIT), cut to what the application uses.
import { cva, type VariantProps } from "class-variance-authority";
import type { ComponentProps } from "react";

import { cn } from "../../lib/cn.ts";

const badge = cva("inline-block rounded px-1.5 text-xs font-medium whitespace-nowrap", {
  variants: {
    kind: {
      neutral: "bg-surface-muted text-ink-muted",
      info: "bg-primary-soft text-primary",
      good: "bg-good-soft text-good",
      warn: "bg-warn-soft text-warn",
      crit: "bg-crit-soft text-crit",
      strong: "bg-primary text-on-primary",
    },
  },
  defaultVariants: { kind: "neutral" },
});

export type Kind = NonNullable<VariantProps<typeof badge>["kind"]>;

export function Badge({ className, kind, ...props }: ComponentProps<"span"> & VariantProps<typeof badge>) {
  return <span className={cn(badge({ kind }), className)} {...props} />;
}
