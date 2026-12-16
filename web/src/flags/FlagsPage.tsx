/** The flags: one line a flag, searched, filtered, sorted and paged by the server (IOF-318). */
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { createColumnHelper } from "@tanstack/react-table";
import { Snowflake } from "lucide-react";
import { useState } from "react";

import { answered, operator } from "../api/client.ts";
import { ChangeButton } from "../components/change-button.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { inline } from "../components/form.tsx";
import { Ago } from "../components/ago.tsx";
import { ListFilters, ListTable, useList, type Features } from "../components/list.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { Button } from "../components/ui/button.tsx";
import { ImportExport } from "../imports/ImportExport.tsx";
import { cn } from "../lib/cn.ts";
import { may, mayEverywhere, useSession } from "../lib/person.ts";
import { useTeams } from "../lib/reads.ts";
import { Health, Toggle } from "./cells.tsx";
import { isOn, rolledOut, sameRules, status, targeting, type Flag } from "./describe.ts";
import { Confirm, CreateFlag, Rollout, switchOf, type Switch } from "./dialogs.tsx";
import { Freeze, Unfreeze } from "./freeze.tsx";
import { CLOSED } from "./lifecycle.ts";
import { NarrowLimits } from "./narrow.tsx";
import { flagsQuery, flagsSearch, type FlagsSearch } from "./search.ts";

/** Each column's width, as the mockup has them. The flag's takes what is left. */
const WIDTHS: Record<string, string> = { pick: "40px", on: "92px", targeting: "25%", health: "17%", owners: "10%", changed: "11%" };

/** The statuses the switch does not already say, and their tags. */
const TAGS = { Disabled: "crit", "Rolling out": "warn" } as const;

/** What sets a flag apart in the list: closed, disabled, frozen, part way out or all the way. */
function Tags({ flag, counted }: { flag: Flag; counted: Flag | undefined }) {
  const lifecycle = flag.state;
  const word = status(flag);
  const tag = word === "Disabled" || word === "Rolling out" ? word : undefined;
  // Counts of other rules say nothing of these: a rollout just raised has yet to reach devices.
  const done = counted !== undefined && sameRules(flag, counted) && rolledOut(flag, counted.counts);
  if (!tag && !done && !flag.frozen && lifecycle === "active") return null;
  return (
    <span className="flex gap-1.5">
      {lifecycle !== "active" && <Badge kind={lifecycle === "kept" ? "good" : "neutral"}>{CLOSED[lifecycle]}</Badge>}
      {done ? <Badge kind="good">Rolled out</Badge> : tag && <Badge kind={TAGS[tag]}>{tag}</Badge>}
      {/* The snowflake is on the button beside it. */}
      {flag.frozen && <Badge className="text-primary">Frozen</Badge>}
    </span>
  );
}

/** What the palette calls a press of the switch. */
const FLIPS: Record<Switch, string> = { disable: "Disable", enable: "Enable", on: "Turn on" };

const column = createColumnHelper<Features, Flag>();

interface Cells {
  project: string | undefined;
  readsDevices: boolean;
  /** Each flag by its name, with its device counts and the rules they are of, once read. */
  counted: Map<string, Flag> | undefined;
  /** The counts could not be read. */
  uncounted: boolean;
  may: (change: Switch, flag: Flag) => boolean;
  flip: (flag: Flag, change: Switch) => void;
  rollOut: (flag: Flag) => void;
  freeze: (flag: Flag) => void;
  filterByOwner: (owner: string) => void;
}

interface Picking {
  chosen: Set<string>;
  /** Whether the person may narrow this flag's limits. */
  may: (flag: Flag) => boolean;
  choose: (names: string[], chosen: boolean) => void;
}

