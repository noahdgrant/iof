/** What is known of one thing, each fact under its name, as at the top of its page. */
import type { ReactNode } from "react";

import { cn } from "../lib/cn.ts";

export const Fact = ({ name, className, children }: { name: string; className?: string; children: ReactNode }) => (
  <div className={cn("min-w-0", className)}>
    <dt className="text-xs text-ink-muted">{name}</dt>
    <dd className="break-words">{children}</dd>
  </div>
);

/** The facts in their card, which `label` names where no heading does. */
export function Facts({ label, children }: { label?: string; children: ReactNode }) {
  const Card = label === undefined ? "div" : "section";
  return (
    <Card aria-label={label} className="rounded-lg border border-line bg-surface px-4 py-3.5">
      <dl className="grid grid-cols-2 gap-x-6 gap-y-3 sm:grid-cols-3 lg:grid-cols-4">{children}</dl>
    </Card>
  );
}
