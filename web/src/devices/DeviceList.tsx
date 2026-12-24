/** The devices, a page at a time. The URL holds the list's search, filters and page (IOF-318). */
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { createColumnHelper } from "@tanstack/react-table";
import { useRef, useState } from "react";

import { answered, operator } from "../api/client.ts";
import type { components } from "../api/schema";
import { Ago } from "../components/ago.tsx";
import { inline } from "../components/form.tsx";
import { FilterBox, FilterChip, ListFilters, ListTable, useList, type Features } from "../components/list.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { Button } from "../components/ui/button.tsx";
import { choicesOn } from "../fields/fields.ts";
import { BLANK, ConditionRow } from "../groups/condition-row.tsx";
import { conditionIn, conditionOf, conditionWords, lineOf } from "../groups/conditions.ts";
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
      cell: ({ row: { original } }) => <Version value={original.firmware_version} words="firmware" onPick={(firmware) => ask({ firmware: [firmware] })} />,
    }),
    column.accessor("hardware_revision", {
      header: "Hardware",
      cell: ({ row: { original } }) => <Version value={original.hardware_revision} words="hardware" onPick={(hardware) => ask({ hardware: [hardware] })} />,
    }),
    column.accessor("last_check_in", {
      header: "Last check-in",
      cell: ({ row: { original } }) => <Ago at={original.last_check_in} />,
    }),
  ]);

const WIDTHS = { health: "30%", firmware_version: "14%", hardware_revision: "14%", last_check_in: "14%" };
const SORTS = { id: "id", last_check_in: "last_check_in" };

const distinct = (values: (string | null)[]) => [...new Set(values.filter((value) => value !== null))].sort();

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
 * for. */
function FlagChip({ flag, state, onClear }: { flag: string; state: DevicesSearch["state"]; onClear: () => void }) {
  return (
    <FilterChip words={state ? `${REPORTED[state]} ${flag}` : `Reported ${flag}`} onClear={onClear}>
      {state ? `${REPORTED[state]}:` : "Reported:"} <span className="font-mono">{flag}</span>
    </FilterChip>
  );
}

/** The filter by a version, of which a device has any: a box that adds one, and a chip for
 * each. */
function VersionsFilter(props: { label: string; values: string[] | undefined; seen: string[]; onPick: (values: string[] | undefined) => void }) {
  const { label, values = [], seen, onPick } = props;
  return (
    <>
      <FilterBox
        label={label}
        placeholder={values.length > 0 ? `Another ${label.toLowerCase()}` : `Any ${label.toLowerCase()}`}
        value={undefined}
        adds
        suggestions={seen.filter((value) => !values.includes(value))}
        onPick={(value) => value !== undefined && !values.includes(value) && onPick([...values, value])}
      />
      {values.map((value) => (
        <FilterChip key={value} words={`${label} ${value}`} onClear={() => onPick(values.filter((each) => each !== value))}>
          {label}: <span className="font-mono">{value}</span>
        </FilterChip>
      ))}
    </>
  );
}

/** The versions the pages shown so far have had, as a filter by one leaves no other to suggest. */
function useSeen(values: (string | null)[]): string[] {
  const [seen, setSeen] = useState<string[]>([]);
  const all = distinct([...seen, ...values]);
  if (all.length > seen.length) setSeen(all);
  return all;
}

/** The form that adds a condition to the list, under the filters while it is asked for. */
function AddCondition({
  fields,
  onAdd,
  onClose,
}: {
  fields: components["schemas"]["FieldDefinitions"] | undefined;
  onAdd: (line: string) => void;
  onClose: () => void;
}) {
  const [draft, setDraft] = useState(BLANK);
  const condition = conditionOf(draft);
  return (
    <form
      aria-label="Add condition"
      className="flex max-w-3xl flex-wrap items-start gap-1.5"
      onSubmit={(event) => {
        event.preventDefault();
        if (condition) onAdd(lineOf(condition));
      }}
      onKeyDown={(event) => event.key === "Escape" && onClose()}
    >
      <ConditionRow
        autoFocus
        draft={draft}
        fields={fields?.device ?? []}
        versions={fields?.versions ?? []}
        choices={choicesOn(fields, "device")}
        onChange={setDraft}
        onRemove={onClose}
      />
      <Button type="submit" disabled={!condition}>
        Apply
      </Button>
    </form>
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
  const firmware = useSeen(rows.map((device) => device.firmware_version));
  const hardware = useSeen(rows.map((device) => device.hardware_revision));
  const { where = [] } = search;
  const [adding, setAdding] = useState(false);
  const adds = useRef<HTMLButtonElement>(null);
  /** Puts the condition's form away, and the focus back on what opened it. */
  const closed = (changes?: Partial<DevicesSearch>) => {
    setAdding(false);
    adds.current?.focus();
    if (changes) ask(changes);
  };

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
        <VersionsFilter label="Firmware" values={search.firmware} seen={firmware} onPick={(firmware) => ask({ firmware })} />
        <VersionsFilter label="Hardware" values={search.hardware} seen={hardware} onPick={(hardware) => ask({ hardware })} />
        <CheckInFilter search={search} onPick={ask} />
        <FilterBox
          label="Group"
          placeholder="Any group"
          value={search.group}
          suggestions={groups.data?.groups.map((each) => each.name)}
          onType={setTypedGroup}
          onPick={(group) => ask({ group })}
        />
        {where.map((line) => {
          const condition = conditionIn(line);
          const words = condition ? conditionWords(condition) : line;
          return (
            <FilterChip key={line} words={words} onClear={() => ask({ where: where.filter((each) => each !== line) })}>
              {words}
            </FilterChip>
          );
        })}
        <button
          type="button"
          ref={adds}
          aria-expanded={adding}
          className={cn(inline, "cursor-pointer hover:bg-surface-hover")}
          onClick={() => setAdding(!adding)}
        >
          Add condition
        </button>
      </ListFilters>
      {adding && <AddCondition fields={fields.data} onAdd={(line) => closed({ where: [...where, line] })} onClose={() => closed()} />}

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
                      where: undefined,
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
