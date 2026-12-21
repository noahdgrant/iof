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

/** One of a few choices, all shown. */
export function Choice<Value extends string>(props: {
  label: string;
  /** The option picked; none is until one is. */
  value: Value | undefined;
  options: Record<Value, string>;
  onPick: (value: Value) => void;
  /** What the pick means, under the options. */
  note?: ReactNode;
}) {
  const { label, value, options, onPick, note } = props;
  const name = useId();
  return (
    <fieldset className="mb-3 flex flex-wrap items-center gap-x-4">
      <legend className="text-xs text-ink-muted">{label}</legend>
      {(Object.entries(options) as [Value, string][]).map(([each, words]) => (
        <label key={each} className="flex min-h-7 cursor-pointer items-center gap-1.5">
          <input type="radio" name={name} className="accent-primary" checked={value === each} onChange={() => onPick(each)} />
          {words}
        </label>
      ))}
      {note && <p className="w-full text-xs text-ink-muted">{note}</p>}
    </fieldset>
  );
}
