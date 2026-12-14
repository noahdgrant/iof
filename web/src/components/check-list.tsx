/** Several of many things picked by name: those picked, and those a search finds. */
import { useId, useState } from "react";

import { count } from "../lib/count.ts";
import { cn } from "../lib/cn.ts";
import { field } from "./form.tsx";

export interface Pickable {
  id: string;
  name: string;
  /** What tells it from another of the same name. */
  detail?: string;
}

/** `found` are those the search leaves, of which the server may hold more than it answered.
 * Those picked stay listed whatever the search, so that each can be taken off. */
export function CheckList(props: {
  label: string;
  picked: Pickable[];
  found: Pickable[];
  /** Whether the search leaves more than `found` holds. */
  more?: boolean;
  onPick: (picked: Pickable[]) => void;
  onSearch: (typed: string) => void;
  /** What to say when there is nothing to pick. */
  empty: string;
}) {
  const { label, picked, found, more = false, onPick, onSearch, empty } = props;
  const [typed, setTyped] = useState("");
  const heading = useId();
  const held = new Set(picked.map(({ id }) => id));
  // By name, so that picking one does not move it from under the pointer.
  const shown = [...picked, ...found.filter(({ id }) => !held.has(id))].sort((a, b) => a.name.localeCompare(b.name) || a.id.localeCompare(b.id));
  return (
    <div role="group" aria-labelledby={heading} className="mb-3 min-w-0">
      <p className="flex items-baseline text-xs text-ink-muted">
        <span id={heading} className="mr-auto">
          {label}
        </span>
        <span aria-live="polite">{count(picked.length)} chosen</span>
      </p>
      <div className={cn(field, "p-0")}>
        <input
          type="search"
          aria-label={`Search ${label.toLowerCase()}`}
          placeholder="Search"
          autoComplete="off"
          className="w-full rounded-t-md border-b border-line bg-surface px-2.5 py-1.5"
          value={typed}
          onChange={(event) => {
            setTyped(event.target.value);
            onSearch(event.target.value.trim());
          }}
          // It searches, and does not make the dialog's change.
          onKeyDown={(event) => event.key === "Enter" && event.preventDefault()}
        />
        <div className="max-h-40 min-h-16 overflow-y-auto py-1">
          {shown.map((choice) => (
            <label key={choice.id} className="flex min-h-7 cursor-pointer items-center gap-2 px-2.5 hover:bg-surface-hover">
              <input
                type="checkbox"
                className="shrink-0 accent-primary"
                checked={held.has(choice.id)}
                onChange={(event) => onPick(event.target.checked ? [...picked, choice] : picked.filter(({ id }) => id !== choice.id))}
              />
              <span className="truncate" title={choice.name}>
                {choice.name}
              </span>
              {choice.detail && <span className="text-xs whitespace-nowrap text-ink-muted">{choice.detail}</span>}
            </label>
          ))}
          {shown.length === 0 && <p className="px-2.5 py-1 text-ink-muted">{typed.trim() ? "None match." : empty}</p>}
          {more && <p className="px-2.5 py-1 text-xs text-ink-muted">Search to find more.</p>}
        </div>
      </div>
    </div>
  );
}
