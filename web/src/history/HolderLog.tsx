/** The change log of one key or person, by their ID, a page at a time as History is (IOF-318). */
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { createColumnHelper } from "@tanstack/react-table";

import { answered, operator } from "../api/client.ts";
import { Ago } from "../components/ago.tsx";
import { useList, ListTable, type Features } from "../components/list.tsx";
import { SectionHeading } from "../components/page-heading.tsx";
import { may, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { PAGE_SIZE, text, type ListSearch } from "../lib/search.ts";
import { Said } from "./Said.tsx";
import type { Entry } from "./words.ts";

const search = (given: Record<string, unknown>): ListSearch => ({ project: text(given.project), cursor: text(given.cursor) });

const column = createColumnHelper<Features, Entry>();

export function HolderLog({ kind, id }: { kind: "key" | "person"; id: number }) {
  const project = useProject();
  const { data: session } = useSession(project);
  const list = useList(search);
  const readable = may(session, "change-log.read");
  const page = useQuery({
    queryKey: ["change-log", "holder", project, kind, id, list.search.cursor],
    enabled: readable,
    placeholderData: keepPreviousData,
    queryFn: async () => {
      const query = { limit: PAGE_SIZE, by_kind: kind, by_id: id, sort: "-id" as const, cursor: list.search.cursor };
      const read = await answered(operator(project).GET("/v1/change-log", { params: { query } }));
      return { rows: read.entries, total: read.total ?? read.entries.length, next: read.next_cursor };
    },
  });
  const columns = column.columns([
    column.accessor("id", { header: "When", cell: ({ row: { original } }) => <Ago at={original.at} /> }),
    column.display({
      id: "change",
      header: "Change",
      cell: ({ row: { original } }) => (
        <span className="[overflow-wrap:anywhere]">
          <Said entry={original} project={project} />
        </span>
      ),
    }),
  ]);
  return (
    <>
      <SectionHeading>Changes made</SectionHeading>
      {!readable && session && <p>You can't see the project's history.</p>}
      {page.isError && <p role="alert">{page.error.message}</p>}
      {readable && page.isPending && <p>Loading…</p>}
      {page.data && (
        <ListTable
          list={list}
          name="Changes made"
          page={page.data}
          stale={page.isPlaceholderData}
          columns={columns}
          rowKey={(entry) => String(entry.id)}
          widths={{ id: "110px" }}
          sorts={{}}
          unsorted="-id"
          className="min-w-[30rem]"
          empty="Nothing yet."
          noun={(total) => (total === 1 ? "change" : "changes")}
        />
      )}
    </>
  );
}