/** The column of boxes that choose flags, headed by one that chooses those of the page. */
function pickColumn({ chosen, may, choose }: Picking, rows: Flag[]) {
  const mine = rows.filter(may).map((flag) => flag.name);
  const all = mine.length > 0 && mine.every((name) => chosen.has(name));
  return column.display({
    id: "pick",
    header: () => (
      <input
        type="checkbox"
        aria-label="Choose every flag on this page"
        className="size-4 cursor-pointer align-middle"
        disabled={mine.length === 0}
        checked={all}
        onChange={(event) => choose(mine, event.target.checked)}
      />
    ),
    cell: ({ row: { original } }) => (
      <input
        type="checkbox"
        aria-label={`Choose ${original.name}`}
        className="size-4 cursor-pointer align-middle"
        disabled={!may(original)}
        checked={chosen.has(original.name)}
        onChange={(event) => choose([original.name], event.target.checked)}
      />
    ),
  });
}

function columns({ project, readsDevices, counted, uncounted, may, flip, rollOut, freeze, filterByOwner }: Cells) {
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
        const on = !original.disabled && isOn(original);
        const lifecycle = original.state;
        const change = switchOf(original, on);
        // Enabling one closed as kept turns it on for every device that declares it.
        const turns = may(change, original) && (change !== "enable" || lifecycle !== "kept" || may("on", original));
        return (
          <div className="flex items-center gap-1.5">
            <Toggle
              on={on}
              label={`${original.name} on`}
              offer={FLIPS[change]}
              of={original.name}
              disabled={lifecycle === "dropped" || !turns}
              onClick={() => flip(original, change)}
            />
            {/* Only a flag that is on has devices to keep. */}
            {(original.frozen ? may("on", original) : on && lifecycle === "active" && may("disable", original)) && (
              <ChangeButton
                plain
                offer={original.frozen ? "Unfreeze" : "Freeze"}
                of={original.name}
                aria-label={`${original.frozen ? "Unfreeze" : "Freeze"} ${original.name}`}
                title={original.frozen ? "Unfreeze: its settings decide who gets it again" : "Freeze: keep it on the devices that have it, give it to no new one"}
                onClick={() => freeze(original)}
                className={cn(
                  "grid size-6 cursor-pointer place-items-center rounded-md hover:bg-surface-muted hover:text-primary",
                  original.frozen ? "bg-surface-muted text-primary" : "text-ink-muted",
                )}
              >
                <Snowflake aria-hidden="true" className="size-4" />
              </ChangeButton>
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
        const lifecycle = original.state;
        const said = (
          <>
            <Tags flag={original} counted={counted?.get(original.name)} />
            <span className="block truncate text-xs text-ink-muted" title={line}>
              {line}
            </span>
          </>
        );
        if (original.disabled || lifecycle !== "active" || !may("on", original)) return said;
        return (
          <ChangeButton
            plain
            offer="Change rollout of"
            of={original.name}
            onClick={() => rollOut(original)}
            className="group relative -mx-2 -my-1 flex w-[calc(100%+1rem)] cursor-pointer items-center gap-1 rounded-md border border-transparent px-2 py-1 text-left hover:border-line hover:bg-surface"
          >
            {/* Not an aria-label: the name has to hold the words shown, tags included (WCAG 2.5.3). */}
            <span className="sr-only">Change rollout of {original.name}: </span>
            <span className="min-w-0 flex-1">{said}</span>
            <span aria-hidden="true" className="text-ink-muted opacity-0 group-hover:opacity-100 group-focus-visible:opacity-100">
              ▾
            </span>
          </ChangeButton>
        );
      },
    }),
    column.display({
      id: "health",
      header: "Device health",
      cell: ({ row: { original } }) =>
        readsDevices ? (
          <Health data={counted?.get(original.name)?.counts} failed={uncounted} />
        ) : (
          <span className="text-xs text-ink-muted">—</span>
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
      // Left out for a person who may not read the change log.
      cell: ({ row: { original: { last_change: last } } }) =>
        last ? <Ago at={last.at} /> : <span className="text-xs text-ink-muted">—</span>,
    }),
  ]);
}

