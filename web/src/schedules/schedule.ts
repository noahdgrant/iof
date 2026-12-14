/** A rollout schedule, as the rollout schedules plugin answers it, in words
 * (design/rollout-schedules.md, "A schedule"). */
import { operator } from "../api/client.ts";
import type { Call } from "../components/dialog.tsx";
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
  started_by: string;
}

/** What `start` takes. */
export interface Start {
  flag: string;
  group?: string;
  steps: Step[];
  confirmed_percent: number;
  revert_limit?: number;
}

/** Calls an action of the plugin. The API's document leaves what each takes and answers to
 * the plugin, so the types here are the plugin's. */
export const act = <Answer = unknown>(
  project: string | undefined,
  csrf: string,
  action: "start" | "pause" | "resume" | "stop" | "list",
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

/** Seconds in the largest unit that keeps them whole: `90 minutes`, `2 days`. */
export function duration(seconds: number): string {
  const units = Object.entries(UNITS).reverse() as [Unit, number][];
  const [unit, size] = units.find(([, each]) => seconds > 0 && seconds % each === 0) ?? ["seconds", 1];
  const amount = seconds / size;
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

export const targetOf = (group: string | null | undefined) => (group ? `the group ${group}` : "all devices");

/** A step as its form holds it. */
export interface Draft {
  percent: string;
  wait: string;
  unit: Unit;
}

const whole = (typed: string) => (/^\d+$/.test(typed.trim()) ? Number(typed) : undefined);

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

/** What a step reaches once it is made. */
export const reachWords = (within: number | undefined | null, devices: number, percent: number) =>
  `${count(within ?? (percent >= 100 ? devices : 0))} of ${count(devices)} ${devicesWord(devices)}`;
