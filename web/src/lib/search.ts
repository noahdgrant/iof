/** What a list's URL asks for, as every list reads it (IOF-318). */

/** The rows of a page. Only this many are loaded, however many there are. */
export const PAGE_SIZE = 50;

/** What every list's URL may ask for. A list adds its own filters to these. */
export interface ListSearch {
  project?: string;
  q?: string;
  sort?: string;
  cursor?: string;
}

export const text = (given: unknown) => (typeof given === "string" && given !== "" ? given : undefined);

/** `given` where it is one of `values`, so that the URL asks for nothing the API refuses. */
export const one = <T extends string>(values: readonly T[], given: unknown): T | undefined =>
  values.find((value) => value === given);

/** The sort a press on a column's heading asks for: the other way round for the column the
 * list is sorted by. `unsorted` is the order of a URL that names none. */
export const sortedBy = <Column extends string>(sort: string | undefined, column: Column, unsorted: string): Column | `-${Column}` =>
  (sort ?? unsorted) === column ? `-${column}` : column;

/** Which way round `column` sorts the list, as `aria-sort` says it. */
export function direction(sort: string | undefined, column: string, unsorted: string): "ascending" | "descending" | undefined {
  const current = sort ?? unsorted;
  if (current === column) return "ascending";
  return current === `-${column}` ? "descending" : undefined;
}
