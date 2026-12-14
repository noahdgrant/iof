/** What the flag list's URL asks for, and the API query for it (IOF-318). */
import { serverState } from "./lifecycle.ts";

/** The rows of a page. Only this many are loaded, however many flags there are. */
export const PAGE_SIZE = 50;

/** The flags listed when the URL names others than the active ones. */
export const SHOWN = ["kept", "dropped", "all"] as const;
export const SORTS = ["name", "-name", "state", "-state"] as const;
export type Sort = (typeof SORTS)[number];

export interface FlagsSearch {
  project?: string;
  q?: string;
  show?: (typeof SHOWN)[number];
  /** The disabled flags, active or closed. */
  disabled?: "true";
  owner?: string;
  sort?: Sort;
  cursor?: string;
}

const one = <T extends string>(values: readonly T[], given: unknown): T | undefined =>
  values.find((value) => value === given);

const text = (given: unknown) => (typeof given === "string" && given !== "" ? given : undefined);

/** The URL's query, less what the API would refuse. */
export function flagsSearch(given: Record<string, unknown>): FlagsSearch {
  const owner = text(given.owner);
  return {
    project: text(given.project),
    q: text(given.q),
    show: one(SHOWN, given.show),
    disabled: one(["true"], given.disabled),
    owner: owner !== undefined && /^(key|person|team|plugin):\d+$/.test(owner) ? owner : undefined,
    sort: one(SORTS, given.sort),
    cursor: text(given.cursor),
  };
}

/** The query of `GET /v1/flags` for the page the URL asks for. Flags are never deleted,
 * so with nothing asked for it is the active ones. */
export function flagsQuery({ q, show, disabled, owner, sort, cursor }: FlagsSearch) {
  const state = disabled || show === "all" ? undefined : serverState(show ?? "active");
  return { limit: PAGE_SIZE, q, state, killed: disabled, owner, sort, cursor };
}

/** The sort a press on a column's heading asks for. */
export function sortedBy(sort: Sort | undefined, column: "name" | "state"): Sort {
  return (sort ?? "name") === column ? `-${column}` : column;
}
