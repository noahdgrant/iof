/** What counts as stale. IoF sets no default, so the person says, in the URL, and this
 * browser keeps what they last said for each project (IOF-267). */
import type { components } from "../api/schema";
import { one, text } from "../lib/search.ts";

export type StaleFlag = components["schemas"]["StaleFlags"]["flags"][number];

/** Each criterion by its name in the URL. All but the last are whole numbers, kept here as
 * they were given, so that the page can say what is wrong with one that is not. */
export const CRITERIA = ["active", "kept", "dropped", "least", "most", "version"] as const;
export type Criterion = (typeof CRITERIA)[number];

export interface StaleSearch extends Partial<Record<Criterion, string>> {
  project?: string;
  /** Whether to list the flags that meet no criterion too, with the stale ones. */
  show?: "all";
}

export function staleSearch(given: Record<string, unknown>): StaleSearch {
  return {
    project: text(given.project),
    active: text(given.active),
    kept: text(given.kept),
    dropped: text(given.dropped),
    least: text(given.least),
    most: text(given.most),
    version: text(given.version),
    show: one(["all"], given.show),
  };
}

/** What is wrong with the value given for a criterion, if anything. */
export function wrong(name: Criterion, value: string | undefined): string | undefined {
  if (name === "version" || value === undefined) return undefined;
  const share = name === "least" || name === "most";
  if (/^\d+$/.test(value) && !(share && Number(value) > 100)) return undefined;
  return `“${value}” is not a whole number${share ? " from 0 to 100" : ""}.`;
}

export const isDefined = (search: StaleSearch) => CRITERIA.some((name) => search[name] !== undefined);

/** Where this browser keeps the criteria last given in `project`, or in the default one, which
 * may be renamed, where it is undefined. */
const kept = (project: string | undefined) => (project === undefined ? "iof-stale-criteria" : `iof-stale-criteria:${project}`);

/** The criteria last given in `project`, if any were. */
export function recalled(storage: Pick<Storage, "getItem">, project: string | undefined): StaleSearch | undefined {
  let stored: unknown;
  try {
    stored = JSON.parse(storage.getItem(kept(project)) ?? "null");
  } catch {
    return undefined;
  }
  if (typeof stored !== "object" || stored === null) return undefined;
  const criteria = { ...staleSearch(stored as Record<string, unknown>), project: undefined, show: undefined };
  return isDefined(criteria) ? criteria : undefined;
}

/** Keeps the criteria of `search` for its project, or forgets them where it has none. */
export function keep(storage: Pick<Storage, "setItem" | "removeItem">, search: StaleSearch) {
  const criteria = Object.fromEntries(CRITERIA.filter((name) => search[name] !== undefined).map((name) => [name, search[name]]));
  if (isDefined(search)) storage.setItem(kept(search.project), JSON.stringify(criteria));
  else storage.removeItem(kept(search.project));
}

const number = (value: string | undefined) => (value === undefined ? undefined : Number(value));

/** The query of `GET /v1/stale-flags`. */
export const staleQuery = ({ active, kept, dropped, least, most, version }: StaleSearch) => ({
  active_days: number(active),
  kept_days: number(kept),
  dropped_days: number(dropped),
  on_at_least: number(least),
  on_at_most: number(most),
  not_declared_from: version,
});

/** Why the flag is stale, a reason for each criterion it meets. */
export const reasons = (flag: StaleFlag, search: StaleSearch): string[] =>
  flag.stale.map((met) => {
    if (met === "age") {
      const state = flag.state;
      return `${state === "active" ? "Active" : "Closed"} ${search[state]} days or more`;
    }
    if (met === "on_at_least") return `On at least ${search.least}%`;
    if (met === "on_at_most") return `On at most ${search.most}%`;
    return `Not in ${search.version} or later`;
  });

/** The firmware versions that declare the flag, the one on the most devices first. */
export const versionsOf = ({ versions }: StaleFlag) =>
  [...versions]
    .sort((a, b) => b.devices - a.devices)
    .map(({ firmware_version: version, devices }) => `${version ?? "unknown"} (${devices})`)
    .join(", ");
