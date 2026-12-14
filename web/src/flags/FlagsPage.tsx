/** The flags: one line a flag, searched, filtered, sorted and paged by the server (IOF-318). */
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useRouterState, useSearch } from "@tanstack/react-router";
import { createColumnHelper, tableFeatures, useTable } from "@tanstack/react-table";
import { Snowflake } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";

import { operator, readSession, refusal } from "../api/client.ts";
import { Badge } from "../components/ui/badge.tsx";
import { PageHeading } from "../components/page-heading.tsx";
import { Button } from "../components/ui/button.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { cn } from "../lib/cn.ts";
import { Changed, Health, Toggle, useStatus } from "./cells.tsx";
import { isOn, rolledOut, status, targeting, type Flag } from "./describe.ts";
import { Confirm, CreateFlag, Freeze, Rollout, switchOf, type Switch } from "./dialogs.tsx";
import { CLOSED, lifecycleOf } from "./lifecycle.ts";
import { flagsQuery, flagsSearch, sortedBy, type FlagsSearch, type Sort } from "./search.ts";

/** How long typing rests before the search is made. */
const TYPING_PAUSE_MS = 250;

const SORTABLE = { name: "name" } as const;

/** Each column's width, as the mockup has them. The flag's takes what is left. */
const WIDTHS: Record<string, string> = { on: "92px", targeting: "25%", health: "17%", owners: "10%", changed: "11%" };

/** The statuses the switch does not already say, and their tags. */
const TAGS = { Disabled: "crit", "Rolling out": "warn" } as const;

/** What sets a flag apart in the list: closed, disabled, part way out or all the way. */
function Tags({ flag, project }: { flag: Flag; project: string | undefined }) {
  // The counts the health column reads, so this asks the server for nothing more.
  const { data } = useStatus(flag.name, project);
  const lifecycle = lifecycleOf(flag.state);
  const word = status(flag);
  const tag = word === "Disabled" || word === "Rolling out" ? word : undefined;
  const done = rolledOut(flag, data);
  if (!tag && !done && lifecycle === "active") return null;
  return (
    <span className="flex gap-1.5">
      {lifecycle !== "active" && <Badge kind={lifecycle === "kept" ? "good" : "neutral"}>{CLOSED[lifecycle]}</Badge>}
      {done ? <Badge kind="good">Rolled out</Badge> : tag && <Badge kind={TAGS[tag]}>{tag}</Badge>}
    </span>
  );
}

const features = tableFeatures({});
const column = createColumnHelper<typeof features, Flag>();

interface Cells {
  project: string | undefined;
  readsLog: boolean;
  may: (change: Switch) => boolean;
  flip: (flag: Flag, change: Switch) => void;
  rollOut: (flag: Flag) => void;
  freeze: (flag: Flag) => void;
  filterByOwner: (owner: string) => void;
}

