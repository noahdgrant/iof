/** A rollout schedule, as the rollout schedules plugin answers it, in words
 * (design/rollout-schedules.md, "A schedule"). */
import { operator } from "../api/client.ts";
import type { Call } from "../components/dialog.tsx";
import type { Flag } from "../flags/describe.ts";
import { percentOf } from "../flags/dialogs.tsx";
import { count, devicesWord } from "../lib/count.ts";

/** A step: the share it sets, and how long it waits before the next. */
export interface Step {
  percent: number;
  wait_seconds: number;
}

export interface Schedule {
  flag: string;
  /** The group it is for, or null for all devices. */
  group: string | null;
  state: "running" | "paused" | "stopped" | "done";
  /** The step now applied, the first being 1. */
  step: number;
  steps: Step[];
  percent: number;
  confirmed_percent: number;
  revert_limit: number | null;
  /** When the step was applied, or the schedule resumed. */
  since: number;
  /** Why it is paused, stopped or done. */
  reason: string;
  /** Why a running one waits. */
  waiting: string;
  created_by: string;
  /** The schedule template its steps were copied from when it was created, if any. */
  schedule_template: string | null;
}

/** A named set of steps, share and revert limit that a new schedule copies. */
export interface ScheduleTemplate {
  name: string;
  steps: Step[];
  confirmed_percent: number;
  revert_limit: number | null;
  /** The flag templates whose rollout names it, as `schedule-template-list` answers it. */
  chosen_in?: string[];
}

/** The schedule template a create of a flag with neither steps nor a schedule template
 * copies, as `schedule-template-for` answers it from the flag's rollout: the schedule template
 * or why there is none. */
export interface ScheduleTemplateFor {
  schedule_template: ScheduleTemplate | null;
  reason: string | null;
}

/** What `create` takes: steps of its own, or a schedule template's. */
export type Create = { flag: string; group?: string } & ({ steps: Step[]; confirmed_percent: number; revert_limit?: number } | { schedule_template: string });

/** What `edit` takes: the step it was made at, which it is refused once the schedule has left,
 * and every step by hand, or a schedule template whose steps above the current one it copies. */
export type Edit = { flag: string; group?: string; step: number } & (
  { steps: Step[]; confirmed_percent: number; revert_limit?: number } | { schedule_template: string }
);

/** The steps of a schedule template an edit at a step setting `percent` copies: those above it. */
export const above = ({ steps }: Pick<ScheduleTemplate, "steps">, percent: number) => steps.filter((step) => step.percent > percent);

/** The numbers of the steps after `step` that set less than it does, each of which lowers the
 * share when it is taken. */
export const lowering = (steps: Step[], step: number) =>
  steps.flatMap(({ percent }, at) => (at >= step && percent < (steps[step - 1]?.percent ?? 0) ? [at + 1] : []));

/** Calls an action of the plugin. The API's document leaves what each takes and answers to
 * the plugin, so the types here are the plugin's. */
export const act = <Answer = unknown>(
  project: string | undefined,
  csrf: string,
  action:
    | "create"
    | "edit"
    | "pause"
    | "resume"
    | "stop"
    | "list"
    | "schedule-template-list"
    | "schedule-template-create"
    | "schedule-template-edit"
    | "schedule-template-delete"
    | "schedule-template-for",
  body: object,
) =>
  operator(project).POST("/v1/plugins/{name}/actions/{action}", {
    params: { path: { name: "rollout-schedules", action } },
    headers: { "X-IoF-CSRF": csrf },
    body: body as Record<string, never>,
  }) as ReturnType<Call<Answer>>;

export const STATES = {
  running: { words: "Running", kind: "good" },
  paused: { words: "Paused", kind: "warn" },
  stopped: { words: "Stopped", kind: "neutral" },
  done: { words: "Done", kind: "neutral" },
} as const;

export const isLive = ({ state }: Schedule) => state === "running" || state === "paused";

/** Those that still move or can, then those that are over. Each part keeps its order. */
export const liveFirst = (schedules: Schedule[]) => [...schedules.filter(isLive), ...schedules.filter((each) => !isLive(each))];

export const UNITS = { seconds: 1, minutes: 60, hours: 3600, days: 86400 } as const;
export type Unit = keyof typeof UNITS;

/** The largest unit that keeps the seconds whole, and how many of it they are. */
function inUnits(seconds: number): [number, Unit] {
  const units = Object.entries(UNITS).reverse() as [Unit, number][];
  const [unit, size] = units.find(([, each]) => seconds > 0 && seconds % each === 0) ?? ["seconds", 1];
  return [seconds / size, unit];
}

/** Seconds in the largest unit that keeps them whole: `90 minutes`, `2 days`. */
export function duration(seconds: number): string {
  const [amount, unit] = inUnits(seconds);
  return `${count(amount)} ${amount === 1 ? unit.slice(0, -1) : unit}`;
}

/** How much is left, rounded up in the largest unit that fits twice, so that an hour over
 * a day is 25 hours and not two days. */
function left(seconds: number): string {
  const units = Object.entries(UNITS).reverse() as [Unit, number][];
  const size = units.find(([, each]) => seconds >= 2 * each)?.[1] ?? 1;
  return duration(Math.ceil(seconds / size) * size);
}

