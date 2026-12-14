/** What the change log's URL asks for, and the API query for it (IOF-318). */
import { one, PAGE_SIZE, text, type ListSearch } from "../lib/search.ts";
import { ACTIONS, type Action } from "./words.ts";

export interface LogSearch extends ListSearch {
  flag?: string;
  /** The name of who made the change. */
  by?: string;
  action?: Action;
  sort?: (typeof SORTS)[number];
}

const SORTS = ["id", "-id"] as const;

/** The newest first, where the URL names no order. */
export const UNSORTED = "-id";

export const logSearch = (given: Record<string, unknown>): LogSearch => ({
  project: text(given.project),
  q: text(given.q),
  flag: text(given.flag),
  by: text(given.by),
  action: one(Object.keys(ACTIONS) as Action[], given.action),
  sort: one(SORTS, given.sort),
  cursor: text(given.cursor),
});

export const logQuery = ({ q, flag, by, action, sort, cursor }: LogSearch) => ({
  limit: PAGE_SIZE,
  q,
  flag,
  by,
  action,
  sort: sort ?? UNSORTED,
  cursor,
});
