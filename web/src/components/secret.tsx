/** A new key or secret, shown this once. Whoever asks for it holds it in memory only, so
 * leaving the page loses it (design/ui.md, "Changes and confirmation"). */
import { useRef, useState } from "react";

import { cn } from "../lib/cn.ts";
import { Dialog } from "./dialog.tsx";
import { field, Labelled } from "./form.tsx";
import { Button } from "./ui/button.tsx";

/** `label` says what `value` is, such as "Key nightly", and titles the dialog. */
export function ShownOnce({ label, value, onClose }: { label: string; value: string; onClose: () => void }) {
  const box = useRef<HTMLInputElement>(null);
  const [copied, setCopied] = useState<boolean>();
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(value);
      setCopied(true);
    } catch {
      // A server with no https gives the page no clipboard: the person copies it themselves.
      box.current?.select();
      setCopied(false);
    }
  };
  return (
    <Dialog title={label} onClose={onClose}>
      <p className="mb-3">Copy it now. It is not shown again.</p>
      <div className="flex items-end gap-2">
        <Labelled label="Value" className="mb-0 min-w-0 flex-1">
          <input ref={box} readOnly spellCheck={false} className={cn(field, "font-mono")} value={value} onFocus={(event) => event.target.select()} />
        </Labelled>
        <Button data-start variant="primary" className="min-h-[34px]" onClick={() => void copy()}>
          Copy
        </Button>
      </div>
      <p role="status" className="mt-1 min-h-5 text-xs text-ink-muted">
        {copied === true && "Copied."}
        {copied === false && "The browser did not let the page copy it. It is selected, to copy by hand."}
      </p>
      <div className="mt-3 flex justify-end">
        <Button onClick={onClose}>Done</Button>
      </div>
    </Dialog>
  );
}
