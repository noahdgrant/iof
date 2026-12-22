/** Several of many things picked by name, found by typing: each one chosen is a chip that
 * removes itself, so a long list of them stays a short form. */
import { X } from "lucide-react";
import { useEffect, useId, useRef, useState } from "react";

import { count } from "../lib/count.ts";
import { field } from "./form.tsx";

export interface Pickable {
  id: string;
  name: string;
  /** What tells it from another of the same name. */
  detail?: string;
}

/** `found` are those the search leaves, of which the server may hold more than it answered.
 * Those picked are chips whatever the search, and are not offered again. */
export function MemberPicker(props: {
  label: string;
  picked: Pickable[];
  found: Pickable[];
  /** Whether the search leaves more than `found` holds. */
  more?: boolean;
  onPick: (picked: Pickable[]) => void;
  onSearch: (typed: string) => void;
  /** What to say when there is nothing to pick. */
  empty: string;
  /** Whether the person may search; without it the chips are shown and can be removed, and
   * `cannot` says why there is no search. */
  searches?: boolean;
  cannot?: string;
}) {
  const { label, picked, found, more = false, onPick, onSearch, empty, searches = true, cannot } = props;
  const [typed, setTyped] = useState("");
  const heading = useId();
  const held = new Set(picked.map(({ id }) => id));
  const offered = found.filter(({ id }) => !held.has(id));
  // A chip's Remove and a found one's Add take their own button away, so the focus goes on:
  // to the chip now in the removed one's place, or the one before it, or else the search.
  const search = useRef<HTMLInputElement>(null);
  const chips = useRef<HTMLUListElement>(null);
  const focusNext = useRef<number | "search">(undefined);
  useEffect(() => {
    const next = focusNext.current;
    if (next === undefined) return;
    focusNext.current = undefined;
    const removes = chips.current?.querySelectorAll<HTMLButtonElement>("button") ?? [];
    const chip = next === "search" ? undefined : removes[Math.min(next, removes.length - 1)];
    (chip ?? search.current)?.focus();
  }, [picked]);
  return (
    <div role="group" aria-labelledby={heading} className="mb-3 min-w-0">
      <p className="flex items-baseline text-xs text-ink-muted">
        <span id={heading} className="mr-auto">
          {label}
        </span>
        <span aria-live="polite">{count(picked.length)} chosen</span>
      </p>
      {picked.length > 0 && (
        <ul ref={chips} aria-label={`${label} chosen`} className="mb-1.5 flex max-h-24 flex-wrap gap-1.5 overflow-y-auto">
          {picked.map((each, index) => (
            <li key={each.id} className="flex max-w-full items-center gap-1 rounded-full border border-line bg-surface-muted py-0.5 pr-1 pl-2.5 text-xs">
              <span className="truncate" title={each.detail ? `${each.name}, ${each.detail}` : each.name}>
                {each.name}
              </span>
              <button
                type="button"
                aria-label={`Remove ${each.name}`}
                title={`Remove ${each.name}`}
                className="grid size-5 shrink-0 cursor-pointer place-items-center rounded-full text-ink-muted hover:bg-surface-hover hover:text-primary"
                onClick={() => {
                  focusNext.current = index;
                  onPick(picked.filter(({ id }) => id !== each.id));
                }}
              >
                <X aria-hidden="true" className="size-3.5" />
              </button>
            </li>
          ))}
        </ul>
      )}
      {!searches && cannot && <p className="px-2.5 py-1 text-ink-muted">{cannot}</p>}
      {searches && (
        <>
          <input
            ref={search}
            type="search"
            aria-label={`Search ${label.toLowerCase()}`}
            placeholder="Type to find"
            autoComplete="off"
            className={field}
            value={typed}
            onChange={(event) => {
              setTyped(event.target.value);
              onSearch(event.target.value.trim());
            }}
            // It searches, and does not make the dialog's change.
            onKeyDown={(event) => event.key === "Enter" && event.preventDefault()}
          />
          <ul aria-label={`${label} found`} className="max-h-32 overflow-y-auto">
            {offered.map((choice) => (
              <li key={choice.id}>
                <button
                  type="button"
                  className="flex min-h-7 w-full cursor-pointer items-center gap-2 rounded-md px-2.5 text-left hover:bg-surface-hover"
                  onClick={() => {
                    focusNext.current = "search";
                    onPick([...picked, choice]);
                  }}
                >
                  <span className="sr-only">Add </span>
                  <span className="truncate" title={choice.name}>
                    {choice.name}
                  </span>
                  {choice.detail && <span className="text-xs whitespace-nowrap text-ink-muted">{choice.detail}</span>}
                </button>
              </li>
            ))}
          </ul>
          {offered.length === 0 && <p className="px-2.5 py-1 text-ink-muted">{typed.trim() ? "None match." : picked.length > 0 ? "No more to add." : empty}</p>}
          {more && <p className="px-2.5 py-1 text-xs text-ink-muted">Type to find more.</p>}
        </>
      )}
    </div>
  );
}