/** Why the schedule is where it is. The plugin looks at one only now and then, so what is
 * left of a step's wait is worked out here. */
export function why({ state, reason, waiting, since, step, steps }: Schedule, now = Date.now()): string {
  const rest = since / 1000 + (steps[step - 1]?.wait_seconds ?? 0) - now / 1000;
  if (state === "running" && rest > 0) return `Waits another ${left(rest)}`;
  const said = (state === "running" ? waiting : reason) || "Looking at the step's devices";
  return said[0]!.toUpperCase() + said.slice(1);
}

/** What each step needs before the next, in one line. */
export const rule = ({ confirmed_percent: share, revert_limit: limit }: Pick<Schedule, "confirmed_percent" | "revert_limit">) =>
  `${share}% must confirm · ${limit === null ? "no revert limit" : `pauses past ${count(limit)} ${limit === 1 ? "revert" : "reverts"}`}`;

/** A schedule template's steps in one line: `10% for 1 day, then 50% for 1 day, then 100%`. */
export const ladder = (steps: Step[]) =>
  steps
    .map(({ percent, wait_seconds: wait }, at) => (at === steps.length - 1 && wait === 0 ? `${percent}%` : `${percent}% for ${duration(wait)}`))
    .join(", then ");

export const targetOf = (group: string | null | undefined) => (group ? `the group ${group}` : "all devices");

/** A step as its form holds it. */
export interface Draft {
  percent: string;
  wait: string;
  unit: Unit;
}

const whole = (typed: string) => (/^\d+$/.test(typed.trim()) ? Number(typed) : undefined);

/** A step as its form shows it, the wait in the largest unit that keeps it whole. */
export function draftOf({ percent, wait_seconds: wait }: Step): Draft {
  const [amount, unit] = inUnits(wait);
  return { percent: String(percent), wait: String(amount), unit };
}

/** The step a form holds, or nothing while a part is missing or out of range. */
export function stepOf({ percent, wait, unit }: Draft): Step | undefined {
  const [share, amount] = [whole(percent), whole(wait)];
  return share === undefined || share > 100 || amount === undefined ? undefined : { percent: share, wait_seconds: amount * UNITS[unit] };
}

/** A share of 100, or nothing while it is missing or out of range. */
export function shareOf(typed: string): number | undefined {
  const share = whole(typed);
  return share !== undefined && share <= 100 ? share : undefined;
}

/** A number of devices: none where the box is empty, and nothing where it holds no number. */
export const limitOf = (typed: string): number | null | undefined => (typed.trim() === "" ? null : whole(typed));

type Set = Pick<Flag, "settings">;

/** Where a schedule sets a flag: the setting there now, in words. */
export function settingNow({ settings }: Set, group: string | undefined): string {
  const { all_devices: all } = settings;
  const own = group ? settings.groups[group] : all;
  const target = targetOf(group);
  if (own) return `It is set to ${own} for ${target} now.`;
  return `It has no setting for ${target} now${group && all ? `, so the one for all devices, ${all}, decides` : ""}.`;
}

/** The share a flag is on for now where a schedule sets it, as its settings have it. */
export const shareNow = ({ settings }: Set, group: string | undefined) => percentOf((group ? settings.groups[group] : undefined) ?? settings.all_devices);

/** Why no schedule can be created for the flag, if none can. */
export function barred({ name, state, disabled, frozen }: Pick<Flag, "name" | "state" | "disabled" | "frozen">): string | undefined {
  if (state !== "active") return `${name} is closed, so no schedule can be created.`;
  if (disabled) return `${name} is disabled, so no schedule can be created. Enable it first.`;
  return frozen ? `${name} is frozen, so no schedule can be created. Unfreeze it first.` : undefined;
}

/** What lets a schedule take its next step, where `share` percent of the devices must confirm. */
export const confirmedBy = (share: number | undefined) => `${share === undefined ? "enough" : `${share}%`} of the devices it is on for have confirmed the flag`;

/** Whether reverts pause a schedule with this limit, in words. */
export const pausesOn = (limit: number | null) =>
  limit === null
    ? "With no revert limit, it never pauses itself because devices revert the flag."
    : `It pauses itself once more than ${count(limit)} ${devicesWord(limit)} ${limit === 1 ? "has" : "have"} reverted the flag.`;

/** The step a schedule is at: `step 2 of 4 (50%)`. */
export const placeOf = ({ step, steps, percent }: Pick<Schedule, "step" | "steps" | "percent">) => `step ${step} of ${steps.length} (${percent}%)`;

/** What resuming a schedule leads to. */
export function resumes({ step, steps, confirmed_percent: share }: Pick<Schedule, "step" | "steps" | "confirmed_percent">): string {
  const [current, next] = steps.slice(step - 1);
  const after = next ? `Its next step then sets ${next.percent}%, once ${confirmedBy(share)}.` : "It is at its last step, so it sets nothing more.";
  return `It goes on from the flag as it is now. It sets nothing now, and waits its step's time again: ${duration(current?.wait_seconds ?? 0)}. ${after}`;
}
