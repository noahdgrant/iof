/** The changes to rollout schedules. Each is an action of the plugin, which the server holds
 * to what setting the flag needs (IOF-236). */
import { useQuery } from "@tanstack/react-query";
import { X } from "lucide-react";
import { useState } from "react";

import { answered, operator } from "../api/client.ts";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, inline, Labelled } from "../components/form.tsx";
import { Button } from "../components/ui/button.tsx";
import { useReach } from "../flags/dialogs.tsx";
import { cn } from "../lib/cn.ts";
import { act, limitOf, reachWords, shareOf, stepOf, targetOf, UNITS, type Draft, type Schedule, type Start, type Unit } from "./schedule.ts";

const WORDS = {
  pause: {
    label: "Pause",
    says: "It takes no step until it is resumed. The share stays as it is, so a device that newly falls within it or joins the group still gets the flag.",
  },
  resume: {
    label: "Resume",
    says: "It goes on from the flag as it is now. It sets nothing, and waits its step's time again.",
  },
  stop: { label: "Stop", says: "It ends for good. The flag's setting stays as it is." },
} as const;

export type Move = keyof typeof WORDS;

export function MoveSchedule(props: Context & { schedule: Schedule; move: Move }) {
  const { schedule, move, project, csrf, onClose } = props;
  const { label, says } = WORDS[move];
  const { flag, group } = schedule;
  return (
    <ChangeDialog
      title={`${label} the schedule of ${flag}`}
      project={project}
      onClose={onClose}
      label={label}
      danger={move === "stop"}
      change={() => act(project, csrf, move, { flag, ...(group === null ? {} : { group }) })}
    >
      <p className="mb-1 font-medium">For {targetOf(group)}, at {schedule.percent}%</p>
      <p>{says}</p>
    </ChangeDialog>
  );
}

const BLANK: Draft = { percent: "", wait: "", unit: "hours" };

function StepRow(props: { draft: Draft; number: number; onChange: (draft: Draft) => void; onRemove: (() => void) | undefined }) {
  const { draft, number, onChange, onRemove } = props;
  const set = (part: Partial<Draft>) => onChange({ ...draft, ...part });
  return (
    <div role="group" aria-label={`Step ${number}`} className="mb-2 flex flex-wrap items-center gap-1.5">
      <span aria-hidden="true" className="w-4 text-xs text-ink-muted tabular-nums">
        {number}
      </span>
      <input
        type="number"
        min={0}
        max={100}
        aria-label="Share, in percent"
        className={cn(inline, "w-18")}
        value={draft.percent}
        onChange={(event) => set({ percent: event.target.value })}
      />
      <span className="text-ink-muted">% then wait</span>
      <input
        type="number"
        min={0}
        aria-label="Wait"
        className={cn(inline, "w-20")}
        value={draft.wait}
        onChange={(event) => set({ wait: event.target.value })}
      />
      <select aria-label="Unit" className={inline} value={draft.unit} onChange={(event) => set({ unit: event.target.value as Unit })}>
        {Object.keys(UNITS).map((unit) => (
          <option key={unit} value={unit}>
            {unit}
          </option>
        ))}
      </select>
      {onRemove && (
        <button
          type="button"
          aria-label={`Remove step ${number}`}
          title="Remove"
          onClick={onRemove}
          className="grid size-8 cursor-pointer place-items-center rounded-md text-ink-muted hover:bg-surface-muted hover:text-crit"
        >
          <X aria-hidden="true" className="size-4" />
        </button>
      )}
    </div>
  );
}

/** Starts a schedule. `everywhere` is whether the person may set a flag for all devices, and
 * `groups` are those they may set one for, where their names are known. */
