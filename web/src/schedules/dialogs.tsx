/** The changes to rollout schedules. Each is an action of the plugin, which the server holds
 * to what setting the flag needs (IOF-236). */
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { X } from "lucide-react";
import { useId, useState } from "react";

import { answered, operator } from "../api/client.ts";
import { Combobox } from "../components/combobox.tsx";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { Checked, field, inline, Labelled } from "../components/form.tsx";
import { Button } from "../components/ui/button.tsx";
import { useReach } from "../flags/dialogs.tsx";
import { flagQuery } from "../flags/editing.tsx";
import { does, picks } from "../flags/reach.ts";
import { cn } from "../lib/cn.ts";
import { useGroupSearch } from "../lib/reads.ts";
import { useSettled } from "../lib/settled.ts";
import {
  above,
  act,
  barred,
  confirmedBy,
  draftOf,
  duration,
  ladder,
  limitOf,
  lowering,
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
  type Create,
  type Edit,
  type Schedule,
  type ScheduleTemplate,
  type ScheduleTemplateFor,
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
      <p className="mb-1 font-medium">
        For {targetOf(group)}, at {placeOf(schedule)}
      </p>
      <p>{says(schedule)}</p>
    </ChangeDialog>
  );
}

/** A change of a schedule: one of its moves, or an edit of its plan. */
export type Change = Move | "edit";

/** The dialog of a change of `schedule`. An edit offers the schedule templates where the person
 * `reads` them. */
export function ChangeSchedule(props: Context & { schedule: Schedule; change: Change; reads: boolean }) {
  const { change, ...rest } = props;
  return change === "edit" ? <EditSchedule {...rest} /> : <MoveSchedule {...rest} move={change} />;
}

const BLANK: Draft = { percent: "", wait: "", unit: "hours" };

/** The project's schedule templates, read by whoever may read devices, as the schedules are. */
export const scheduleTemplatesQuery = (project: string | undefined, csrf: string, reads: boolean) => ({
  queryKey: ["schedule-templates", project],
  enabled: reads,
  queryFn: () =>
    answered(act<{ schedule_templates: ScheduleTemplate[]; missing?: { name: string; chosen_in: string[] }[] }>(project, csrf, "schedule-template-list", {})),
});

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

/** Steps, the share that must confirm and the revert limit, as a form holds them. */
export interface Typed {
  drafts: Draft[];
  share: string;
  limit: string;
}

export const EMPTY: Typed = { drafts: [BLANK, BLANK], share: "", limit: "" };

/** What the typed plan makes, or nothing for a part not yet whole. */
export function planOf({ drafts, share, limit }: Typed) {
  const steps = drafts.map(stepOf).filter((step) => step !== undefined);
  return { steps: steps.length === drafts.length ? steps : undefined, confirmed: shareOf(share), reverts: limitOf(limit) };
}

/** The boxes of a plan's steps, its share that must confirm and its revert limit. The steps
 * are numbered from `first`, and there are at least `fewest` of them. */
export function PlanFields(props: { typed: Typed; onChange: (typed: Typed) => void; first?: number; fewest?: number; legend?: string }) {
  const { typed, onChange, first = 1, fewest = 1, legend = "Steps" } = props;
  const { drafts, share, limit } = typed;
  const setDrafts = (changed: Draft[]) => onChange({ ...typed, drafts: changed });
  return (
    <>
      <fieldset className="mb-3">
        <legend className="mb-1 text-xs text-ink-muted">{legend}</legend>
        {drafts.map((draft, at) => (
          <StepRow
            // Rows hold nothing of their own, so their place tells them apart.
            key={at}
            draft={draft}
            number={first + at}
            onChange={(changed) => setDrafts(drafts.map((each, index) => (index === at ? changed : each)))}
            onRemove={drafts.length > fewest ? () => setDrafts(drafts.filter((_, index) => index !== at)) : undefined}
          />
        ))}
        <Button onClick={() => setDrafts([...drafts, { ...BLANK, unit: drafts.at(-1)?.unit ?? BLANK.unit }])}>Add step</Button>
      </fieldset>
      <div className="flex flex-wrap gap-x-5">
        <Labelled label="Must confirm before the next step, in percent" className="flex-1 basis-40">
          <input
            type="number"
            required
            min={0}
            max={100}
            className={field}
            value={share}
            onChange={(event) => onChange({ ...typed, share: event.target.value })}
          />
        </Labelled>
        <Labelled label="Pause when more devices than this revert" className="flex-1 basis-40">
          <input
            type="number"
            min={0}
            placeholder="No limit"
            className={field}
            value={limit}
            onChange={(event) => onChange({ ...typed, limit: event.target.value })}
          />
        </Labelled>
      </div>
    </>
  );
}

