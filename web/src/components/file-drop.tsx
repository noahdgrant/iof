/** A place to choose a file or drop one. */
import { useState, type DragEvent, type ReactNode } from "react";

import { cn } from "../lib/cn.ts";

/** `accept` is the file input's. With `start`, the focus starts here in a dialog. `small`
 * draws it as one line, beside other ways to give the same. */
export function FileDrop(props: { accept: string; onPick: (file: File) => void; start?: boolean; small?: boolean; children?: ReactNode }) {
  const { accept, onPick, start = false, small = false, children } = props;
  const [over, setOver] = useState(false);
  const hold = (event: DragEvent, held: boolean) => {
    event.preventDefault();
    setOver(held);
  };
  return (
    <label
      onDragOver={(event) => hold(event, true)}
      onDragLeave={(event) => hold(event, false)}
      onDrop={(event) => {
        hold(event, false);
        const [file] = event.dataTransfer.files;
        if (file) onPick(file);
      }}
      className={cn(
        "relative flex cursor-pointer flex-col items-center justify-center rounded-lg border border-dashed border-outline text-center hover:border-primary hover:bg-surface-hover has-focus-visible:outline-2 has-focus-visible:outline-offset-1 has-focus-visible:outline-primary",
        small ? "min-h-14 p-2.5" : "min-h-28 p-4",
        over && "border-primary bg-surface-hover",
      )}
    >
      <span className="font-medium text-primary">Choose a file</span>
      <span className="text-xs text-ink-muted">or drop it here{children}</span>
      <input
        data-start={start || undefined}
        type="file"
        accept={accept}
        className="absolute size-px opacity-0"
        onChange={(event) => {
          const file = event.target.files?.[0];
          // So that the same file, corrected, can be chosen again.
          event.target.value = "";
          if (file) onPick(file);
        }}
      />
    </label>
  );
}
