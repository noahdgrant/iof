/** What the group list's URL asks for, and the API query for it (IOF-318). */
import { one, PAGE_SIZE, text, type ListSearch } from "../lib/search.ts";

export interface GroupsSearch extends ListSearch {
  sort?: "name" | "-name" | "created_at" | "-created_at";
}

/** The URL's query, less what the API would refuse. */
export const groupsSearch = (given: Record<string, unknown>): GroupsSearch => ({
  project: text(given.project),
  q: text(given.q),
  sort: one(["name", "-name", "created_at", "-created_at"], given.sort),
  cursor: text(given.cursor),
});

/** The query of `GET /v1/groups` for the page the URL asks for. */
export const groupsQuery = ({ q, sort, cursor }: GroupsSearch) => ({ limit: PAGE_SIZE, q, sort, cursor });
