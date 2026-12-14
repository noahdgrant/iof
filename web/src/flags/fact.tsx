/** The numbers of devices a dialog shows before a flag is closed, reopened or frozen. */
import type { ReactNode } from "react";

import { cn } from "../lib/cn.ts";
import { count } from "../lib/count.ts";

/** One number a person should see before a change of the whole flag, and what it means. */
export function Fact({ number, words, tone, children }: { number: number; words: string; tone?: "warn" | "crit"; children?: ReactNode }) {
  return (
    <li className="grid grid-cols-[3.5rem_1fr] gap-x-3 border-t border-line py-2.5">
      <b
        className={cn(
          "text-right text-xl leading-6 font-semibold tabular-nums",
          tone === "warn" && "text-warn",
          tone === "crit" && "text-crit",
        )}
      >
        {count(number)}
      </b>
      <div className="min-w-0 leading-6">
        <p className="font-medium">
          <span className="sr-only">{count(number)} </span>
          {words}
        </p>
        {children && <div className="text-xs leading-normal text-ink-muted">{children}</div>}
      </div>
    </li>
  );
}
