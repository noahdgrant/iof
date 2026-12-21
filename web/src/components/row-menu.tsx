/** The changes a row of a table offers, behind one button at its end. */
import { Ellipsis } from "lucide-react";
import { useRef } from "react";

import { useOffers } from "../palette/offers.ts";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "./ui/dropdown-menu.tsx";

export interface RowChange {
  label: string;
  /** Whether it removes something. */
  danger?: boolean;
  onSelect: () => void;
}

/** `of` is what the row is, which tells one row's button from another's. */
export function RowMenu({ of, changes }: { of: string; changes: RowChange[] }) {
  const button = useRef<HTMLButtonElement>(null);
  const picked = useRef<RowChange>(undefined);
  useOffers(
    button,
    changes.map(({ label, onSelect }) => ({ label, of, run: onSelect })),
  );
  if (changes.length === 0) return null;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        ref={button}
        aria-label={`Actions for ${of}`}
        className="grid size-7 cursor-pointer place-items-center rounded-md text-ink-muted hover:bg-surface-muted hover:text-ink aria-expanded:bg-surface-muted"
      >
        <Ellipsis aria-hidden="true" className="size-4" />
      </DropdownMenuTrigger>
      <DropdownMenuContent
        onCloseAutoFocus={(event) => {
          // The button has the focus before a dialog opens, so that closing it returns there.
          event.preventDefault();
          button.current?.focus();
          picked.current?.onSelect();
          picked.current = undefined;
        }}
      >
        {changes.map((change) => (
          <DropdownMenuItem key={change.label} onSelect={() => (picked.current = change)} className={change.danger ? "text-crit" : undefined}>
            {change.label}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
