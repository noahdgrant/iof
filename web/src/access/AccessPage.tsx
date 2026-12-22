/** Who may do what in the project: the people who sign in and the live keys, each a list
 * searched, sorted and paged by the server (IOF-318). */
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { createColumnHelper } from "@tanstack/react-table";
import { useState, type ReactNode } from "react";

import { answered, operator } from "../api/client.ts";
import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { ListFilters, ListTable, useList, type Features } from "../components/list.tsx";
import { PageHeader, SectionHeading } from "../components/page-heading.tsx";
import { RoleBadge } from "../components/role-badge.tsx";
import { ShownOnce } from "../components/secret.tsx";
import { may, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { shownRole, type Holder, type Key, type Person } from "./describe.ts";
import { CreateKey } from "./dialogs.tsx";
import { keysQuery, keysSearch, peopleQuery, peopleSearch, type KeysSearch, type PeopleSearch } from "./search.ts";

type Ask = { kind: "create" } | { kind: "made"; name: string; key: string };

const Line = ({ children }: { children: string }) => (
  <span className="block truncate" title={children}>
    {children}
  </span>
);

/** Its name, which opens its page, over the ID that `iof` and a team's members name it by. */
const Named = ({
  to,
  name,
  id,
  project,
  title = name,
}: {
  to: "/people/$id" | "/keys/$id";
  name: string;
  id: number;
  project: string | undefined;
  title?: string;
}) => (
  <div className="min-w-0" title={title}>
    <Link to={to} params={{ id: String(id) }} search={{ project }} className="block truncate font-semibold text-primary no-underline hover:underline">
      {name}
    </Link>
    <span className="block text-xs text-ink-muted">ID {id}</span>
  </div>
);

const RoleOf = ({ holder }: { holder: Holder & { kind?: Key["kind"] } }) => (
  <RoleBadge role={holder.role} systemAdmin={holder.system_admin}>
    {shownRole(holder)}
  </RoleBadge>
);

/** The column that says what a person or a key may do in the project. */
const roles = <Row extends Holder & { kind?: Key["kind"] }>() =>
  createColumnHelper<Features, Row>().display({ id: "role", header: "Role", cell: ({ row: { original } }) => <RoleOf holder={original} /> });

const WIDTHS = { role: "20%", from: "18%", last_sign_in: "16%", created_by: "20%", created_at: "16%" };

const person = createColumnHelper<Features, Person>();

const peopleColumns = (project: string | undefined) =>
  person.columns([
    person.accessor("name", {
      header: "Person",
      cell: ({ row: { original } }) => (
        <Named to="/people/$id" name={original.name} id={original.id} project={project} title={`${original.subject} at ${original.issuer}`} />
      ),
    }),
    roles<Person>(),
    person.display({
      id: "from",
      header: "Access from",
      cell: ({ row: { original } }) =>
        // A system admin's access comes from neither, and neither does that of no role.
        original.system_admin || original.role === null ? "—" : original.access_from === "provider" ? "Identity provider" : "IoF",
    }),
    person.accessor("last_sign_in", {
      header: "Last sign-in",
      cell: ({ row: { original } }) => <Ago at={original.last_sign_in} />,
    }),
  ]);

const key = createColumnHelper<Features, Key>();

const keyColumns = (project: string | undefined) =>
  key.columns([
    key.accessor("name", {
      header: "Key",
      cell: ({ row: { original } }) => <Named to="/keys/$id" name={original.name} id={original.id} project={project} />,
    }),
    roles<Key>(),
    key.accessor("created_by", { header: "Created by", cell: ({ row: { original } }) => <Line>{original.created_by}</Line> }),
    key.accessor("created_at", { header: "Created", cell: ({ row: { original } }) => <Ago at={original.created_at} /> }),
  ]);

async function readPeople(search: PeopleSearch) {
  const read = await answered(operator(search.project).GET("/v1/people", { params: { query: peopleQuery(search) } }));
  return { rows: read.people, total: read.total ?? read.people.length, next: read.next_cursor };
}

async function readKeys(search: KeysSearch) {
  const read = await answered(operator(search.project).GET("/v1/keys", { params: { query: keysQuery(search) } }));
  return { rows: read.keys, total: read.total ?? read.keys.length, next: read.next_cursor };
}

function People() {
  const list = useList(peopleSearch);
  const { search } = list;
  const page = useQuery({
    queryKey: ["people", "page", search],
    queryFn: () => readPeople(search),
    placeholderData: keepPreviousData,
  });
  return (
    <>
      <SectionHeading>People</SectionHeading>
      <ListFilters list={list} find="Find people" />
      {page.isError && <p role="alert">{page.error.message}</p>}
      {page.isPending && <p>Loading…</p>}
      {page.data && (
        <ListTable
          list={list}
          name="People"
          page={page.data}
          stale={page.isPlaceholderData}
          columns={peopleColumns(search.project)}
          rowKey={({ id }) => String(id)}
          widths={WIDTHS}
          sorts={{ name: "name", last_sign_in: "last_sign_in" }}
          unsorted="name"
          className="min-w-[44rem]"
          empty={search.q ? "No people match." : "Nobody has signed in yet."}
          noun={(total) => (total === 1 ? "person" : "people")}
        />
      )}
    </>
  );
}

function Keys({ children }: { children: ReactNode }) {
  const list = useList(keysSearch, "keys");
  const { search } = list;
  const page = useQuery({
    queryKey: ["keys", "page", search],
    queryFn: () => readKeys(search),
    placeholderData: keepPreviousData,
  });
  return (
    <>
      <div className="flex items-end gap-2.5">
        <div className="mr-auto">
          <SectionHeading>Keys</SectionHeading>
        </div>
        {children}
      </div>
      <ListFilters list={list} find="Find keys" />
      {page.isError && <p role="alert">{page.error.message}</p>}
      {page.isPending && <p>Loading…</p>}
      {page.data && (
        <ListTable
          list={list}
          name="Keys"
          page={page.data}
          stale={page.isPlaceholderData}
          columns={keyColumns(search.project)}
          rowKey={({ id }) => String(id)}
          widths={WIDTHS}
          sorts={{ name: "name", created_at: "created_at" }}
          unsorted="name"
          className="min-w-[44rem]"
          empty={search.q ? "No keys match." : "No keys yet."}
          noun={(total) => (total === 1 ? "key" : "keys")}
        />
      )}
    </>
  );
}

export function AccessPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  const [asked, setAsked] = useState<Ask>();
  if (!session) return <PageHeader title="Access" />;
  const people = may(session, "people.manage");
  const keys = may(session, "keys.manage");
  const context = { session, project, csrf: session.csrf, onClose: () => setAsked(undefined) };
  return (
    <>
      <PageHeader title="Access" />
      {people && <People />}
      {keys && (
        <Keys>
          <ChangeButton offer="Create key" variant="primary" onClick={() => setAsked({ kind: "create" })}>
            Create
          </ChangeButton>
        </Keys>
      )}
      {!people && !keys && <p>You can't see who has access.</p>}
      {asked?.kind === "create" && <CreateKey {...context} onMade={({ name, key }) => setAsked({ kind: "made", name, key })} />}
      {asked?.kind === "made" && <ShownOnce label={`Key ${asked.name}`} value={asked.key} onClose={context.onClose} />}
    </>
  );
}
