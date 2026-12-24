/** The row of a form that takes one condition on a device's fields (design/fields.md). */
import { X } from "lucide-react";

import { inline } from "../components/form.tsx";
import { cn } from "../lib/cn.ts";
import { FIRMWARE, listable, listed, OPS, opsOf, picks, valuesOf, type Draft, type Op } from "./conditions.ts";

/** A condition with nothing chosen. */
export const BLANK: Draft = { field: "", op: "equals", value: "", max: "" };

/** What a condition is against, where its field lists the values it may take: one of them, or
 * several for a test against a list. A value the field no longer lists stays offered. */
function ChoiceOf(props: { list: boolean; draft: Draft; choices: string[]; className: string; onChange: (value: string) => void }) {
  const { list, draft, choices, className, onChange } = props;
  const held = list ? valuesOf(draft) : draft.value ? [draft.value] : [];
  const offered = [...held.filter((value) => !choices.includes(value)), ...choices];
  if (!list) {
    return (
      <select aria-label="Value" className={className} value={draft.value} onChange={(event) => onChange(event.target.value)}>
        <option value="">Choose a value</option>
        {offered.map((value) => (
          <option key={value} value={value}>
            {value}
          </option>
        ))}
      </select>
    );
  }
  const unlistable = choices.filter((value) => !listable(value));
  return (
    <fieldset className="flex min-w-0 flex-1 basis-24 flex-wrap items-center gap-x-3">
      <legend className="sr-only">Values</legend>
      {offered.map((value) => (
        <label key={value} className="flex min-h-7 cursor-pointer items-center gap-1.5">
          <input
            type="checkbox"
            className="accent-primary"
            disabled={!listable(value)}
            checked={held.includes(value)}
            onChange={(event) => onChange(offered.filter((each) => (each === value ? event.target.checked : held.includes(each))).join(", "))}
          />
          {value}
        </label>
      ))}
      {unlistable.length > 0 && (
        <p className="w-full text-xs text-ink-muted">A value with a comma, or a space at either end, can't be in a list. Give it a condition of its own.</p>
      )}
    </fieldset>
  );
}

/** One condition of a form: the field, the test and what it is against. */
export function ConditionRow(props: {
  draft: Draft;
  /** Which of a form's conditions it is; none where the form has one. */
  number?: number;
  /** Whether the form it is in has just been opened for it. */
  autoFocus?: boolean;
  fields: string[];
  versions: string[];
  /** The values each field that lists them may take, by its name. */
  choices: Record<string, string[]>;
  onChange: (draft: Draft) => void;
  onRemove: () => void;
}) {
  const { draft, number, autoFocus, fields, versions, choices, onChange, onRemove } = props;
  const offered = picks(draft.op) ? choices[draft.field] : undefined;
  const list = listed(draft.op);
  const part = cn(inline, "min-w-0 flex-1 basis-24");
  return (
    <div role="group" aria-label={number === undefined ? "Condition" : `Condition ${number}`} className="mb-2 flex flex-wrap items-center gap-1.5">
      <select
        aria-label="Field"
        autoFocus={autoFocus}
        className={part}
        value={draft.field}
        onChange={(event) => {
          const named = event.target.value;
          const ops = opsOf(named, versions);
          // A value of another field is no choice of one that lists its own.
          const kept = choices[named] || choices[draft.field] ? { value: "", max: "" } : {};
          onChange({ ...draft, ...kept, field: named, op: ops.includes(draft.op) ? draft.op : ops[0]! });
        }}
      >
        <option value="">Choose a field</option>
        {/* A field removed since the group was defined stays in its row. */}
        {[...new Set([...fields, FIRMWARE, ...(draft.field ? [draft.field] : [])])].map((name) => (
          <option key={name} value={name}>
            {name === FIRMWARE ? "Firmware" : name}
          </option>
        ))}
      </select>
      <select
        aria-label="Test"
        className={part}
        value={draft.op}
        onChange={(event) => {
          const op = event.target.value as Op;
          // One value is picked where a list was: its first stays.
          // One no list can hold goes.
          const value =
            choices[draft.field] && listed(draft.op) !== listed(op)
              ? listed(op)
                ? listable(draft.value)
                  ? draft.value
                  : ""
                : (valuesOf(draft)[0] ?? "")
              : draft.value;
          onChange({ ...draft, op, value });
        }}
      >
        {opsOf(draft.field, versions).map((op) => (
          <option key={op} value={op}>
            {OPS[op]}
          </option>
        ))}
      </select>
      {offered ? (
        <ChoiceOf list={list} draft={draft} choices={offered} className={part} onChange={(value) => onChange({ ...draft, value })} />
      ) : (
        <input
          aria-label={draft.op === "range" ? "Lowest" : list ? "Values" : "Value"}
          placeholder={draft.op === "range" ? "1.0.0" : draft.op === "starts_with" ? "1FT, 1FM" : list ? "oslo, bergen" : undefined}
          className={part}
          value={draft.value}
          onChange={(event) => onChange({ ...draft, value: event.target.value })}
        />
      )}
      {draft.op === "range" && (
        <input
          aria-label="Highest"
          placeholder="2.0.0"
          className={part}
          value={draft.max}
          onChange={(event) => onChange({ ...draft, max: event.target.value })}
        />
      )}
      <button
        type="button"
        aria-label={number === undefined ? "Remove condition" : `Remove condition ${number}`}
        title="Remove"
        onClick={onRemove}
        className="grid size-8 cursor-pointer place-items-center rounded-md text-ink-muted hover:bg-surface-muted hover:text-crit"
      >
        <X aria-hidden="true" className="size-4" />
      </button>
    </div>
  );
}
