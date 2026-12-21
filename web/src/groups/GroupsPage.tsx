/** The groups: one line a group, with how many devices it holds and which, searched, sorted
 * and paged by the server (IOF-318). */
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { createColumnHelper } from "@tanstack/react-table";
import { useState } from "react";

import { answered, operator } from "../api/client.ts";
import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { ListFilters, ListTable, useList, type Features } from "../components/list.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { count } from "../lib/count.ts";
import { may, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { conditionsOf, conditionWords, type Group } from "./conditions.ts";
import { AddDevices, CreateGroup, RemoveDevices, SetConditions } from "./dialogs.tsx";
import { groupsQuery, groupsSearch, type GroupsSearch } from "./search.ts";

/** The IDs a row names before it is cut off to fit. */
const NAMED = 12;

async function readPage(search: GroupsSearch) {
  const read = await answered(operator(search.project).GET("/v1/groups", { params: { query: groupsQuery(search) } }));
  return { rows: read.groups, total: read.total ?? read.groups.length, next: read.next_cursor };
}

/** The conditions that decide a group's devices, in one line, or the devices of one that lists them. */
function conditionsLine(group: Group): string {
  const conditions = conditionsOf(group);
  if (conditions.length > 0) return conditions.map(conditionWords).join(group.any ? " or " : " and ");
  if (group.devices.length === 0) return "None: no devices yet";
  const more = group.devices.length > NAMED ? ", …" : "";
  return `None: lists ${group.devices.slice(0, NAMED).join(", ")}${more}`;
}

const column = createColumnHelper<Features, Group>();

const columns = (project: string | undefined) =>
  column.columns([
    column.accessor("name", {
      header: "Group",
      cell: ({ row: { original } }) => (
        <Link
          to="/groups/$name"
          params={{ name: original.name }}
          search={{ project }}
          className="block truncate font-semibold text-primary no-underline hover:underline"
          title={original.name}
        >
          {original.name}
        </Link>
      ),
    }),
    column.accessor("devices", {
      header: "Devices",
      cell: ({ row: { original } }) => <span className="tabular-nums">{count(original.devices.length)}</span>,
    }),
    column.display({
      id: "conditions",
      header: "Conditions",
      cell: ({ row: { original } }) => {
        const line = conditionsLine(original);
        return (
          <span className="block truncate text-xs text-ink-muted" title={line}>
            {line}
          </span>
        );
      },
    }),
    column.accessor("created_at", {
      header: "Created",
      cell: ({ row: { original } }) => <Ago at={original.created_at} />,
    }),
  ]);

function GroupList() {
  const list = useList(groupsSearch);
  const { search } = list;
  const page = useQuery({
    queryKey: ["groups", "page", search],
    queryFn: () => readPage(search),
    placeholderData: keepPreviousData,
  });
  return (
    <>
      <ListFilters list={list} find="Find groups" />
      {page.isError && <p role="alert">{page.error.message}</p>}
      {page.isPending && <p>Loading…</p>}
      {page.data && (
        <ListTable
          list={list}
          name="Groups"
          page={page.data}
          stale={page.isPlaceholderData}
          columns={columns(search.project)}
          rowKey={(group) => group.name}
          widths={{ devices: "92px", conditions: "50%", created_at: "12%" }}
          sorts={{ name: "name", created_at: "created_at" }}
          unsorted="name"
          className="min-w-[40rem]"
          empty={search.q ? "No groups match." : "No groups yet."}
          noun={(total) => (total === 1 ? "group" : "groups")}
        />
      )}
    </>
  );
}

export function GroupsPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  const [asked, setAsked] = useState<"create" | "add" | "remove" | "conditions">();
  if (!session) return <PageHeader title="Groups" />;
  const reads = may(session, "devices.read");
  const manages = may(session, "groups.manage");
  const context = { project, csrf: session.csrf, onClose: () => setAsked(undefined) };
  return (
    <>
      <PageHeader title="Groups">
        {/* With no list to open a group from, its changes are made here by its name. */}
        {manages && !reads && (
          <>
            <ChangeButton offer="Add devices to a group" onClick={() => setAsked("add")}>
              Add devices
            </ChangeButton>
            <ChangeButton offer="Remove devices from a group" onClick={() => setAsked("remove")}>
              Remove devices
            </ChangeButton>
            <ChangeButton offer="Set the conditions of a group" onClick={() => setAsked("conditions")}>
              Set conditions
            </ChangeButton>
          </>
        )}
        {manages && (
          <ChangeButton offer="Create group" variant="primary" onClick={() => setAsked("create")}>
            Create
          </ChangeButton>
        )}
      </PageHeader>
      <p className="text-ink-muted">Sets of devices, chosen by hand or matched by their fields, that a flag can be turned on or off for.</p>
      {reads ? <GroupList /> : <p>You can't see groups.</p>}
      {asked === "create" && <CreateGroup {...context} reads={reads} />}
      {asked === "add" && <AddDevices {...context} />}
      {asked === "remove" && <RemoveDevices {...context} />}
      {asked === "conditions" && <SetConditions {...context} />}
    </>
  );
}