function columns({ project, readsLog, may, flip, rollOut, freeze, filterByOwner }: Cells) {
  return column.columns([
    column.accessor("name", {
      header: "Flag",
      cell: ({ row: { original } }) => (
        <div className="min-w-0">
          <Link
            to="/flags/$name"
            params={{ name: original.name }}
            search={{ project }}
            className="block truncate font-semibold text-primary no-underline hover:underline"
            title={original.name}
          >
            {original.name}
          </Link>
          <span className="block truncate text-xs text-ink-muted" title={original.description}>
            {original.description}
          </span>
        </div>
      ),
    }),
    column.display({
      id: "on",
      header: "On",
      cell: ({ row: { original } }) => {
        const on = !original.killed && isOn(original);
        const lifecycle = lifecycleOf(original.state);
        const change = switchOf(original, on);
        return (
          <div className="flex items-center gap-1.5">
            <Toggle
              on={on}
              label={`${original.name} on`}
              disabled={lifecycle === "dropped" || !may(change)}
              onClick={() => flip(original, change)}
            />
            {/* Only a flag that is on has devices to keep. */}
            {on && lifecycle === "active" && may("disable") && (
              <button
                type="button"
                aria-label={`Freeze ${original.name}`}
                title="Freeze: keep it on the devices that have it, give it to no new one"
                onClick={() => freeze(original)}
                className="grid size-6 cursor-pointer place-items-center rounded-md text-ink-muted hover:bg-surface-muted hover:text-primary"
              >
                <Snowflake aria-hidden="true" className="size-4" />
              </button>
            )}
          </div>
        );
      },
    }),
    column.display({
      id: "targeting",
      header: "Targeting",
      cell: ({ row: { original } }) => {
        const line = targeting(original);
        const lifecycle = lifecycleOf(original.state);
        const said = (
          <>
            <Tags flag={original} project={project} />
            <span className="block truncate text-xs text-ink-muted" title={line}>
              {line}
            </span>
          </>
        );
        if (original.killed || lifecycle !== "active" || !may("on")) return said;
        return (
          <button
            type="button"
            onClick={() => rollOut(original)}
            className="group relative -mx-2 -my-1 flex w-[calc(100%+1rem)] cursor-pointer items-center gap-1 rounded-md border border-transparent px-2 py-1 text-left hover:border-line hover:bg-surface"
          >
            {/* Not an aria-label: the name has to hold the words shown, tags included (WCAG 2.5.3). */}
            <span className="sr-only">Change rollout of {original.name}: </span>
            <span className="min-w-0 flex-1">{said}</span>
            <span aria-hidden="true" className="text-ink-muted opacity-0 group-hover:opacity-100 group-focus-visible:opacity-100">
              ▾
            </span>
          </button>
        );
      },
    }),
    column.display({
      id: "health",
      header: "Device health",
      cell: ({ row: { original } }) => (
        <Health name={original.name} project={project} dropped={lifecycleOf(original.state) === "dropped"} />
      ),
    }),
    column.accessor("owners", {
      header: "Owner",
      cell: ({ row: { original } }) =>
        original.owners.length === 0 ? (
          "—"
        ) : (
          // The padding keeps a focus ring inside what the cell does not cut off.
          <div className="-m-1 flex gap-2 overflow-hidden p-1">
            {original.owners.map((owner) => (
              <button
                key={`${owner.kind}:${owner.id}`}
                type="button"
                title={`${owner.kind} ${owner.name}`}
                className="cursor-pointer text-xs whitespace-nowrap text-ink-muted hover:text-primary hover:underline"
                onClick={() => filterByOwner(`${owner.kind}:${owner.id}`)}
              >
                {owner.name}
              </button>
            ))}
          </div>
        ),
    }),
    column.display({
      id: "changed",
      header: "Changed",
      cell: ({ row: { original } }) => <Changed name={original.name} project={project} enabled={readsLog} />,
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
/** The permission each press of a flag's switch or rollout needs. */
const NEEDS = { disable: "flags.kill", enable: "flags.kill", on: "flags.set-all" } as const;
const control = "min-h-8 rounded-md border border-outline bg-surface px-2.5 text-ink";

/** The one filter of the mockup's "status". Its first choice, the active flags, leaves the
 * URL bare. */
const STATUSES = { active: "Active", kept: CLOSED.kept, dropped: CLOSED.dropped, all: "All flags", disabled: "Disabled" } as const;
const statusValue = (search: FlagsSearch) => (search.disabled ? "disabled" : (search.show ?? "active"));
const statusSearch = (value: string) => flagsSearch(value === "disabled" ? { disabled: "true" } : { show: value });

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
  const change = useCallback(
    (changes: Partial<FlagsSearch>, options: { replace?: boolean; trail?: string[] } = {}) =>
      void navigate({
        to: "/flags",
        search: (current: Record<string, unknown>) => ({ ...flagsSearch(current), ...changes }),
        replace: options.replace,
        state: (state) => ({ ...state, trail: options.trail }),
      }),
    [navigate],
  );
  /** Asks for another list, which starts at its first page. */
  const ask = useCallback(
    (changes: Partial<FlagsSearch>, replace = false) => change({ cursor: undefined, ...changes }, { replace }),
    [change],
  );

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

  const session = useQuery({ queryKey: ["session", search.project], queryFn: () => readSession(search.project) });
  const teams = useQuery({
    queryKey: ["teams", search.project],
    queryFn: async () => (await operator(search.project).GET("/v1/teams")).data?.teams ?? [],
  });
  const [confirming, setConfirming] = useState<{ flag: Flag; change: Switch }>();
  const [creating, setCreating] = useState(false);
  const [rolling, setRolling] = useState<Flag>();
  const [freezing, setFreezing] = useState<Flag>();
  const person = session.data;
  const permitted = useCallback((permission: string) => person?.permissions.includes(permission) ?? false, [person]);

  // The table renders each cell function as a component. New ones at every render would
  // mount every cell again, and ask the server for every flag's status at each key typed.
  const cells = useMemo(
    () =>
      columns({
        project: search.project,
        // The log names devices and groups, so the server refuses a person limited to some.
        readsLog: person?.groups === null && permitted("change-log.read"),
        may: (change) => permitted(NEEDS[change]),
        flip: (flag, change) => setConfirming({ flag, change }),
        rollOut: setRolling,
        freeze: setFreezing,
        filterByOwner: (owner) => ask({ owner }),
      }),
    [search.project, person, permitted, ask],
  );
  const table = useTable({
    features,
    columns: cells,
    data: page.data?.flags ?? NONE,
  });

  const filtered = Boolean(search.q || search.show || search.disabled || search.owner);
  const activeOnly = statusValue(search) === "active";
  const goTo = (cursor: string | undefined, before: string[]) => change({ cursor }, { trail: before });
  const next = page.data?.next_cursor;

  return (
    <>
      <div className="flex items-center gap-2.5">
        <div className="mr-auto">
          <PageHeading title="Flags" />
        </div>
        <Button disabled title="Not built yet">
          Import
        </Button>
        {permitted("flags.create") && (
          <Button variant="primary" onClick={() => setCreating(true)}>
            Create
          </Button>
        )}
      </div>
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
          aria-label="Status"
          className={control}
          value={statusValue(search)}
          onChange={(event) => ask({ show: undefined, disabled: undefined, ...statusSearch(event.target.value) })}
        >
          {Object.entries(STATUSES).map(([value, words]) => (
            <option key={value} value={value}>
              {words}
            </option>
          ))}
        </select>
        <select
          aria-label="Owner"
          className={control}
          value={search.owner ?? ""}
          onChange={(event) => ask({ owner: event.target.value || undefined })}
        >
          <option value="">Any owner</option>
          {teams.data?.map((team) => (
            <option key={team.id} value={`team:${team.id}`}>
              {team.name}
            </option>
          ))}
          {search.owner && !search.owner.startsWith("team:") && <option value={search.owner}>{search.owner}</option>}
        </select>
      </form>

      {page.isError && <p role="alert">{page.error.message}</p>}
      {page.isPending && <p>Loading…</p>}
      {page.data && (
        <div className="rounded-lg border border-line bg-surface">
          {page.data.flags.length === 0 ? (
            <p className="flex flex-wrap items-center gap-2.5 border-b border-line px-3 py-4">
              {activeOnly ? (filtered ? "No active flags match." : "No active flags.") : "No flags match."}
              {activeOnly && <Button onClick={() => ask({ show: "all" })}>Look in all flags</Button>}
            </p>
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
                  <tr key={row.original.name} className="hover:bg-surface-hover">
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
              {page.data.flags.length} of {page.data.total} {activeOnly && "active "}
              {page.data.total === 1 ? "flag" : "flags"}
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
      {confirming && session.data && (
        <Confirm {...confirming} project={search.project} csrf={session.data.csrf} onClose={() => setConfirming(undefined)} />
      )}
      {rolling && session.data && (
        <Rollout flag={rolling} project={search.project} csrf={session.data.csrf} onClose={() => setRolling(undefined)} />
      )}
      {freezing && <Freeze flag={freezing} onClose={() => setFreezing(undefined)} />}
      {creating && session.data && (
        <CreateFlag project={search.project} csrf={session.data.csrf} onClose={() => setCreating(false)} />
      )}
    </>
  );
}

function direction(sort: Sort | undefined, column: string): "ascending" | "descending" | undefined {
  const current = sort ?? "name";
  if (current === column) return "ascending";
  return current === `-${column}` ? "descending" : undefined;
}