async function readPage(search: FlagsSearch) {
  const read = await answered(operator(search.project).GET("/v1/flags", { params: { query: flagsQuery(search) } }));
  return { rows: read.flags, total: read.total ?? read.flags.length, next: read.next_cursor };
}

/** The page's flags with their device counts. The server counts the whole fleet for them, so
 * they come after the flags, and stop when `signal` says nobody waits for them any more. */
async function readCounts(search: FlagsSearch, signal: AbortSignal) {
  const query = { ...flagsQuery(search), counts: "true" } as const;
  const { flags } = await answered(operator(search.project).GET("/v1/flags", { params: { query }, signal }));
  return new Map(flags.map((flag) => [flag.name, flag]));
}

/** The one filter of the mockup's "status". Its first choice, the active flags, leaves the
 * URL bare. */
const STATUSES = { active: "Active", kept: CLOSED.kept, dropped: CLOSED.dropped, all: "All flags", frozen: "Frozen", disabled: "Disabled" } as const;
const statusValue = (search: FlagsSearch) => (search.disabled ? "disabled" : search.frozen ? "frozen" : (search.show ?? "active"));
const statusSearch = (value: string) => flagsSearch(value === "disabled" || value === "frozen" ? { [value]: "true" } : { show: value });

const NEEDS = { disable: "flags.disable", enable: "flags.disable", on: "flags.set-all" } as const;

function FreezeOrEnd(props: Parameters<typeof Freeze>[0]) {
  return props.flag.frozen ? <Unfreeze {...props} /> : <Freeze {...props} />;
}