/** What the flag's rollout says of the schedule template: that it picks this one or another,
 * or why it picks none, in the plugin's words. */
function fromRollout(answer: ScheduleTemplateFor | undefined, chosen: string): string | undefined {
  if (!answer) return undefined;
  if (!answer.schedule_template) return answer.reason ? `${answer.reason[0]!.toUpperCase()}${answer.reason.slice(1)}.` : undefined;
  return answer.schedule_template.name === chosen
    ? "The flag's rollout picks this schedule template."
    : `The flag's rollout picks the schedule template ${answer.schedule_template.name}.`;
}

/** One of a set of choices as a card: a radio button named by `label`, with a `note` under it
 * and, where given, a `mark` beside it. */
function Choice(props: { group: string; label: string; note: string; mark?: string; checked: boolean; disabled: boolean; onCheck: () => void }) {
  const { group, label, note, mark, checked, disabled, onCheck } = props;
  const [described, marked] = [useId(), useId()];
  return (
    <label
      className={cn(
        "flex cursor-pointer gap-2.5 rounded-md border border-line px-3 py-2",
        checked && "border-primary bg-surface-muted ring-1 ring-primary",
        disabled && "cursor-default opacity-60",
      )}
    >
      <input
        type="radio"
        name={group}
        aria-label={label}
        aria-describedby={mark ? `${marked} ${described}` : described}
        className="mt-0.5 accent-primary"
        checked={checked}
        disabled={disabled}
        onChange={onCheck}
      />
      <span className="flex min-w-0 flex-col break-all">
        <span className="font-medium">
          {label}
          {mark && (
            <span id={marked} className="ml-1.5 rounded bg-primary px-1 text-[11px] font-semibold text-on-primary">
              {mark}
            </span>
          )}
        </span>
        <span id={described} className="text-xs text-ink-muted">
          {note}
        </span>
      </span>
    </label>
  );
}

/** Creates a schedule. `everywhere` is whether the person may set a flag for all devices. The
 * groups are searched for where the person `reads` them. `flag` fills in the flag it starts
 * with. */
