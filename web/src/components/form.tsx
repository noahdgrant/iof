/** The fields of forms: those of a list's filters, and those of a dialog. */
import type { ReactNode } from "react";

import { cn } from "../lib/cn.ts";

const box = "rounded-md border border-outline bg-surface px-2.5 text-ink";

/** A box or select beside others in a row, as in a list's filters. */
export const inline = cn(box, "min-h-8");

/** A box or select on a line of its own, as in a dialog. */
export const field = cn(box, "mt-1 w-full py-1.5");

/** A dialog's field under its label. `children` is the input, which takes `field`. */
export const Labelled = ({ label, className, children }: { label: ReactNode; className?: string; children: ReactNode }) => (
  <label className={cn("mb-3 block text-xs text-ink-muted [&>*]:text-[13.5px]", className)}>
    {label}
    {children}
  </label>
);
