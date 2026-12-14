/** The fields of forms: those of a list's filters, and those of a dialog. */
import { useId, type ReactNode } from "react";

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

/** A field whose text can be one the form can't take. `wrong` says why, under it and as its
 * description, since the form's button is held back meanwhile. */
export function Checked(props: {
  label: ReactNode;
  wrong: string | false;
  className?: string;
  children: (given: { "aria-invalid"?: true; "aria-describedby"?: string }) => ReactNode;
}) {
  const { label, wrong, className, children } = props;
  const reason = useId();
  return (
    <div className={cn("mb-3", className)}>
      <Labelled label={label} className="mb-0">
        {children(wrong ? { "aria-invalid": true, "aria-describedby": reason } : {})}
      </Labelled>
      {wrong && (
        <p id={reason} className="mt-1 text-xs text-crit">
          {wrong}
        </p>
      )}
    </div>
  );
}