export function CreateSchedule(props: Context & { everywhere: boolean; reads: boolean; flag?: string }) {
  const { everywhere, reads, project, csrf, onClose } = props;
  const [typed, setTyped] = useState(props.flag ?? "");
  const [groupTyped, setGroup] = useState("");
  const [plan, setPlan] = useState<Typed>(EMPTY);
  const [templateName, setTemplateName] = useState("");
  // Whether the schedule starts from a schedule template or from steps given here, as the
  // person chose; until they choose, a schedule template the flag's rollout picked decides.
  const [chosenKind, setChosenKind] = useState<"template" | "custom">();
  // The flag the rollout last picked for, and what it picked, so that it picks once for each
  // flag and a later flag's rollout takes back only what an earlier one picked.
  const [rolloutPick, setRolloutPick] = useState<{ flag: string; name: string | undefined }>();
  const [flag, group] = [typed.trim(), groupTyped.trim()];
  const [settledFlag, settledGroup] = [useSettled(flag), useSettled(group)];
  const scheduleTemplates = useQuery({ ...scheduleTemplatesQuery(project, csrf, reads), refetchInterval: false });
  const listed = scheduleTemplates.data?.schedule_templates ?? [];
  const kind = listed.length === 0 ? "custom" : (chosenKind ?? (templateName === "" ? "custom" : "template"));
  const scheduleTemplate = kind === "template" ? listed.find(({ name }) => name === templateName) : undefined;
  const own = planOf(plan);
  // Steps typed under Custom say nothing while a schedule template is to be picked.
  const custom = kind === "custom";
  const steps = scheduleTemplate ? scheduleTemplate.steps : custom ? (own.steps ?? []) : [];
  const confirmed = scheduleTemplate ? scheduleTemplate.confirmed_percent : custom ? own.confirmed : undefined;
  const reverts = scheduleTemplate ? scheduleTemplate.revert_limit : custom ? own.reverts : undefined;
  const drafts = plan.drafts;
  const targeted = flag !== "" && (everywhere || group !== "");

  const found = useQuery({
    queryKey: ["flags", project, "suggest", settledFlag],
    refetchInterval: false,
    placeholderData: keepPreviousData,
    queryFn: async () =>
      (await answered(operator(project).GET("/v1/flags", { params: { query: { q: settledFlag || undefined, state: "active", limit: 20 } } }))).flags,
  });
  const suggested = useGroupSearch(project, settledGroup, { enabled: reads });
  // What is there now is read by name, since the suggestions are only the first few.
  const read = useQuery({ ...flagQuery(settledFlag, project), enabled: settledFlag !== "" });
  // The plugin says which schedule template the flag's rollout picks: the rollout is its attachment.
  // It is asked once the schedule templates are read, even where there are none yet, so that one the
  // rollout names that was made after the form opened is read and picked.
  const wants = reads && read.data?.name === settledFlag;
  const asks = wants && scheduleTemplates.isSuccess;
  const picked = useQuery({
    queryKey: ["schedule-template-for", project, settledFlag],
    enabled: asks,
    refetchInterval: false,
    queryFn: async () => {
      const answer = await answered(act<ScheduleTemplateFor>(project, csrf, "schedule-template-for", { flag: settledFlag }));
      // A schedule template made since the form read the list is read again, so that it can be chosen.
      const name = answer.schedule_template?.name;
      if (name && !scheduleTemplates.data?.schedule_templates.some((each) => each.name === name)) await scheduleTemplates.refetch();
      return answer;
    },
  });
  // Another flag takes back at once what the rollout picked for the last, before its own rollout
  // is read, so that the form never creates it on the last one's schedule template.
  if (rolloutPick && rolloutPick.flag !== settledFlag) {
    setRolloutPick(undefined);
    if (rolloutPick.name !== undefined && rolloutPick.name === templateName) setTemplateName("");
  }
  if (picked.data && flag === settledFlag && rolloutPick?.flag !== settledFlag) {
    const name = picked.data.schedule_template?.name;
    const listed = name !== undefined && scheduleTemplates.data?.schedule_templates.some((each) => each.name === name);
    setRolloutPick({ flag: settledFlag, name: listed ? name : undefined });
    if (listed) {
      setTemplateName(name);
      setChosenKind(undefined);
    }
  }
  // Create waits for the rollout's choice of this flag, wherever the plugin is asked for one.
  const pickHeard = !wants || scheduleTemplates.isError || picked.isError || rolloutPick?.flag === settledFlag;
  // Until then no schedule template is chosen by hand, which the rollout's choice would overwrite.
  const picking = reads && flag !== "" && (flag !== settledFlag || read.isLoading || !pickHeard);
  const rolloutSays = flag === settledFlag ? fromRollout(picked.data, scheduleTemplate?.name ?? "") : undefined;
  const ours = flag === settledFlag ? picked.data?.schedule_template?.name : undefined;
  const settled = flag === settledFlag && group === settledGroup;
  // Another page may have read it before this one opened.
  const held = settled && targeted && read.isFetchedAfterMount ? read.data : undefined;
  const bar = held && barred(held);
  const first = scheduleTemplate ? scheduleTemplate.steps[0] : custom ? stepOf(drafts[0]!) : undefined;
  const reach = useReach(flag, held && !bar && first ? { change: "set", value: `${first.percent}%`, ...(group ? { group } : {}) } : undefined, props);
  const now = held && shareNow(held, group);
  const lowers = !bar && first !== undefined && now !== undefined && first.percent < now;

  return (
    <ChangeDialog
      title="Create a schedule"
      project={project}
      onClose={onClose}
      className="w-[min(560px,94%)]"
      label="Create"
      danger={lowers}
      ready={
        held !== undefined &&
        pickHeard &&
        reach.isSuccess &&
        (kind === "template" ? scheduleTemplate !== undefined : own.steps !== undefined && confirmed !== undefined && reverts !== undefined)
      }
      refused={
        (settled ? (read.error?.message ?? bar ?? picked.error?.message ?? reach.error?.message) : undefined) ??
        suggested.error?.message ??
        scheduleTemplates.error?.message
      }
      change={() => {
        const target = { flag, ...(group ? { group } : {}) };
        const body: Create = scheduleTemplate
          ? { ...target, schedule_template: scheduleTemplate.name }
          : { ...target, steps, confirmed_percent: confirmed!, ...(reverts === null || reverts === undefined ? {} : { revert_limit: reverts }) };
        return act(project, csrf, "create", body);
      }}
    >
      <Labelled label="Flag">
        <Combobox
          data-start
          required
          spellCheck={false}
          className={field}
          value={typed}
          choices={found.data?.map(({ name }) => name) ?? []}
          onChange={setTyped}
        />
      </Labelled>
      <Labelled label="For">
        <Combobox
          required={!everywhere}
          spellCheck={false}
          placeholder={everywhere ? "All devices, or a group's name" : "A group's name"}
          className={field}
          value={groupTyped}
          choices={suggested.data?.groups.map(({ name }) => name) ?? []}
          onChange={setGroup}
        />
      </Labelled>
      {listed.length > 0 && (
        <div role="radiogroup" aria-label="Starts from" className="mb-3 grid grid-cols-2 gap-2.5">
          <Choice
            group="starts-from"
            label="From a schedule template"
            note="Copy a schedule template's steps, share and revert limit."
            checked={kind === "template"}
            disabled={picking}
            onCheck={() => setChosenKind("template")}
          />
          <Choice
            group="starts-from"
            label="Custom"
            note="Give the steps, share and revert limit here."
            checked={kind === "custom"}
            disabled={picking}
            onCheck={() => setChosenKind("custom")}
          />
        </div>
      )}
      {/* Outside the choices, so that it is no part of their names. */}
      {listed.length > 0 &&
        (asks && !pickHeard ? (
          <p className="-mt-1 mb-3 text-xs text-ink-muted">Reading the flag's schedule template</p>
        ) : (
          rolloutSays && <p className="-mt-1 mb-3 text-xs text-ink-muted">{rolloutSays}</p>
        ))}
      {kind === "template" ? (
        <div className="mb-3">
          <div role="radiogroup" aria-label="Schedule template" className="flex flex-col gap-1.5">
            {/* The flag's own first, the one its rollout picks. */}
            {[...listed]
              .sort((a, b) => Number(b.name === ours) - Number(a.name === ours))
              .map((each) => (
                <Choice
                  key={each.name}
                  group="schedule-template"
                  label={each.name}
                  mark={each.name === ours ? "this flag's" : undefined}
                  note={`${ladder(each.steps)} · ${rule(each)}`}
                  checked={each.name === templateName}
                  disabled={picking}
                  onCheck={() => setTemplateName(each.name)}
                />
              ))}
          </div>
          <p className="mt-1 text-xs text-ink-muted">
            {scheduleTemplate ? "The schedule keeps these if the schedule template is edited later." : "Pick the schedule template it copies."}
          </p>
        </div>
      ) : (
        <PlanFields typed={plan} onChange={setPlan} />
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
        {(scheduleTemplate ? scheduleTemplate.steps.length : drafts.length) > 1 &&
          `Each later step is set without asking, once the wait before it is over and ${confirmedBy(confirmed)}. `}
        {reverts !== undefined && pausesOn(reverts)}
      </p>
    </ChangeDialog>
  );
}

const TEMPLATE_NAME = /^[A-Za-z0-9_-]+$/;

/** Creates a schedule template, or edits `scheduleTemplate`'s steps, share and revert limit. */
export function SaveScheduleTemplate(props: Context & { scheduleTemplate?: ScheduleTemplate }) {
  const { scheduleTemplate, project, csrf, onClose } = props;
  const [typed, setTyped] = useState("");
  const [plan, setPlan] = useState<Typed>(() =>
    scheduleTemplate
      ? {
          drafts: scheduleTemplate.steps.map(draftOf),
          share: String(scheduleTemplate.confirmed_percent),
          limit: scheduleTemplate.revert_limit === null ? "" : String(scheduleTemplate.revert_limit),
        }
      : EMPTY,
  );
  const name = scheduleTemplate?.name ?? typed.trim();
  const { steps, confirmed, reverts } = planOf(plan);
  const wrongName = name !== "" && !TEMPLATE_NAME.test(name) && "A name is ASCII letters, digits, - and _";
  return (
    <ChangeDialog
      title={scheduleTemplate ? `Edit the schedule template ${scheduleTemplate.name}` : "Create a schedule template"}
      project={project}
      onClose={onClose}
      className="w-[min(560px,94%)]"
      label={scheduleTemplate ? "Save" : "Create"}
      ready={name !== "" && !wrongName && steps !== undefined && confirmed !== undefined && reverts !== undefined}
      replaces={scheduleTemplate}
      change={() => {
        const body = { name, steps, confirmed_percent: confirmed, revert_limit: reverts };
        return scheduleTemplate ? act(project, csrf, "schedule-template-edit", body) : act(project, csrf, "schedule-template-create", body);
      }}
    >
      {!scheduleTemplate && (
        <Checked label="Name" wrong={wrongName}>
          {(invalid) => (
            <input
              {...invalid}
              data-start
              required
              autoComplete="off"
              spellCheck={false}
              className={field}
              value={typed}
              placeholder="standard"
              onChange={(event) => setTyped(event.target.value)}
            />
          )}
        </Checked>
      )}
      <PlanFields typed={plan} onChange={setPlan} />
      <p className="mt-2 text-xs text-ink-muted">
        {scheduleTemplate ? "A schedule created from it keeps the steps it was created with. " : "A new schedule can name it, and copies it. "}
        {reverts !== undefined && pausesOn(reverts)}
      </p>
    </ChangeDialog>
  );
}

export function RemoveScheduleTemplate({ scheduleTemplate, project, csrf, onClose }: Context & { scheduleTemplate: ScheduleTemplate }) {
  return (
    <ChangeDialog
      title={`Delete the schedule template ${scheduleTemplate.name}`}
      project={project}
      onClose={onClose}
      label="Delete"
      danger
      change={() => act(project, csrf, "schedule-template-delete", { name: scheduleTemplate.name })}
    >
      <p>A new schedule can no longer name it. A schedule created from it goes on with the steps it was created with.</p>
    </ChangeDialog>
  );
}

/** The parts of a schedule an edit replaces, and its state, which the dialog watches while it is open. */
const planOfSchedule = ({ state, step, steps, confirmed_percent, revert_limit, schedule_template }: Schedule) => ({
  state,
  step,
  steps,
  confirmed_percent,
  revert_limit,
  schedule_template,
});

/** Edits a running or paused schedule from its current step on (IOF-410). The steps taken and the
 * current step's percent are shown and kept; the current step's wait, the later steps, the share
 * that must confirm and the revert limit can change, or a schedule template's steps above the
 * current one take the later steps' place. The schedule templates are offered where the person
 * `reads` them. */
export function EditSchedule(props: Context & { schedule: Schedule; reads: boolean }) {
  const { schedule, project, csrf } = props;
  // The schedule as it is now: the edit names its step, and is refused once it has moved on.
  const listed = useQuery({
    queryKey: ["schedules", project],
    queryFn: () => answered(act<{ schedules: Schedule[] }>(project, csrf, "list", {})),
  });
  const last = listed.data?.schedules.find(({ flag, group }) => flag === schedule.flag && group === schedule.group) ?? schedule;
  const [from, setFrom] = useState(schedule);
  const [times, setTimes] = useState(0);
  return (
    <EditForm
      key={times}
      {...props}
      schedule={from}
      last={last}
      onReload={() => {
        setFrom(last);
        setTimes(times + 1);
      }}
    />
  );
}

function EditForm(props: Context & { schedule: Schedule; last: Schedule; reads: boolean; onReload: () => void }) {
  const { schedule, last, reads, onReload, project, csrf, onClose } = props;
  const { flag, group, step, steps: held, state } = schedule;
  const current = held[step - 1]!;
  const [wait, setWait] = useState<Draft>(() => draftOf(current));
  const [plan, setPlan] = useState<Typed>(() => ({
    drafts: held.slice(step).map(draftOf),
    share: String(schedule.confirmed_percent),
    limit: schedule.revert_limit === null ? "" : String(schedule.revert_limit),
  }));
  const [templateName, setTemplateName] = useState("");
  // An edit starts from the schedule's own plan, as Custom, until the person picks otherwise.
  const [kind, setKind] = useState<"template" | "custom">("custom");
  const scheduleTemplates = useQuery({ ...scheduleTemplatesQuery(project, csrf, reads), refetchInterval: false });
  const listed = scheduleTemplates.data?.schedule_templates ?? [];
  const fromTemplate = kind === "template" && listed.length > 0;
  const scheduleTemplate = fromTemplate ? listed.find(({ name }) => name === templateName) : undefined;
  const own = planOf(plan);
  const waited = stepOf({ ...wait, percent: String(current.percent) });
  const later = scheduleTemplate ? above(scheduleTemplate, current.percent) : fromTemplate ? undefined : own.steps;
  // A schedule template keeps the current step as it is.
  const kept = fromTemplate ? current : waited;
  const steps = kept && later ? [...held.slice(0, step - 1), kept, ...later] : undefined;
  const confirmed = scheduleTemplate ? scheduleTemplate.confirmed_percent : fromTemplate ? undefined : own.confirmed;
  const reverts = scheduleTemplate ? scheduleTemplate.revert_limit : fromTemplate ? undefined : own.reverts;
  const nothingAbove = scheduleTemplate !== undefined && later?.length === 0;
  const lowers = steps ? lowering(steps, step) : [];
  return (
    <ChangeDialog
      title={`Edit the schedule of ${flag}`}
      project={project}
      onClose={onClose}
      className="w-[min(560px,94%)]"
      label="Save"
      ready={steps !== undefined && !nothingAbove && confirmed !== undefined && reverts !== undefined}
      refused={
        nothingAbove
          ? `The schedule template ${scheduleTemplate.name} has no step above the current step's ${current.percent}%, so it gives no later step.`
          : scheduleTemplates.error?.message
      }
      replaces={planOfSchedule(last)}
      onReload={onReload}
      change={() => {
        const target = { flag, step, ...(group === null ? {} : { group }) };
        const body: Edit = scheduleTemplate
          ? { ...target, schedule_template: scheduleTemplate.name }
          : { ...target, steps: steps!, confirmed_percent: confirmed!, ...(reverts === null || reverts === undefined ? {} : { revert_limit: reverts }) };
        return act(project, csrf, "edit", body);
      }}
    >
      <p className="mb-1 font-medium">
        For {targetOf(group)}, at {placeOf(schedule)}
      </p>
      <p className="mb-3">
        It sets nothing now, and {state === "running" ? "goes on running" : "stays paused"}. The steps taken and the current step's share stay as they are.
      </p>
      <ol aria-label="Steps taken and the current one" className="mb-3 flex flex-col gap-1">
        {held.slice(0, step - 1).map(({ percent, wait_seconds: seconds }, at) => (
          <li key={at} className="flex items-center gap-1.5 text-ink-muted">
            <span aria-hidden="true" className="w-4 text-xs tabular-nums">
              {at + 1}
            </span>
            Step {at + 1}: {percent}%, then waited {duration(seconds)}. Taken.
          </li>
        ))}
        <li>
          <div role="group" aria-label={`Step ${step}, the current one`} className="flex flex-wrap items-center gap-1.5">
            <span aria-hidden="true" className="w-4 text-xs text-ink-muted tabular-nums">
              {step}
            </span>
            <span className="font-medium">{current.percent}%</span>
            {fromTemplate ? (
              <span className="text-ink-muted">then waits {duration(current.wait_seconds)}, as it does now</span>
            ) : (
              <>
                <span className="text-ink-muted">then wait</span>
                <input
                  type="number"
                  min={0}
                  aria-label="Wait"
                  className={cn(inline, "w-20")}
                  value={wait.wait}
                  onChange={(event) => setWait({ ...wait, wait: event.target.value })}
                />
                <select aria-label="Unit" className={inline} value={wait.unit} onChange={(event) => setWait({ ...wait, unit: event.target.value as Unit })}>
                  {Object.keys(UNITS).map((unit) => (
                    <option key={unit} value={unit}>
                      {unit}
                    </option>
                  ))}
                </select>
              </>
            )}
          </div>
        </li>
      </ol>
      {!fromTemplate && (
        <p className="mb-3 text-xs text-ink-muted">
          {state === "running"
            ? "The time the current step has waited counts toward its wait."
            : "The current step's wait starts again when the schedule resumes."}
        </p>
      )}
      {listed.length > 0 && (
        <div role="radiogroup" aria-label="Later steps from" className="mb-3 grid grid-cols-2 gap-2.5">
          <Choice
            group="later-steps-from"
            label="From a schedule template"
            note={`Copy a schedule template's steps above ${current.percent}%, share and revert limit.`}
            checked={fromTemplate}
            disabled={false}
            onCheck={() => setKind("template")}
          />
          <Choice
            group="later-steps-from"
            label="Custom"
            note="Give the later steps, share and revert limit here."
            checked={!fromTemplate}
            disabled={false}
            onCheck={() => setKind("custom")}
          />
        </div>
      )}
      {fromTemplate ? (
        <div className="mb-3">
          <div role="radiogroup" aria-label="Schedule template" className="flex flex-col gap-1.5">
            {listed.map((each) => {
              const taken = above(each, current.percent);
              return (
                <Choice
                  key={each.name}
                  group="schedule-template"
                  label={each.name}
                  note={`${taken.length > 0 ? `Later steps: ${ladder(taken)}` : `No step above ${current.percent}%`} · ${rule(each)}`}
                  checked={each.name === templateName}
                  disabled={false}
                  onCheck={() => setTemplateName(each.name)}
                />
              );
            })}
          </div>
          <p className="mt-1 text-xs text-ink-muted">
            {scheduleTemplate
              ? `Its steps at or below ${current.percent}% are left out, and the current step keeps its wait.`
              : "Pick the schedule template whose later steps it copies."}
          </p>
        </div>
      ) : (
        <PlanFields typed={plan} onChange={setPlan} first={step + 1} fewest={0} legend="Later steps" />
      )}
      <div className="flex min-h-5 flex-col gap-1" aria-live="polite">
        {steps &&
          lowers.map((number) => (
            <p key={number} className="text-warn">
              Step {number} sets {steps[number - 1]!.percent}%, below the {current.percent}% of the current step, so devices that have the flag on lose it when
              it is taken.
            </p>
          ))}
      </div>
      <p className="mt-2 text-xs text-ink-muted">
        {steps && steps.length > step && `Each later step is set without asking, once the wait before it is over and ${confirmedBy(confirmed)}. `}
        {steps && steps.length === step && `It is done once the current step's wait is over and ${confirmedBy(confirmed)}. `}
        {reverts !== undefined && pausesOn(reverts)}
      </p>
    </ChangeDialog>
  );
}
