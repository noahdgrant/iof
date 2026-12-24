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

/** The values of a filter that takes several, each once, or nothing where there is none. The
 * URL gives one alone as text. */
export function texts(given: unknown): string[] | undefined {
  const values = (Array.isArray(given) ? given : [given]).map(text).filter((value) => value !== undefined);
  return values.length > 0 ? [...new Set(values)] : undefined;
}

/** `given` where it is one of `values`, so that the URL asks for nothing the API refuses. */
export const one = <T extends string>(values: readonly T[], given: unknown): T | undefined => values.find((value) => value === given);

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

/** What the URL asks of the list whose names in it start with `prefix`, by their plain
 * names. The project is the page's, so it is every list's. */
export function own(prefix: string | undefined, url: Record<string, unknown>): Record<string, unknown> {
  if (prefix === undefined) return url;
  const start = `${prefix}_`;
  const named = Object.entries(url).filter(([name]) => name.startsWith(start));
  return { ...Object.fromEntries(named.map(([name, value]) => [name.slice(start.length), value])), project: url.project };
}

/** The URL's query once the list asks for `changes`. What it asks of another list on the
 * page stays. */
export function asking<Search extends ListSearch>(
  read: (given: Record<string, unknown>) => Search,
  prefix: string | undefined,
  url: Record<string, unknown>,
  changes: Partial<ListSearch>,
): Record<string, unknown> {
  const { project, ...rest } = { ...read(own(prefix, url)), ...changes };
  const named = Object.entries(rest).map(([name, value]) => [prefix === undefined ? name : `${prefix}_${name}`, value]);
  return { ...url, project, ...Object.fromEntries(named) };
}
