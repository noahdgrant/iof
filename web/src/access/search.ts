/** What the URL asks of the lists of people and of keys, and the API queries for them
 * (IOF-318). The page has both, so the keys' names in the URL start with `keys_`. */
import { one, PAGE_SIZE, text, type ListSearch } from "../lib/search.ts";

const PEOPLE_SORTS = ["name", "-name", "last_sign_in", "-last_sign_in"] as const;
const KEY_SORTS = ["name", "-name", "created_at", "-created_at"] as const;

export interface PeopleSearch extends ListSearch {
  sort?: (typeof PEOPLE_SORTS)[number];
}

export interface KeysSearch extends ListSearch {
  sort?: (typeof KEY_SORTS)[number];
}

const common = (given: Record<string, unknown>) => ({ project: text(given.project), q: text(given.q), cursor: text(given.cursor) });

export const peopleSearch = (given: Record<string, unknown>): PeopleSearch => ({ ...common(given), sort: one(PEOPLE_SORTS, given.sort) });
export const keysSearch = (given: Record<string, unknown>): KeysSearch => ({ ...common(given), sort: one(KEY_SORTS, given.sort) });

/** The query of `GET /v1/people`, which left to itself sorts by ID. */
export const peopleQuery = ({ q, sort = "name", cursor }: PeopleSearch) => ({ limit: PAGE_SIZE, q, sort, cursor });
/** The query of `GET /v1/keys` for the live ones. */
export const keysQuery = ({ q, sort = "name", cursor }: KeysSearch) => ({ limit: PAGE_SIZE, q, sort, cursor, revoked: "false" as const });