export function StartSchedule(props: Context & { everywhere: boolean; groups: string[] | undefined }) {
  const { everywhere, groups, project, csrf, onClose } = props;
  const [typed, setTyped] = useState("");
  const [group, setGroup] = useState("");
  const [drafts, setDrafts] = useState<Draft[]>([BLANK, BLANK]);
  const [share, setShare] = useState("");
  const [limit, setLimit] = useState("");
  const flag = typed.trim();
  const steps = drafts.map(stepOf).filter((step) => step !== undefined);
  const confirmed = shareOf(share);
  const reverts = limitOf(limit);
  const targeted = flag !== "" && (everywhere || group !== "");

  const found = useQuery({
    queryKey: ["flags", project, "suggest", flag],
    queryFn: async () =>
      (await answered(operator(project).GET("/v1/flags", { params: { query: { q: flag || undefined, state: "active", limit: 20 } } }))).flags,
  });
  // The flag is measured once it is one the server has, not at each letter of its name.
  const known = found.data?.some(({ name }) => name === flag) ?? false;
  const first = stepOf(drafts[0]!);
  const reach = useReach(
    flag,
    known && targeted && first ? { change: "set", value: `${first.percent}%`, ...(group ? { group } : {}) } : undefined,
    props,
  );
  const { devices, in: within } = reach.data ?? {};

  return (
    <ChangeDialog
      title="Start a schedule"
      project={project}
      onClose={onClose}
      className="w-[min(560px,94%)]"
      label="Start"
      ready={targeted && steps.length === drafts.length && confirmed !== undefined && reverts !== undefined}
      refused={reach.error?.message}
      change={() => {
        const body: Start = {
          flag,
          steps,
          confirmed_percent: confirmed!,
          ...(group ? { group } : {}),
          ...(reverts === null ? {} : { revert_limit: reverts }),
        };
        return act(project, csrf, "start", body);
      }}
    >
      <Labelled label="Flag">
        <input data-start required list="schedule-flags" autoComplete="off" spellCheck={false} className={field} value={typed} onChange={(event) => setTyped(event.target.value)} />
      </Labelled>
      <datalist id="schedule-flags">
        {found.data?.map(({ name }) => (
          <option key={name} value={name} />
        ))}
      </datalist>
      <Labelled label="For">
        {groups ? (
          <select required={!everywhere} className={field} value={group} onChange={(event) => setGroup(event.target.value)}>
            <option value="">{everywhere ? "All devices" : "Choose a group"}</option>
            {groups.map((name) => (
              <option key={name} value={name}>
                Group {name}
              </option>
            ))}
          </select>
        ) : (
          <input
            autoComplete="off"
            placeholder={everywhere ? "All devices, or a group's name" : "A group's name"}
            className={field}
            value={group}
            onChange={(event) => setGroup(event.target.value.trim())}
          />
        )}
      </Labelled>
      <fieldset className="mb-3">
        <legend className="mb-1 text-xs text-ink-muted">Steps</legend>
        {drafts.map((draft, at) => (
          <StepRow
            // Rows hold nothing of their own, so their place tells them apart.
            key={at}
            draft={draft}
            number={at + 1}
            onChange={(changed) => setDrafts(drafts.map((each, index) => (index === at ? changed : each)))}
            onRemove={drafts.length > 1 ? () => setDrafts(drafts.filter((_, index) => index !== at)) : undefined}
          />
        ))}
        <Button onClick={() => setDrafts([...drafts, { ...BLANK, unit: drafts.at(-1)!.unit }])}>Add step</Button>
      </fieldset>
      <div className="flex flex-wrap gap-x-5">
        <Labelled label="Must confirm before the next step, in percent" className="flex-1 basis-40">
          <input type="number" required min={0} max={100} className={field} value={share} onChange={(event) => setShare(event.target.value)} />
        </Labelled>
        <Labelled label="Pause when more devices than this revert" className="flex-1 basis-40">
          <input type="number" min={0} placeholder="No limit" className={field} value={limit} onChange={(event) => setLimit(event.target.value)} />
        </Labelled>
      </div>
      <p className="min-h-5 font-medium" aria-live="polite">
        {first && typeof devices === "number" && `Sets ${first.percent}% now: ${reachWords(within, devices, first.percent)} get it at their next check-in.`}
      </p>
    </ChangeDialog>
  );
}
