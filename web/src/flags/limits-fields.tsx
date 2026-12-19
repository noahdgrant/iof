/** The parts of a form that give a flag its limits: a row for each firmware version or range,
 * and one for each hardware revision. Every form that sets limits says the same of them with
 * FirmwareNote and HARDWARE. */
import { X } from "lucide-react";
import { useId } from "react";

import { inline } from "../components/form.tsx";
import { Button } from "../components/ui/button.tsx";
import { cn } from "../lib/cn.ts";
import { addRow, BLANK, hardwareTwice, removeRow, setRow, type Draft } from "./limits.ts";

/** The label of a form's hardware revisions, which says what none of them means. */
export const HARDWARE = "Hardware revisions it works on (none: any hardware)";

/** The same label where limits narrow those flags already have, and none leaves theirs as they are. */
export const HARDWARE_NARROWING = "Hardware revisions to narrow them to (none: each keeps its own)";

/** Why a firmware limit is rarely needed, under the label of a form's firmware rows (IOF-76,
 * IOF-13): a device is sent only the flags its firmware declares. */
export const FirmwareNote = () => (
  <p className="mb-2 text-xs text-ink-muted">
    Firmware limits are rarely needed: a device gets a flag only when its firmware declares it. They leave out a version that declares the flag but
    should not run it, such as one whose code for it has a bug: list the versions it works on, and that one is not among them.
  </p>
);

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
      <RemoveRow label={`Remove firmware ${number}`} onRemove={onRemove} />
    </div>
  );
}

const RemoveRow = ({ label, onRemove }: { label: string; onRemove: () => void }) => (
  <button
    type="button"
    aria-label={label}
    title="Remove"
    onClick={onRemove}
    className="grid size-8 cursor-pointer place-items-center rounded-md text-ink-muted hover:bg-surface-muted hover:text-crit"
  >
    <X aria-hidden="true" className="size-4" />
  </button>
);

/** A row for each hardware revision, with Add below. A revision given twice is named. */
export function HardwareRows(props: { rows: string[]; onRows: (rows: string[]) => void; className?: string }) {
  const { rows, onRows, className } = props;
  const twice = hardwareTwice(rows);
  const reason = useId();
  return (
    <div className={className}>
      {rows.map((row, at) => (
        // Rows hold nothing of their own, so their place tells them apart.
        <div key={at} className="mb-2 flex items-center gap-1.5">
          <input
            aria-label={`Hardware revision ${at + 1}`}
            {...(twice !== undefined && row.trim() === twice && { "aria-invalid": true, "aria-describedby": reason })}
            placeholder="rev-b"
            autoComplete="off"
            spellCheck={false}
            className={cn(inline, "min-w-0 flex-1 basis-24 font-mono")}
            value={row}
            onChange={(event) => onRows(setRow(rows, at, event.target.value))}
          />
          <RemoveRow label={`Remove hardware revision ${at + 1}`} onRemove={() => onRows(removeRow(rows, at))} />
        </div>
      ))}
      {twice !== undefined && <p id={reason} className="mb-2 text-xs text-crit">{twice} is given twice.</p>}
      <Button onClick={() => onRows(addRow(rows))}>Add hardware revision</Button>
    </div>
  );
}

/** A fieldset of firmware rows and hardware revisions, headed by `legend`. `narrowing` is for
 * limits that narrow flags' own, where the firmware note would only repeat the form's purpose. */
export function LimitsFields(props: {
  legend: string;
  narrowing?: boolean;
  drafts: Draft[];
  hardware: string[];
  onDrafts: (drafts: Draft[]) => void;
  onHardware: (hardware: string[]) => void;
}) {
  const { legend, narrowing = false, drafts, hardware, onDrafts, onHardware } = props;
  return (
    <fieldset className="mb-3">
      <legend className="mb-1 text-xs text-ink-muted">{legend}</legend>
      {!narrowing && <FirmwareNote />}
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
      <p className="mb-1 text-xs text-ink-muted">{narrowing ? HARDWARE_NARROWING : HARDWARE}</p>
      <HardwareRows rows={hardware} onRows={onHardware} />
    </fieldset>
  );
}
