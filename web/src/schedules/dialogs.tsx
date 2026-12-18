/** The changes to rollout schedules. Each is an action of the plugin, which the server holds
 * to what setting the flag needs (IOF-236). */
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { X } from "lucide-react";
import { useState } from "react";

import { answered, operator } from "../api/client.ts";
import { Combobox } from "../components/combobox.tsx";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, inline, Labelled } from "../components/form.tsx";
import { Button } from "../components/ui/button.tsx";
import { useReach } from "../flags/dialogs.tsx";
import { flagQuery } from "../flags/editing.tsx";
import { does, picks } from "../flags/reach.ts";
import { cn } from "../lib/cn.ts";
import { useGroupSearch } from "../lib/reads.ts";
import { useSettled } from "../lib/settled.ts";
import {
  act,
  barred,
  confirmedBy,
  ladder,
  limitOf,
  pausesOn,
  placeOf,
  resumes,
  rule,
  settingNow,
  shareNow,
  shareOf,
  stepOf,
  targetOf,
  UNITS,
  type Draft,
  type Preset,
  type Schedule,
  type Start,
  type Unit,
} from "./schedule.ts";

const WORDS = {
  pause: {
    label: "Pause",
    says: () =>
      "It takes no step until it is resumed. The share stays as it is, so a device that newly falls within it or joins the group still gets the flag.",
  },
  resume: {
    label: "Resume",
    says: resumes,
  },
  stop: { label: "Stop", says: () => "It ends for good. The flag's setting stays as it is." },
} as const;

export type Move = keyof typeof WORDS;

/** Each move's call of the plugin, the action given as a string so the ui-reach check sees it. */
const MOVES: Record<Move, (project: string | undefined, csrf: string, body: object) => ReturnType<typeof act>> = {
  pause: (project, csrf, body) => act(project, csrf, "pause", body),
  resume: (project, csrf, body) => act(project, csrf, "resume", body),
  stop: (project, csrf, body) => act(project, csrf, "stop", body),
};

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
      change={() => MOVES[move](project, csrf, { flag, ...(group === null ? {} : { group }) })}
    >
      <p className="mb-1 font-medium">For {targetOf(group)}, at {placeOf(schedule)}</p>
      <p>{says(schedule)}</p>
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
 * `groups` are the only ones they may set one for, if they are limited to some. Others are
 * searched for where the person `reads` them. */
