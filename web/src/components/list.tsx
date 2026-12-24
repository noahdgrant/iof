/** A list searched, filtered, sorted and paged by the server, whose URL holds what it shows
 * (IOF-318). A page gives `useList` its URL's reader, reads a page of the API with
 * `list.search`, and draws `ListFilters` and `ListTable`. */
import { useNavigate, useRouterState, useSearch } from "@tanstack/react-router";
import { tableFeatures, useTable, type ColumnDef, type ColumnDefTemplate } from "@tanstack/react-table";
import { Fragment, useState, type ReactNode } from "react";

import { count } from "../lib/count.ts";
import { cn } from "../lib/cn.ts";
import { BELOW_ROW, SEARCHES } from "../lib/moving.ts";
import { asking, direction, own, sortedBy, type ListSearch } from "../lib/search.ts";
import { useTyped } from "../lib/typed.ts";
import { Combobox } from "./combobox.tsx";
import { inline } from "./form.tsx";
import { Button } from "./ui/button.tsx";
import { Table, TableCell, TableHead } from "./ui/table.tsx";

const NO_TRAIL: string[] = [];

/** The state of a list, held by the URL: what it shows, and the ways to ask for another. On
 * a page of several lists all but one take a `prefix`, such as "keys", which starts their
 * names in the URL: `keys_q`, `keys_sort`. */
export function useList<Search extends ListSearch>(read: (given: Record<string, unknown>) => Search, prefix?: string) {
  const search = read(own(prefix, useSearch({ strict: false })));
  const navigate = useNavigate();
  // The cursors of the pages before this one, so Previous can go back to them.
  const trail = useRouterState({ select: (state) => state.location.state.trails?.[prefix ?? ""] ?? NO_TRAIL });

  /** Makes `change` to what the URL asks for when this runs, not when the caller rendered:
   * a search still waiting must keep a filter picked after it was typed. */
  const change = (changes: Partial<ListSearch>, options: { replace?: boolean; trail?: string[] } = {}) =>
    void navigate({
      to: ".",
      search: (current: Record<string, unknown>) => asking(read, prefix, current, changes),
      replace: options.replace,
      state: (state) => ({ ...state, trails: { ...state.trails, [prefix ?? ""]: options.trail ?? NO_TRAIL } }),
    });
  /** Asks for another list, which starts at its first page. */
  const ask = (changes: Partial<Search>, replace = false) => change({ cursor: undefined, ...changes }, { replace });

  const [typed, setTyped] = useTyped(search.q, (q) => change({ cursor: undefined, q }, { replace: true }));

  return {
    search,
    ask,
    sortBy: (sort: string) => change({ cursor: undefined, sort }),
    typed,
    setTyped,
    /** Whether Previous leads to the first page, for want of the one before. */
    unknownBefore: search.cursor !== undefined && trail.length === 0,
    previous: () => change({ cursor: trail.at(-1) || undefined }, { trail: trail.slice(0, -1) }),
    next: (cursor: string) => change({ cursor }, { trail: [...trail, search.cursor ?? ""] }),
  };
}

export type List<Search extends ListSearch> = ReturnType<typeof useList<Search>>;

/** The part of a list its box and table need, whatever its filters. */
type Shown = Omit<List<ListSearch>, "ask">;

/** The search box, and beside it the list's own filters, which take `inline`. */
export function ListFilters({ list, find, children }: { list: Pick<Shown, "typed" | "setTyped">; find: string; children?: ReactNode }) {
  return (
    <form role="search" aria-label={find} className="flex flex-wrap gap-2" onSubmit={(event) => event.preventDefault()}>
      <input
        {...SEARCHES}
        type="search"
        aria-label="Search"
        placeholder={find}
        className={cn(inline, "min-w-0 flex-[1_1_11rem]")}
        value={list.typed}
        onChange={(event) => list.setTyped(event.target.value)}
      />
      {children}
    </form>
  );
}

/** A filter in force that has no box of its own to show it: its words, and a press that
 * clears it. */
export function FilterChip({ words, children, onClear }: { words: string; children: ReactNode; onClear: () => void }) {
  return (
    <span className="inline-flex min-h-8 max-w-72 items-center gap-1 rounded-full border border-outline bg-surface-muted pr-1 pl-3 text-xs">
      <span className="truncate" title={words}>
        {children}
      </span>
      <button
        type="button"
        aria-label={`Clear the filter ${words}`}
        title="Clear the filter"
        onClick={(event) => {
          // The chip goes, so the focus goes to the search box beside it.
          event.currentTarget.closest("form")?.querySelector("input")?.focus();
          onClear();
        }}
        className="grid size-6 shrink-0 cursor-pointer place-items-center rounded-full text-ink-muted hover:bg-surface hover:text-ink"
      >
        <span aria-hidden="true">×</span>
      </button>
    </span>
  );
}

/** A filter of one exact value, typed or picked from `suggestions`. It is asked for once
 * the person is done: at Enter, on leaving the box, or on picking a suggestion. */
