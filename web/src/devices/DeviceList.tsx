/** The devices, a page at a time. The URL holds the list's search, filters and page (IOF-318). */
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { createColumnHelper } from "@tanstack/react-table";
import { useState } from "react";

import { answered, operator } from "../api/client.ts";
import { Ago } from "../components/ago.tsx";
import { inline } from "../components/form.tsx";
import { FilterBox, ListFilters, ListTable, useList, type Features } from "../components/list.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { Button } from "../components/ui/button.tsx";
import { cn } from "../lib/cn.ts";
import { useSession } from "../lib/person.ts";
import { useFields, useGroupSearch } from "../lib/reads.ts";
import { health, healthDetail, type Device } from "./describe.ts";
import { devicesQuery, devicesSearch, filtered, HEALTH, parts, REPORTED, UNITS, type DevicesSearch, type Unit } from "./search.ts";

async function readPage(search: DevicesSearch) {
  const read = await answered(operator(search.project).GET("/v1/devices", { params: { query: devicesQuery(search) } }));
  return { rows: read.devices, total: read.total ?? read.devices.length, next: read.next_cursor };
}

const column = createColumnHelper<Features, Device>();

/** A version in its column, which a press filters the list by. */
function Version({ value, words, onPick }: { value: string | null; words: string; onPick: (value: string) => void }) {
  if (value === null) return <span className="text-ink-muted">—</span>;
  return (
    <button
      type="button"
      title={`Show only devices with ${words} ${value}`}
      onClick={() => onPick(value)}
      className="block max-w-full cursor-pointer truncate text-left font-mono text-xs hover:text-primary hover:underline"
    >
      {value}
    </button>
  );
}

const columns = (project: string | undefined, ask: (changes: Partial<DevicesSearch>) => void) =>
  column.columns([
    column.accessor("id", {
      header: "Device",
      cell: ({ row: { original } }) => {
        const fields = Object.entries(original.fields ?? {})
          .map(([name, value]) => `${name}=${value}`)
          .join(" · ");
        return (
          <div className="min-w-0">
            <Link
              to="/devices/$id"
              params={{ id: original.id }}
              search={{ project }}
              className="block truncate font-semibold text-primary no-underline hover:underline"
              title={original.id}
            >
              {original.id}
            </Link>
            {fields && (
              <span className="block truncate text-xs text-ink-muted" title={fields}>
                {fields}
              </span>
            )}
          </div>
        );
      },
    }),
    column.display({
      id: "health",
      header: "Health",
      cell: ({ row: { original } }) => {
        const { words, kind } = health(original);
        const detail = healthDetail(original);
        return (
          <>
            <Badge kind={kind}>{words}</Badge>
            {detail && (
              <span className="block truncate text-xs text-ink-muted" title={detail}>
                {detail}
              </span>
            )}
          </>
        );
      },
    }),
    column.accessor("firmware_version", {
      header: "Firmware",
      cell: ({ row: { original } }) => <Version value={original.firmware_version} words="firmware" onPick={(firmware) => ask({ firmware })} />,
    }),
    column.accessor("hardware_revision", {
      header: "Hardware",
      cell: ({ row: { original } }) => <Version value={original.hardware_revision} words="hardware" onPick={(hardware) => ask({ hardware })} />,
    }),
    column.accessor("last_check_in", {
      header: "Last check-in",
      cell: ({ row: { original } }) => <Ago at={original.last_check_in} />,
    }),
  ]);

const WIDTHS = { health: "30%", firmware_version: "14%", hardware_revision: "14%", last_check_in: "14%" };
const SORTS = { id: "id", last_check_in: "last_check_in" };

const distinct = (values: (string | null)[]) => [...new Set(values.filter((value) => value !== null))].sort();