export function FlagsPage() {
  const list = useList(flagsSearch);
  const { search, ask } = list;
  const page = useQuery({
    queryKey: ["flags", search],
    queryFn: () => readPage(search),
    placeholderData: keepPreviousData,
  });
  const session = useSession(search.project);
  const readsDevices = may(session.data, "devices.read");
  const counts = useQuery({
    queryKey: ["flags", search, "counts"] as const,
    queryFn: ({ signal }) => readCounts(search, signal),
    enabled: readsDevices,
    // Never those of another project, whose flags can have the same names.
    placeholderData: (before, query) => (query?.queryKey[1].project === search.project ? before : undefined),
    meta: { slow: true },
  });
  const teams = useTeams(search.project);
  // A person with no role is refused both, in the same words.
  const failed = page.error ?? teams.error ?? counts.error;
  const [confirming, setConfirming] = useState<{ flag: Flag; change: Switch }>();
  const [creating, setCreating] = useState(false);
  const [rolling, setRolling] = useState<Flag>();
  // As it was when asked: read again frozen, the dialog that froze it would turn into the other.
  const [freezing, setFreezing] = useState<Flag>();
  // The flags chosen to narrow their limits, kept from page to page, and the project they are of.
  const [chosen, setChosen] = useState<{ project: string | undefined; names: Set<string> }>({ project: search.project, names: new Set() });
  const picked = chosen.project === search.project ? chosen.names : new Set<string>();
  const [narrowing, setNarrowing] = useState(false);
  // Narrowing needs flags.limits for every device, and some people may narrow only the flags they own.
  const picking = mayEverywhere(session.data, "flags.limits")
    ? {
        chosen: picked,
        may: (flag: Flag) => !session.data?.own_flags || flag.owned,
        choose: (names: string[], add: boolean) => {
          const next = new Set(picked);
          for (const name of names) {
            if (add) next.add(name);
            else next.delete(name);
          }
          setChosen({ project: search.project, names: next });
        },
      }
    : undefined;
  const clearChosen = () => setChosen({ project: search.project, names: new Set() });

  const filtered = Boolean(search.q || search.show || search.disabled || search.frozen || search.owner);
  const activeOnly = statusValue(search) === "active";

  return (
    <>
      <PageHeader title="Flags">
        {session.data && <ImportExport session={session.data} project={search.project} />}
        {may(session.data, "flags.create") && (
          <ChangeButton offer="Create flag" variant="primary" onClick={() => setCreating(true)}>
            Create
          </ChangeButton>
        )}
      </PageHeader>
      <ListFilters list={list} find="Find flags">
        <select
          aria-label="Status"
          className={inline}
          value={statusValue(search)}
          onChange={(event) => ask({ show: undefined, disabled: undefined, frozen: undefined, ...statusSearch(event.target.value) })}
        >
          {Object.entries(STATUSES).map(([value, words]) => (
            <option key={value} value={value}>
              {words}
            </option>
          ))}
        </select>
        <select
          aria-label="Owner"
          className={inline}
          value={search.owner ?? ""}
          onChange={(event) => ask({ owner: event.target.value || undefined })}
        >
          <option value="">Any owner</option>
          {teams.data?.teams.map((team) => (
            <option key={team.id} value={`team:${team.id}`}>
              {team.name}
            </option>
          ))}
          {search.owner && !search.owner.startsWith("team:") && <option value={search.owner}>{search.owner}</option>}
        </select>
      </ListFilters>

      {picking && picked.size > 0 && (
        <div role="group" aria-label="Chosen flags" className="mb-2 flex flex-wrap items-center gap-2.5 rounded-lg border border-line bg-surface px-3 py-2">
          <span className="mr-auto">{picked.size === 1 ? "1 flag chosen" : `${picked.size} flags chosen`}</span>
          <Button onClick={clearChosen}>Clear</Button>
          <ChangeButton offer="Narrow limits of chosen flags" variant="primary" onClick={() => setNarrowing(true)}>
            Narrow limits
          </ChangeButton>
        </div>
      )}
      {failed && <p role="alert">{failed.message}</p>}
      {page.isPending && <p>Loading…</p>}
      {page.data && (
        <ListTable
          list={list}
          name="Flags"
          page={page.data}
          stale={page.isPlaceholderData}
          columns={[
            ...(picking ? [pickColumn(picking, page.data.rows)] : []),
            ...columns({
            project: search.project,
            readsDevices,
            counted: counts.data,
            uncounted: counts.isError,
            // Each is for every device, and some people change only the flags they own.
            may: (change, flag) => mayEverywhere(session.data, NEEDS[change]) && (!session.data?.own_flags || flag.owned),
            flip: (flag, change) => setConfirming({ flag, change }),
            rollOut: setRolling,
            freeze: setFreezing,
            filterByOwner: (owner) => ask({ owner }),
            }),
          ]}
          rowKey={(flag) => flag.name}
          widths={WIDTHS}
          sorts={{ name: "name" }}
          unsorted="name"
          className="min-w-[52rem]"
          empty={
            <>
              {activeOnly ? (filtered ? "No active flags match." : "No active flags.") : "No flags match."}
              {activeOnly && <Button onClick={() => ask({ show: "all" })}>Look in all flags</Button>}
            </>
          }
          noun={(total) => `${activeOnly ? "active " : ""}${total === 1 ? "flag" : "flags"}`}
        />
      )}
      {confirming && session.data && (
        <Confirm {...confirming} project={search.project} csrf={session.data.csrf} onClose={() => setConfirming(undefined)} />
      )}
      {rolling && session.data && (
        <Rollout flag={rolling} project={search.project} csrf={session.data.csrf} onClose={() => setRolling(undefined)} />
      )}
      {freezing && session.data && (
        <FreezeOrEnd flag={freezing} readsDevices={readsDevices} project={search.project} csrf={session.data.csrf} onClose={() => setFreezing(undefined)} />
      )}
      {narrowing && session.data && (
        <NarrowLimits
          names={[...picked].sort()}
          project={search.project}
          csrf={session.data.csrf}
          onClose={() => setNarrowing(false)}
          onDone={() => {
            setNarrowing(false);
            clearChosen();
          }}
        />
      )}
      {creating && session.data && (
        <CreateFlag project={search.project} csrf={session.data.csrf} onClose={() => setCreating(false)} />
      )}
    </>
  );
}
