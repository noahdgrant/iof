import type { ReactNode } from "react";

/** A key, or keys pressed together. */
export const Kbd = ({ children }: { children: ReactNode }) => (
  <kbd className="rounded border border-line bg-surface-muted px-1.5 py-px font-sans text-[11px] whitespace-nowrap text-ink-muted">{children}</kbd>
);