/** The filter by a custom field: the field, and then the value it is to have. */
function FieldFilter(props: { names: string[]; value: string | undefined; onPick: (value: string | undefined) => void }) {
  const { names, value, onPick } = props;
  const asked = value?.slice(0, value.indexOf("="));
  // A field picked and not given a value yet asks for nothing.
  const [picked, setPicked] = useState<string>();
  const [shown, setShown] = useState(asked);
  if (shown !== asked) {
    setShown(asked);
    // Only a URL that names a field has the last word: picking another field clears the one
    // it named, and that must not undo the pick.
    if (asked !== undefined) setPicked(undefined);
  }
  const name = picked ?? asked ?? "";
  return (
    <span className="flex">
      <select
        aria-label="Field"
        className={`${inline} max-w-40 ${name && "rounded-r-none"}`}
        value={name}
        onChange={(event) => {
          setPicked(event.target.value);
          if (value !== undefined) onPick(undefined);
        }}
      >
        <option value="">Any field</option>
        {[...new Set([...names, ...(name ? [name] : [])])].map((each) => (
          <option key={each}>{each}</option>
        ))}
      </select>
      {name && (
        <FilterBox
          label={`Value of ${name}`}
          placeholder="Value"
          className="-ml-px w-28 rounded-l-none"
          value={asked === name ? value!.slice(name.length + 1) : undefined}
          onPick={(wanted) => onPick(wanted && `${name}=${wanted}`)}
        />
      )}
    </span>
  );
}

const SINCE = { silent_for: "Silent for", seen_within: "Seen within" } as const;
type Since = keyof typeof SINCE;

/** The filter by the last check-in: which side of a duration ago, and then the duration, which
 * is asked for once it is whole. No duration is offered: how long is too long depends on how
 * often the product checks in. */
function CheckInFilter({ search, onPick }: { search: DevicesSearch; onPick: (changes: Pick<DevicesSearch, Since>) => void }) {
  const asked: Since | undefined = search.silent_for ? "silent_for" : search.seen_within ? "seen_within" : undefined;
  const held = asked && search[asked];
  const given = { since: asked, amount: "", unit: "d" as Unit, ...parts(held) };
  const [draft, setDraft] = useState(given);
  const [shown, setShown] = useState({ asked, held });
  if (shown.asked !== asked || shown.held !== held) {
    setShown({ asked, held });
    setDraft(given);
  }
  const pick = (picked: typeof given) => {
    setDraft(picked);
    const duration = `${picked.amount}${picked.unit}`;
    const whole = picked.since !== undefined && parts(duration) !== undefined;
    if (whole ? picked.since !== asked || duration !== held : asked !== undefined) {
      onPick({ silent_for: undefined, seen_within: undefined, ...(whole && { [picked.since!]: duration }) });
    }
  };
  return (
    <span className="flex max-w-full">
      <select
        aria-label="Last check-in"
        className={cn(inline, "min-w-0", draft.since && "rounded-r-none")}
        value={draft.since ?? ""}
        onChange={(event) => pick({ ...draft, since: (event.target.value || undefined) as Since | undefined })}
      >
        <option value="">Any last check-in</option>
        {Object.entries(SINCE).map(([value, words]) => (
          <option key={value} value={value}>
            {words}
          </option>
        ))}
      </select>
      {draft.since && (
        <>
          <input
            type="number"
            min={1}
            step={1}
            aria-label={`${SINCE[draft.since]}, how many`}
            className={cn(inline, "-ml-px w-16 min-w-0 rounded-none")}
            value={draft.amount}
            onChange={(event) => setDraft({ ...draft, amount: event.target.value })}
            onBlur={() => pick(draft)}
            onKeyDown={(event) => event.key === "Enter" && pick(draft)}
          />
          <select
            aria-label={`${SINCE[draft.since]}, unit`}
            className={cn(inline, "-ml-px min-w-0 rounded-l-none")}
            value={draft.unit}
            onChange={(event) => pick({ ...draft, unit: event.target.value as Unit })}
          >
            {Object.entries(UNITS).map(([value, { words }]) => (
              <option key={value} value={value}>
                {words}
              </option>
            ))}
          </select>
        </>
      )}
    </span>
  );
}

