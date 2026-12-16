/** The parts of a form that give a flag its limits: rows of firmware, and hardware revisions
 * one a line. */
import { X } from "lucide-react";

import { field, inline, Labelled } from "../components/form.tsx";
import { Button } from "../components/ui/button.tsx";
import { cn } from "../lib/cn.ts";
import { BLANK, type Draft } from "./limits.ts";

/** One row: a version, or a range of them. */
export function FirmwareRow(props: { draft: Draft; number: number; onChange: (draft: Draft) => void; onRemove: () => void }) {
  const { draft, number, onChange, onRemove } = props;
  const box = (part: "exact" | "min" | "max", label: string, placeholder: string) => (
    <input
      aria-label={label}
      placeholder={placeholder}
      autoComplete="off"
      className={cn(inline, "min-w-0 flex-1 basis-24")}
      value={draft[part]}
      onChange={(event) => onChange({ ...draft, [part]: event.target.value })}
    />
  );
  return (
    <div role="group" aria-label={`Firmware ${number}`} className="mb-2 flex flex-wrap items-center gap-1.5">
      <select
        aria-label="Kind"
        className={inline}
        value={draft.kind}
        onChange={(event) => onChange({ ...draft, kind: event.target.value as Draft["kind"] })}
      >
        <option value="exact">Version</option>
        <option value="range">Range</option>
      </select>
      {draft.kind === "exact" ? (
        box("exact", "Version", "1.4.0")
      ) : (
        <>
          {box("min", "Lowest", "Lowest, or any")}
          {box("max", "Highest", "Highest, or any")}
        </>
      )}
      <button
        type="button"
        aria-label={`Remove firmware ${number}`}
        title="Remove"
        onClick={onRemove}
        className="grid size-8 cursor-pointer place-items-center rounded-md text-ink-muted hover:bg-surface-muted hover:text-crit"
      >
        <X aria-hidden="true" className="size-4" />
      </button>
    </div>
  );
}

/** A fieldset of firmware rows and hardware revisions, headed by `legend`. */
export function LimitsFields(props: {
  legend: string;
  drafts: Draft[];
  hardware: string;
  onDrafts: (drafts: Draft[]) => void;
  onHardware: (hardware: string) => void;
}) {
  const { legend, drafts, hardware, onDrafts, onHardware } = props;
  return (
    <fieldset className="mb-3">
      <legend className="mb-1 text-xs text-ink-muted">{legend}</legend>
      {drafts.map((draft, at) => (
        <FirmwareRow
          // Rows hold nothing of their own, so their place tells them apart.
          key={at}
          draft={draft}
          number={at + 1}
          onChange={(changed) => onDrafts(drafts.map((each, index) => (index === at ? changed : each)))}
          onRemove={() => onDrafts(drafts.filter((_, index) => index !== at))}
        />
      ))}
      <Button className="mb-2" onClick={() => onDrafts([...drafts, BLANK])}>
        Add firmware
      </Button>
      <Labelled label="Hardware revisions it works on, one a line">
        <textarea
          rows={2}
          spellCheck={false}
          className={cn(field, "block resize-y font-mono")}
          value={hardware}
          onChange={(event) => onHardware(event.target.value)}
        />
      </Labelled>
    </fieldset>
  );
}
