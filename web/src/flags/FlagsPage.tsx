/** The flags: one line a flag, searched, filtered, sorted and paged by the server (IOF-318). */
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { useNavigate, useRouterState, useSearch } from "@tanstack/react-router";
import { createColumnHelper, tableFeatures, useTable } from "@tanstack/react-table";
import { useEffect, useState } from "react";

import { operator, refusal } from "../api/client.ts";
import { Badge } from "../components/ui/badge.tsx";
import { PageHeading } from "../components/page-heading.tsx";
import { Button } from "../components/ui/button.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { cn } from "../lib/cn.ts";
import { utc } from "../lib/time.ts";
import { isOn, onFor, type Flag } from "./describe.ts";
import { flagsQuery, flagsSearch, sortedBy, STATES, type FlagsSearch, type Sort } from "./search.ts";

/** How long typing rests before the search is made. */
const TYPING_PAUSE_MS = 250;

const STATE_KIND = { active: "neutral", made_default: "warn", deprecated: "warn", retired: "neutral" } as const;
const words = (state: string) => state.replace("_", " ");

const SORTABLE = { name: "name", state: "state" } as const;

/** The share of the table's width each column takes. */
const WIDTHS: Record<string, string> = {
  on: "7%",
  name: "33%",
  state: "11%",
  killed: "13%",
  on_for: "25%",
  owners: "11%",
};

const features = tableFeatures({});
const column = createColumnHelper<typeof features, Flag>();

function columns(filterByOwner: (owner: string) => void) {
  return column.columns([
    column.display({
      id: "on",
      header: "On",
      cell: ({ row }) => {
        const on = isOn(row.original);
        return (
          <span className="inline-flex items-center gap-1.5">
            <span aria-hidden="true" className={cn("size-2 rounded-full border", on ? "border-primary bg-primary" : "border-outline")} />
            {on ? "On" : "Off"}
          </span>
        );
      },
    }),
    column.accessor("name", {
      header: "Flag",
      cell: ({ row: { original } }) => (
        <div className="flex min-w-0 items-baseline gap-2">
          <span className="max-w-[60%] shrink-0 truncate font-semibold text-primary" title={original.name}>
            {original.name}
          </span>
          <span className="truncate text-ink-muted" title={original.description}>
            {original.description}
          </span>
        </div>
      ),
    }),
    column.accessor("state", {
      header: "State",
      cell: ({ row }) => <Badge kind={STATE_KIND[row.original.state]}>{words(row.original.state)}</Badge>,
    }),
    column.accessor("killed", {
      header: "Killed",
      cell: ({ row: { original } }) => {
        if (!original.killed) return <span className="text-ink-muted">no</span>;
        const by = `by ${original.killed.by} at ${utc(original.killed.at)}`;
        return (
          <span title={`killed ${by}`}>
            <Badge kind="crit">killed</Badge> <span className="text-ink-muted">{by}</span>
          </span>
        );
      },
    }),
    column.display({
      id: "on_for",
      header: "On for",
      cell: ({ row }) => {
        const line = onFor(row.original);
        return <span title={line}>{line}</span>;
      },
    }),
    column.accessor("owners", {
      header: "Owners",
      cell: ({ row: { original } }) =>
        original.owners.length === 0 ? (
          "—"
        ) : (
          // The padding keeps a focus ring inside what the cell does not cut off.
          <div className="-m-1 flex gap-3 overflow-hidden p-1">
            {original.owners.map((owner) => (
              <button
                key={`${owner.kind}:${owner.id}`}
                type="button"
                className="cursor-pointer whitespace-nowrap text-ink-muted underline decoration-dotted underline-offset-2 hover:text-primary"
                onClick={() => filterByOwner(`${owner.kind}:${owner.id}`)}
              >
                {owner.kind} {owner.name}
              </button>
            ))}
          </div>
        ),
    }),
  ]);
}

async function readPage(search: FlagsSearch) {
  const { data, error, response } = await operator(search.project).GET("/v1/flags", {
    params: { query: flagsQuery(search) },
  });
  if (!data) throw refusal(response.status, error);
  return data;
}

const NONE: Flag[] = [];
const control = "min-h-8 rounded-md border border-outline bg-surface px-2.5 text-ink";

