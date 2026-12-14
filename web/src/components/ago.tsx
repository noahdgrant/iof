import { ago } from "../lib/ago.ts";
import { cn } from "../lib/cn.ts";
import { utc } from "../lib/time.ts";

/** How long ago a time was, with the time itself on request. */
export const Ago = ({ at, className }: { at: number; className?: string }) => (
  <time dateTime={new Date(at).toISOString()} title={utc(at)} className={cn("text-xs whitespace-nowrap text-ink-muted", className)}>
    {ago(at)}
  </time>
);
