/** Setting a flag's limits, starting with those it has. */
import { X } from "lucide-react";
import { useState } from "react";

import { operator } from "../api/client.ts";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, inline, Labelled } from "../components/form.tsx";
import { Button } from "../components/ui/button.tsx";
import { cn } from "../lib/cn.ts";
import { useSettled } from "../lib/settled.ts";
import type { Flag } from "./describe.ts";
import { ReachLine, useReach } from "./dialogs.tsx";
import { Editing, type Held } from "./editing.tsx";
import { BLANK, draftOf, limited, limitsOf, sameLimits, type Draft, type Limits } from "./limits.ts";
import { does } from "./reach.ts";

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

export function SetLimits(props: Context & { name: string }) {
  const title = `Edit the limits of ${props.name}`;
  return (
    <Editing {...props} title={title} values={limitsIn}>
      {(before, held) => <LimitsForm {...props} title={title} before={before} held={held} />}
    </Editing>
  );
}

const limitsIn = (flag: Flag) => flag.limits;

function LimitsForm(props: Context & { name: string; title: string; before: Limits; held: Held<Limits> }) {
  const { name, title, before, held, project, csrf, onClose } = props;
  const [drafts, setDrafts] = useState<Draft[]>(() => (before.firmware ?? []).map(draftOf));
  const [hardware, setHardware] = useState((before.hardware ?? []).join("\n"));
  const limits = limitsOf(drafts, hardware);
  const changes = limits !== undefined && !sameLimits(limits, before);
  const typed = JSON.stringify(limits);
  const settled = useSettled(typed);
  const asked = changes && typed === settled;
  const reach = useReach(name, asked ? { change: "limits", ...(JSON.parse(settled) as Limits) } : undefined, props);
  const clears = limits !== undefined && !limited(limits);
  return (
    <ChangeDialog
      title={title}
      project={project}
      onClose={onClose}
      className="w-[min(540px,94%)]"
      label="Save"
      danger={!clears}
      ready={asked && reach.isSuccess}
      refused={asked ? reach.error?.message : undefined}
      {...held}
      change={() =>
        operator(project).PUT("/v1/flags/{name}/limits", {
          params: { path: { name } },
          headers: { "X-IoF-CSRF": csrf },
          body: limits!,
        })
      }
    >
      <p className="mb-3 text-ink-muted">
        {clears
          ? "With no limits, the flag works on every firmware version and hardware revision."
          : "The flag is off on every device these leave out, whatever its settings say."}
      </p>
      <p className="mb-1 text-xs text-ink-muted">Firmware it works on</p>
      {drafts.map((draft, at) => (
        <FirmwareRow
          // Rows hold nothing of their own, so their place tells them apart.
          key={at}
          draft={draft}
          number={at + 1}
          onChange={(changed) => setDrafts(drafts.map((each, index) => (index === at ? changed : each)))}
          onRemove={() => setDrafts(drafts.filter((_, index) => index !== at))}
        />
      ))}
      <Button className="mb-3" onClick={() => setDrafts([...drafts, BLANK])}>
        Add firmware
      </Button>
      <Labelled label="Hardware revisions it works on, one a line">
        <textarea
          rows={3}
          spellCheck={false}
          className={cn(field, "block resize-y font-mono")}
          value={hardware}
          onChange={(event) => setHardware(event.target.value)}
        />
      </Labelled>
      <ReachLine>{asked && reach.data && does(reach.data)}</ReachLine>
    </ChangeDialog>
  );
}
