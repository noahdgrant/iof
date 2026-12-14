// From shadcn/ui (MIT), cut to what the application uses.
import type { ComponentProps } from "react";

import { cn } from "../../lib/cn.ts";

export function Table({ className, ...props }: ComponentProps<"table">) {
  return (
    // Focusable, so that the keyboard can scroll a table wider than the window.
    // What it hides from sight is placed in it, or that would widen the page.
    <div className="relative overflow-x-auto" tabIndex={0} role="region" aria-label="Table">
      <table className={cn("w-full table-fixed border-collapse text-left [&_tbody>tr:focus-within]:bg-surface-hover", className)} {...props} />
    </div>
  );
}

export function TableHead({ className, ...props }: ComponentProps<"th">) {
  return <th className={cn("truncate border-b border-line px-3 py-2 text-xs font-medium text-ink-muted", className)} {...props} />;
}

/** A cell of one line: what does not fit is cut off. */
export function TableCell({ className, ...props }: ComponentProps<"td">) {
  return <td className={cn("border-b border-line px-3 py-2.5 align-middle", className)} {...props} />;
}