/** The filter by a flag's reported state, which the flag's page sets and the list has no box
 * for: a chip that names it, and a press that clears it. */
function FlagChip({ flag, state, onClear }: { flag: string; state: DevicesSearch["state"]; onClear: () => void }) {
  const words = state ? `${REPORTED[state]} ${flag}` : `Reported ${flag}`;
  return (
    <span className="inline-flex min-h-8 max-w-72 items-center gap-1 rounded-full border border-outline bg-surface-muted pr-1 pl-3 text-xs">
      <span className="truncate" title={words}>
        {state ? `${REPORTED[state]}:` : "Reported:"} <span className="font-mono">{flag}</span>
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

export function DeviceList() {
  const list = useList(devicesSearch);
  const { ask, search } = list;
  const { project } = search;
  const page = useQuery({
    queryKey: ["devices", search],
    queryFn: () => readPage(search),
    placeholderData: keepPreviousData,
  });
  const { data: session } = useSession(project);
  // The server refuses the definitions to a person with no role.
  const fields = useFields(project, { enabled: session !== undefined && session.role !== null });
  const [typedGroup, setTypedGroup] = useState("");
  const groups = useGroupSearch(project, typedGroup);
  const rows = page.data?.rows ?? [];
  const cut = filtered(search);

  return (
    <>
      <ListFilters list={list} find="Find devices">
        {search.flag !== undefined && <FlagChip flag={search.flag} state={search.state} onClear={() => ask({ flag: undefined, state: undefined })} />}
        <select
          aria-label="Health"
          className={inline}
          value={search.health ?? ""}
          onChange={(event) => ask({ health: (event.target.value || undefined) as DevicesSearch["health"] })}
        >
          <option value="">Any health</option>
          {Object.entries(HEALTH).map(([value, words]) => (
            <option key={value} value={value}>
              {words}
            </option>
          ))}
        </select>
        <FilterBox
          label="Firmware"
          placeholder="Any firmware"
          value={search.firmware}
          suggestions={distinct(rows.map((device) => device.firmware_version))}
          onPick={(firmware) => ask({ firmware })}
        />
        <FilterBox
          label="Hardware"
          placeholder="Any hardware"
          value={search.hardware}
          suggestions={distinct(rows.map((device) => device.hardware_revision))}
          onPick={(hardware) => ask({ hardware })}
        />
        <CheckInFilter search={search} onPick={ask} />
        <FilterBox
          label="Group"
          placeholder="Any group"
          value={search.group}
          suggestions={groups.data?.groups.map((each) => each.name)}
          onType={setTypedGroup}
          onPick={(group) => ask({ group })}
        />
        {((fields.data?.device.length ?? 0) > 0 || search.field) && (
          <FieldFilter names={fields.data?.device ?? []} value={search.field} onPick={(field) => ask({ field })} />
        )}
      </ListFilters>

      {page.isError && <p role="alert">{page.error.message}</p>}
      {page.isPending && <p>Loading…</p>}
      {page.data && (
        <ListTable
          list={list}
          name="Devices"
          page={page.data}
          stale={page.isPlaceholderData}
          columns={columns(project, ask)}
          rowKey={(device) => device.id}
          widths={WIDTHS}
          sorts={SORTS}
          unsorted="id"
          className="min-w-[46rem]"
          empty={
            cut ? (
              <>
                No devices match.
                <Button
                  onClick={() =>
                    ask({
                      q: undefined,
                      health: undefined,
                      firmware: undefined,
                      hardware: undefined,
                      silent_for: undefined,
                      seen_within: undefined,
                      group: undefined,
                      field: undefined,
                      flag: undefined,
                      state: undefined,
                    })
                  }
                >
                  Clear the filters
                </Button>
              </>
            ) : (
              "No device has checked in yet."
            )
          }
          noun={(total) => (total === 1 ? "device" : "devices")}
        />
      )}
    </>
  );
}