export function StartSchedule(props: Context & { everywhere: boolean; groups: string[] | undefined; reads: boolean }) {
  const { everywhere, groups, reads, project, csrf, onClose } = props;
  const [typed, setTyped] = useState("");
  const [groupTyped, setGroup] = useState("");
  const [drafts, setDrafts] = useState<Draft[]>([BLANK, BLANK]);
  const [share, setShare] = useState("");
  const [limit, setLimit] = useState("");
  const [presetName, setPresetName] = useState("");
  const [flag, group] = [typed.trim(), groupTyped.trim()];
  const [settledFlag, settledGroup] = [useSettled(flag), useSettled(group)];
  // Presets are read by whoever may read devices, as the schedules are.
  const presets = useQuery({
    queryKey: ["schedule-presets", project],
    enabled: reads,
    refetchInterval: false,
    queryFn: () => answered(act<{ presets: Preset[] }>(project, csrf, "preset-list", {})),
  });
  const preset = presets.data?.presets.find(({ name }) => name === presetName);
  const steps = preset ? preset.steps : drafts.map(stepOf).filter((step) => step !== undefined);
  const confirmed = preset ? preset.confirmed_percent : shareOf(share);
  const reverts = preset ? preset.revert_limit : limitOf(limit);
  const targeted = flag !== "" && (everywhere || group !== "");

  const found = useQuery({
    queryKey: ["flags", project, "suggest", settledFlag],
    refetchInterval: false,
    placeholderData: keepPreviousData,
    queryFn: async () =>
      (await answered(operator(project).GET("/v1/flags", { params: { query: { q: settledFlag || undefined, state: "active", limit: 20 } } }))).flags,
  });
  const suggested = useGroupSearch(project, settledGroup, { enabled: reads && groups === undefined });
  // What is there now is read by name, since the suggestions are only the first few.
  const read = useQuery({ ...flagQuery(settledFlag, project), enabled: settledFlag !== "" });
  const settled = flag === settledFlag && group === settledGroup;
  // Another page may have read it before this one opened.
  const held = settled && targeted && read.isFetchedAfterMount ? read.data : undefined;
  const bar = held && barred(held);
  const first = preset ? preset.steps[0] : stepOf(drafts[0]!);
  const reach = useReach(
    flag,
    held && !bar && first ? { change: "set", value: `${first.percent}%`, ...(group ? { group } : {}) } : undefined,
    props,
  );
  const now = held && shareNow(held, group);
  const lowers = !bar && first !== undefined && now !== undefined && first.percent < now;

  return (
    <ChangeDialog
      title="Start a schedule"
      project={project}
      onClose={onClose}
      className="w-[min(560px,94%)]"
      label="Start"
      danger={lowers}
      ready={
        held !== undefined && reach.isSuccess && (preset !== undefined || (steps.length === drafts.length && confirmed !== undefined && reverts !== undefined))
      }
      refused={(settled ? (read.error?.message ?? bar ?? reach.error?.message) : undefined) ?? suggested.error?.message ?? presets.error?.message}
      change={() => {
        const target = { flag, ...(group ? { group } : {}) };
        const body: Start = preset
          ? { ...target, preset: preset.name }
          : { ...target, steps, confirmed_percent: confirmed!, ...(reverts === null || reverts === undefined ? {} : { revert_limit: reverts }) };
        return act(project, csrf, "start", body);
      }}
    >
      <Labelled label="Flag">
        <Combobox data-start required spellCheck={false} className={field} value={typed} choices={found.data?.map(({ name }) => name) ?? []} onChange={setTyped} />
      </Labelled>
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
          <Combobox
            required={!everywhere}
            spellCheck={false}
            placeholder={everywhere ? "All devices, or a group's name" : "A group's name"}
            className={field}
            value={groupTyped}
            choices={suggested.data?.groups.map(({ name }) => name) ?? []}
            onChange={setGroup}
          />
        )}
      </Labelled>
      {(presets.data?.presets.length ?? 0) > 0 && (
        <Labelled label="Preset">
          <select className={field} value={presetName} onChange={(event) => setPresetName(event.target.value)}>
            <option value="">None: give its steps here</option>
            {presets.data!.presets.map(({ name }) => (
              <option key={name} value={name}>
                {name}
              </option>
            ))}
          </select>
        </Labelled>
      )}
      {preset ? (
        <div className="mb-3">
          <p>Steps: {ladder(preset.steps)}.</p>
          <p className="text-xs text-ink-muted">{rule(preset)}. The schedule keeps these if the preset changes later.</p>
        </div>
      ) : (
        <>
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
        </>
      )}
      <div className="flex min-h-5 flex-col gap-1" aria-live="polite">
        {held && !bar && <p>{settingNow(held, group)}</p>}
        {first && reach.isSuccess && (
          <p className="font-medium">
            Sets {first.percent}% for {targetOf(group)} now.
            {reach.data.picked && ` ${picks(reach.data.picked, first.percent, Boolean(group))}`} {does(reach.data)}
          </p>
        )}
        {lowers && <p className="text-warn">This lowers the share from {now}%, so devices that have the flag on lose it.</p>}
      </div>
      <p className="mt-2 text-xs text-ink-muted">
        {(preset ? preset.steps.length : drafts.length) > 1 && `Each later step is set without asking, once the wait before it is over and ${confirmedBy(confirmed)}. `}
        {reverts !== undefined && pausesOn(reverts)}
      </p>
    </ChangeDialog>
  );
}
