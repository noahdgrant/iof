/** What the flag list's URL asks for, and the API query for it (IOF-318). */
import { one, PAGE_SIZE, text, type ListSearch } from "../lib/search.ts";

/** The flags listed when the URL names others than the active ones. */
export const SHOWN = ["kept", "dropped", "all"] as const;
export const SORTS = ["name", "-name", "state", "-state"] as const;
export type Sort = (typeof SORTS)[number];

export interface FlagsSearch extends ListSearch {
  show?: (typeof SHOWN)[number];
  /** The disabled flags, active or closed. */
  disabled?: "true";
  /** The frozen flags. */
  frozen?: "true";
  owner?: string;
  sort?: Sort;
}

/** The URL's query, less what the API would refuse. */
export function flagsSearch(given: Record<string, unknown>): FlagsSearch {
  const owner = text(given.owner);
  return {
    project: text(given.project),
    q: text(given.q),
    show: one(SHOWN, given.show),
    disabled: one(["true"], given.disabled),
    frozen: one(["true"], given.frozen),
    owner: owner !== undefined && /^(key|person|team|plugin):\d+$/.test(owner) ? owner : undefined,
    sort: one(SORTS, given.sort),
    cursor: text(given.cursor),
  };
}

/** The query of `GET /v1/flags` for the page the URL asks for. Closed flags stay on
 * record, so with nothing asked for it is the active ones. */
export function flagsQuery({ q, show, disabled, frozen, owner, sort, cursor }: FlagsSearch) {
  const state = disabled || frozen || show === "all" ? undefined : (show ?? ("active" as const));
  return { limit: PAGE_SIZE, q, state, disabled, frozen, owner, sort, cursor };
}