export function FlagsPage() {
  const search = flagsSearch(useSearch({ strict: false }));
  const navigate = useNavigate();
  // The cursors of the pages before this one, so Previous can go back to them.
  const trail = useRouterState({ select: (state) => state.location.state.trail ?? [] });
  const page = useQuery({
    queryKey: ["flags", search],
    queryFn: () => readPage(search),
    placeholderData: keepPreviousData,
  });

  /** Makes `change` to what the URL asks for when this runs, not when the caller rendered:
   * a search still waiting must keep a filter picked after it was typed. */
  const change = (changes: Partial<FlagsSearch>, options: { replace?: boolean; trail?: string[] } = {}) =>
    void navigate({
      to: "/flags",
      search: (current: Record<string, unknown>) => ({ ...flagsSearch(current), ...changes }),
      replace: options.replace,
      state: (state) => ({ ...state, trail: options.trail }),
    });
  /** Asks for another list, which starts at its first page. */
  const ask = (changes: Partial<FlagsSearch>, replace = false) => change({ cursor: undefined, ...changes }, { replace });

  const [typed, setTyped] = useState(search.q ?? "");
  // The URL can change under the box, as when the person goes back.
  const [asked, setAsked] = useState(search.q);
  if (asked !== search.q) {
    setAsked(search.q);
    if ((search.q ?? "") !== typed.trim()) setTyped(search.q ?? "");
  }
  useEffect(() => {
    const q = typed.trim() || undefined;
    if (q === search.q) return;
    const pause = setTimeout(() => ask({ q }, true), TYPING_PAUSE_MS);
    return () => clearTimeout(pause);
    // Only typing makes a search: a change of the URL does not.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [typed]);

  const table = useTable({
    features,
    columns: columns((owner) => ask({ owner })),
    data: page.data?.flags ?? NONE,
  });

  const filtered = Boolean(search.q || search.state || search.killed || search.owner);
  const goTo = (cursor: string | undefined, before: string[]) => change({ cursor }, { trail: before });
  const next = page.data?.next_cursor;

  return (
    <>
      <PageHeading title="Flags" />
      <form role="search" className="flex flex-wrap gap-2" onSubmit={(event) => event.preventDefault()}>
        <input
          type="search"
          aria-label="Search"
          placeholder="Find flags"
          className={cn(control, "min-w-0 flex-[1_1_11rem]")}
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
        />
        <select
          aria-label="State"
          className={control}
          value={search.state ?? ""}
          onChange={(event) => ask({ state: flagsSearch({ state: event.target.value }).state })}
        >
          <option value="">Any state</option>
          {STATES.map((state) => (
            <option key={state} value={state}>
              {words(state)}
            </option>
          ))}
        </select>
        <select
          aria-label="Killed"
          className={control}
          value={search.killed ?? ""}
          onChange={(event) => ask({ killed: flagsSearch({ killed: event.target.value }).killed })}
        >
          <option value="">Killed or not</option>
          <option value="true">Killed</option>
          <option value="false">Not killed</option>
        </select>
        {search.owner && (
          <Button onClick={() => ask({ owner: undefined })}>Owner: {search.owner} (remove)</Button>
        )}
      </form>

      {page.isError && <p role="alert">{page.error.message}</p>}
      {page.isPending && <p>Loading…</p>}
      {page.data && (
        <div className="rounded-lg border border-line bg-surface">
          {page.data.flags.length === 0 ? (
            <p className="border-b border-line px-3 py-4">{filtered ? "No flags match." : "No flags yet."}</p>
          ) : (
            <Table aria-label="Flags" className="min-w-[52rem]">
              <colgroup>
                {table.getAllLeafColumns().map((each) => (
                  <col key={each.id} width={WIDTHS[each.id]} />
                ))}
              </colgroup>
              <thead>
                {table.getHeaderGroups().map((group) => (
                  <tr key={group.id}>
                    {group.headers.map((header) => {
                      const sorted = SORTABLE[header.column.id as keyof typeof SORTABLE];
                      const order = sorted && direction(search.sort, sorted);
                      return (
                        <TableHead key={header.id} scope="col" aria-sort={order}>
                          {sorted ? (
                            <button
                              type="button"
                              className="min-h-6 cursor-pointer font-medium"
                              onClick={() => ask({ sort: sortedBy(search.sort, sorted) })}
                            >
                              <table.FlexRender header={header} />
                              {order && <span aria-hidden="true">{order === "ascending" ? " ↑" : " ↓"}</span>}
                            </button>
                          ) : (
                            <table.FlexRender header={header} />
                          )}
                        </TableHead>
                      );
                    })}
                  </tr>
                ))}
              </thead>
              <tbody>
                {table.getRowModel().rows.map((row) => (
                  <tr key={row.original.name} className="hover:bg-surface-muted">
                    {row.getAllCells().map((cell) => (
                      <TableCell key={cell.id}>
                        <table.FlexRender cell={cell} />
                      </TableCell>
                    ))}
                  </tr>
                ))}
              </tbody>
            </Table>
          )}
          <nav aria-label="Pages of flags" className="flex flex-wrap items-center gap-2 px-3 py-2">
            <span role="status" className="mr-auto text-xs text-ink-muted">
              {page.data.total} {page.data.total === 1 ? "flag" : "flags"}
            </span>
            <Button
              disabled={!search.cursor}
              onClick={() => goTo(trail.at(-1) || undefined, trail.slice(0, -1))}
            >
              {search.cursor && trail.length === 0 ? "First" : "Previous"}
            </Button>
            <Button
              disabled={!next || page.isPlaceholderData}
              onClick={() => next && goTo(next, [...trail, search.cursor ?? ""])}
            >
              Next
            </Button>
          </nav>
        </div>
      )}
    </>
  );
}

function direction(sort: Sort | undefined, column: string): "ascending" | "descending" | undefined {
  const current = sort ?? "name";
  if (current === column) return "ascending";
  return current === `-${column}` ? "descending" : undefined;
}
