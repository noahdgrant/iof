/** The change log: every change to the project, newest first, in words, with what was
 * recorded on request. Searched, filtered and paged by the server (IOF-42, IOF-318). */
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { createColumnHelper } from "@tanstack/react-table";
import { ChevronRight } from "lucide-react";
import { useState } from "react";

import { answered, operator } from "../api/client.ts";
import { Ago } from "../components/ago.tsx";
import { inline } from "../components/form.tsx";
import { FilterBox, ListFilters, ListTable, useList, type Features } from "../components/list.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { OPENS_ROW } from "../lib/moving.ts";
import { may, mayEverywhere, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { utc } from "../lib/time.ts";
import { Said } from "./Said.tsx";
import { logQuery, logSearch, UNSORTED, type LogSearch } from "./search.ts";
import { sections, type Action, type Entry } from "./words.ts";

async function readPage(search: LogSearch) {
  const read = await answered(operator(search.project).GET("/v1/change-log", { params: { query: logQuery(search) } }));
  return { rows: read.entries, total: read.total ?? read.entries.length, next: read.next_cursor };
}

/** How many names a filter suggests for what is typed. */
const SUGGESTED = 20;

/** The entry as the server recorded it. */
const Recorded = ({ entry }: { entry: Entry }) => (
  <div className="flex flex-col gap-1.5 text-xs">
    <p className="flex flex-wrap gap-x-5 text-ink-muted">
      <span>{utc(entry.at)}</span>
      <span>
        By {entry.by_kind}
        {entry.by_id ? ` ${entry.by_id}` : ""}
      </span>
      <span>
        Action <code className="font-mono text-ink">{entry.action}</code>
      </span>
    </p>
    <pre className="overflow-x-auto font-mono whitespace-pre-wrap [overflow-wrap:anywhere]">{JSON.stringify(entry.detail, null, 2)}</pre>
  </div>
);

const column = createColumnHelper<Features, Entry>();

interface Cells {
  project: string | undefined;
  open: ReadonlySet<number>;
  toggle: (id: number) => void;
  filterBy: (name: string) => void;
}

const columns = ({ project, open, toggle, filterBy }: Cells) =>
  column.columns([
    column.accessor("id", {
      header: "When",
      cell: ({ row: { original } }) => <Ago at={original.at} />,
    }),
    column.accessor("by", {
      header: "Who",
      cell: ({ row: { original } }) => (
        // The padding keeps a focus ring inside what the cell does not cut off.
        <div className="-m-1 flex items-baseline gap-1.5 overflow-hidden p-1">
          <button
            type="button"
            title={original.by}
            className="min-w-0 cursor-pointer truncate font-semibold hover:text-primary hover:underline"
            onClick={() => filterBy(original.by)}
          >
            {original.by}
          </button>
          {original.by_kind !== "person" && original.by_kind !== original.by && (
            <span className="text-xs text-ink-muted">{original.by_kind}</span>
          )}
        </div>
      ),
    }),
    column.display({
      id: "change",
      header: "Change",
      cell: ({ row: { original } }) => (
        <span className="[overflow-wrap:anywhere]">
          <Said entry={original} project={project} />
        </span>
      ),
    }),
    column.display({
      id: "detail",
      header: () => <span className="sr-only">Detail</span>,
      cell: ({ row: { original } }) => (
        <button
          {...OPENS_ROW}
          type="button"
          aria-label={`Detail of change ${original.id}`}
          aria-expanded={open.has(original.id)}
          title="Detail"
          onClick={() => toggle(original.id)}
          className="group grid size-6 cursor-pointer place-items-center rounded-md text-ink-muted hover:bg-surface-muted hover:text-primary"
        >
          <ChevronRight aria-hidden="true" className="size-4 transition-transform group-aria-expanded:rotate-90" />
        </button>
      ),
    }),
  ]);

function Log({ readsPeople }: { readsPeople: boolean }) {
  const list = useList(logSearch);
  const { search, ask } = list;
  const { project } = search;
  const filtered = Boolean(search.q || search.flag || search.by || search.action);
  const page = useQuery({
    queryKey: ["change-log", search],
    queryFn: () => readPage(search),
    placeholderData: keepPreviousData,
    // Of a long log, only the newest changes are cheap to read.
    ...((filtered || search.cursor || search.sort) && { refetchInterval: false }),
  });
  const [open, setOpen] = useState<ReadonlySet<number>>(new Set());
  const toggle = (id: number) => {
    const next = new Set(open);
    if (!next.delete(id)) next.add(id);
    setOpen(next);
  };

  const [flagTyped, setFlagTyped] = useState(search.flag ?? "");
  const flags = useQuery({
    queryKey: ["flags", project, "suggest", flagTyped],
    refetchInterval: false,
    queryFn: async () =>
      (await answered(operator(project).GET("/v1/flags", { params: { query: { q: flagTyped || undefined, limit: SUGGESTED } } }))).flags,
  });
  const [nameTyped, setNameTyped] = useState(search.by ?? "");
  const people = useQuery({
    queryKey: ["people", project, "suggest", nameTyped],
    enabled: readsPeople,
    refetchInterval: false,
    queryFn: async () =>
      (await answered(operator(project).GET("/v1/people", { params: { query: { q: nameTyped || undefined, limit: SUGGESTED } } }))).people,
  });
  // A key and a plugin make changes too, so those seen here are suggested with the people.
  const names = [...new Set([...(page.data?.rows ?? []).map(({ by }) => by), ...(people.data ?? []).map(({ name }) => name)])].sort();

  return (
    <>
      <ListFilters list={list} find="Find changes">
        <FilterBox
          label="Flag"
          placeholder="Any flag"
          value={search.flag}
          suggestions={flags.data?.map(({ name }) => name)}
          onType={setFlagTyped}
          onPick={(flag) => ask({ flag })}
        />
        <FilterBox
          label="Who"
          placeholder="Anyone"
          value={search.by}
          suggestions={names}
          onType={setNameTyped}
          onPick={(by) => ask({ by })}
        />
        <select
          aria-label="Action"
          className={inline}
          value={search.action ?? ""}
          onChange={(event) => ask({ action: (event.target.value || undefined) as Action | undefined })}
        >
          <option value="">Any action</option>
          {sections().map(({ section, actions }) => (
            <optgroup key={section} label={section}>
              {actions.map(({ action, label }) => (
                <option key={action} value={action}>
                  {label}
                </option>
              ))}
            </optgroup>
          ))}
        </select>
      </ListFilters>
      {page.isError && <p role="alert">{page.error.message}</p>}
      {page.isPending && <p>Loading…</p>}
      {page.data && (
        <ListTable
          list={list}
          name="Changes"
          page={page.data}
          stale={page.isPlaceholderData}
          columns={columns({ project, open, toggle, filterBy: (by) => ask({ by }) })}
          rowKey={(entry) => String(entry.id)}
          below={(entry) => open.has(entry.id) && <Recorded entry={entry} />}
          widths={{ id: "110px", by: "20%", detail: "48px" }}
          sorts={{ id: "id" }}
          unsorted={UNSORTED}
          className="min-w-[40rem]"
          empty={filtered ? "No changes match." : "No changes yet."}
          noun={(total) => (total === 1 ? "change" : "changes")}
        />
      )}
    </>
  );
}

export function ChangeLogPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  return (
    <>
      <PageHeader title="Change log" />
      {/* The log names devices and groups, so the server refuses a person limited to some. */}
      {session &&
        (mayEverywhere(session, "change-log.read") ? (
          <Log readsPeople={may(session, "people.manage")} />
        ) : (
          <p>You can't see the change log.</p>
        ))}
    </>
  );
}