export function FilterBox(props: {
  label: string;
  placeholder: string;
  value: string | undefined;
  suggestions?: string[];
  /** Hears what is typed, for suggestions that depend on it. */
  onType?: (typed: string) => void;
  onPick: (value: string | undefined) => void;
  /** Whether each value picked is one more, which the page shows elsewhere: the box is then
   * emptied for the next, and only Enter, leaving it or a suggestion says one is whole. */
  adds?: boolean;
  className?: string;
}) {
  const { label, placeholder, value = "", suggestions = [], onType, onPick, adds = false, className } = props;
  const [typed, setTyped] = useState(value);
  const [shown, setShown] = useState(value);
  if (shown !== value) {
    setShown(value);
    setTyped(value);
  }
  const pick = (picked: string) => {
    if (picked.trim() !== value) onPick(picked.trim() || undefined);
    if (adds) setTyped("");
  };
  return (
    <Combobox
      aria-label={label}
      placeholder={placeholder}
      className={cn(inline, "w-36", className)}
      value={typed}
      choices={suggestions}
      onChange={(text) => {
        setTyped(text);
        onType?.(text.trim());
        // A suggestion typed whole, or the box cleared, is all there is to type.
        if (!adds && (text === "" || suggestions.includes(text))) pick(text);
      }}
      onPick={pick}
      onBlur={() => pick(typed)}
      onKeyDown={(event) => event.key === "Enter" && pick(typed)}
    />
  );
}

const features = tableFeatures({});
export type Features = typeof features;

/** A page of a list as the API answers it, whatever its rows are called there. */
export interface Page<Row> {
  rows: Row[];
  total: number;
  next: string | undefined;
}

/** What a column's header or cell shows. Its function is called, and not rendered as a
 * component as the table library's own FlexRender does: a page that makes its columns anew
 * at each render, as at every key typed in its search, would mount every cell again. */
function draw<Context extends object>(shows: ColumnDefTemplate<Context> | undefined, context: Context): ReactNode {
  return typeof shows === "function" ? (shows(context) as ReactNode) : shows;
}

/** The table of a list in its card, with the pages at its foot. */
export function ListTable<Row extends object>(props: {
  list: Shown;
  /** What the list holds, such as "Flags", which names the table and its pages. */
  name: string;
  page: Page<Row>;
  /** Whether `page` is the one before, shown while the next is read. */
  stale: boolean;
  columns: ColumnDef<Features, Row>[];
  rowKey: (row: Row) => string;
  /** What to show under a row, the width of the table, such as its detail while it is asked for. */
  below?: (row: Row) => ReactNode;
  /** Each column's width by its ID. A column with none takes what is left. */
  widths: Record<string, string>;
  /** The API's sort of each column that has one, by the column's ID. */
  sorts: Record<string, string>;
  /** The sort of a URL that names none. */
  unsorted: string;
  /** The least width of the table, below which it scrolls in its card. */
  className?: string;
  /** What to show in place of an empty table. */
  empty: ReactNode;
  /** What the rows are, after how many of them there are: "active flags". */
  noun: (total: number) => string;
}) {
  const { list, name, page, stale, columns, rowKey, below, widths, sorts, unsorted, className, empty, noun } = props;
  const table = useTable({ features, columns, data: page.rows });
  const { search } = list;
  return (
    <div className="rounded-lg border border-line bg-surface">
      {page.rows.length === 0 ? (
        <div className="flex flex-wrap items-center gap-2.5 border-b border-line px-3 py-4">{empty}</div>
      ) : (
        <Table aria-label={name} className={className}>
          <colgroup>
            {table.getAllLeafColumns().map((column) => (
              <col key={column.id} width={widths[column.id]} />
            ))}
          </colgroup>
          <thead>
            {table.getHeaderGroups().map((group) => (
              <tr key={group.id}>
                {group.headers.map((header) => {
                  const sort = sorts[header.column.id];
                  const order = sort && direction(search.sort, sort, unsorted);
                  return (
                    <TableHead key={header.id} scope="col" aria-sort={order || undefined}>
                      {sort ? (
                        <button type="button" className="min-h-6 cursor-pointer font-medium" onClick={() => list.sortBy(sortedBy(search.sort, sort, unsorted))}>
                          {draw(header.column.columnDef.header, header.getContext())}
                          {order && <span aria-hidden="true">{order === "ascending" ? " ↑" : " ↓"}</span>}
                        </button>
                      ) : (
                        draw(header.column.columnDef.header, header.getContext())
                      )}
                    </TableHead>
                  );
                })}
              </tr>
            ))}
          </thead>
          <tbody>
            {table.getRowModel().rows.map((row) => {
              const under = below?.(row.original);
              return (
                <Fragment key={rowKey(row.original)}>
                  <tr className={cn("hover:bg-surface-hover", under && "[&>td]:border-b-0")}>
                    {row.getAllCells().map((cell) => (
                      <TableCell key={cell.id}>{draw(cell.column.columnDef.cell, cell.getContext())}</TableCell>
                    ))}
                  </tr>
                  {under && (
                    <tr {...BELOW_ROW}>
                      <TableCell colSpan={columns.length} className="pt-0">
                        {under}
                      </TableCell>
                    </tr>
                  )}
                </Fragment>
              );
            })}
          </tbody>
        </Table>
      )}
      <nav aria-label={`Pages of ${name.toLowerCase()}`} className="flex flex-wrap items-center gap-2 px-3 py-2">
        <span role="status" className="mr-auto text-xs text-ink-muted">
          {count(page.rows.length)} of {count(page.total)} {noun(page.total)}
        </span>
        <Button disabled={!search.cursor} onClick={list.previous}>
          {list.unknownBefore ? "First" : "Previous"}
        </Button>
        <Button disabled={!page.next || stale} onClick={() => page.next && list.next(page.next)}>
          Next
        </Button>
      </nav>
    </div>
  );
}
