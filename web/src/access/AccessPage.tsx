/** Who may do what in the project: the people who sign in and the live keys, each a list
 * searched, sorted and paged by the server (IOF-318). */
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { createColumnHelper } from "@tanstack/react-table";
import { useState, type ReactNode } from "react";

import { answered, operator, type Role, type Session } from "../api/client.ts";
import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { ListFilters, ListTable, useList, type Features } from "../components/list.tsx";
import { PageHeader, SectionHeading } from "../components/page-heading.tsx";
import { RowMenu, type RowChange } from "../components/row-menu.tsx";
import { ShownOnce } from "../components/secret.tsx";
import { Badge, type Kind } from "../components/ui/badge.tsx";
import { may, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { shownRole, type Holder, type Key, type Person } from "./describe.ts";
import { CreateKey, RevokeKey, SetAccess, SetSystemAdmin } from "./dialogs.tsx";
import { keysQuery, keysSearch, peopleQuery, peopleSearch, type KeysSearch, type PeopleSearch } from "./search.ts";

type Ask =
  | { kind: "person"; person: Person }
  | { kind: "system-admin"; person: Person }
  | { kind: "key"; operatorKey: Key }
  | { kind: "revoke"; revoked: Key }
  | { kind: "create" }
  | { kind: "made"; name: string; key: string };

const Line = ({ children }: { children: string }) => (
  <span className="block truncate" title={children}>
    {children}
  </span>
);

/** Its name, over the ID that `iof` and a team's members name it by. */
const Named = ({ name, id, title = name }: { name: string; id: number; title?: string }) => (
  <div className="min-w-0" title={title}>
    <span className="block truncate font-semibold">{name}</span>
    <span className="block text-xs text-ink-muted">ID {id}</span>
  </div>
);

/** The badge colour of each role, one for each. */
const BADGES: Record<Role, Kind> = { viewer: "info", editor: "good", project_admin: "warn" };

function RoleOf({ holder }: { holder: Holder & { kind?: Key["kind"] } }) {
  const role = shownRole(holder);
  if (holder.system_admin) return <Badge kind="crit">{role}</Badge>;
  return <Badge kind={holder.role === null ? "neutral" : BADGES[holder.role]}>{role}</Badge>;
}

/** The column that says what a person or a key may do in the project. */
const roles = <Row extends Holder & { kind?: Key["kind"] }>() =>
  createColumnHelper<Features, Row>().display({ id: "role", header: "Role", cell: ({ row: { original } }) => <RoleOf holder={original} /> });

const WIDTHS = { role: "20%", from: "18%", last_sign_in: "16%", created_by: "20%", created_at: "16%", changes: "52px" };

const person = createColumnHelper<Features, Person>();

const peopleColumns = (session: Session, ask: (asked: Ask) => void) =>
  person.columns([
    person.accessor("name", {
      header: "Person",
      cell: ({ row: { original } }) => <Named name={original.name} id={original.id} title={`${original.subject} at ${original.issuer}`} />,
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
    person.display({
      id: "changes",
      header: () => <span className="sr-only">Changes</span>,
      cell: ({ row: { original } }) => {
        const changes: RowChange[] = [];
        // The role of a system admin is not set in a project.
        if (!original.system_admin) changes.push({ label: "Set access", onSelect: () => ask({ kind: "person", person: original }) });
        if (session.system_admin) {
          changes.push({
            label: original.system_admin ? "Remove system admin" : "Make system admin",
            danger: original.system_admin,
            onSelect: () => ask({ kind: "system-admin", person: original }),
          });
        }
        return <RowMenu of={original.name} changes={changes} />;
      },
    }),
  ]);

const key = createColumnHelper<Features, Key>();

const keyColumns = (ask: (asked: Ask) => void) =>
  key.columns([
    key.accessor("name", { header: "Key", cell: ({ row: { original } }) => <Named name={original.name} id={original.id} /> }),
    roles<Key>(),
    key.accessor("created_by", { header: "Created by", cell: ({ row: { original } }) => <Line>{original.created_by}</Line> }),
    key.accessor("created_at", { header: "Created", cell: ({ row: { original } }) => <Ago at={original.created_at} /> }),
    key.display({
      id: "changes",
      header: () => <span className="sr-only">Changes</span>,
      cell: ({ row: { original } }) => {
        const changes: RowChange[] = [{ label: "Revoke", danger: true, onSelect: () => ask({ kind: "revoke", revoked: original }) }];
        // A connector key and a system admin key have no role to set.
        if (original.kind === "operator" && !original.system_admin) {
          changes.unshift({ label: "Set access", onSelect: () => ask({ kind: "key", operatorKey: original }) });
        }
        return <RowMenu of={original.name} changes={changes} />;
      },
    }),
  ]);

async function readPeople(search: PeopleSearch) {
  const read = await answered(operator(search.project).GET("/v1/people", { params: { query: peopleQuery(search) } }));
  return { rows: read.people, total: read.total ?? read.people.length, next: read.next_cursor };
}

async function readKeys(search: KeysSearch) {
  const read = await answered(operator(search.project).GET("/v1/keys", { params: { query: keysQuery(search) } }));
  return { rows: read.keys, total: read.total ?? read.keys.length, next: read.next_cursor };
}

function People({ session, ask }: { session: Session; ask: (asked: Ask) => void }) {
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
          columns={peopleColumns(session, ask)}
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

function Keys({ ask, children }: { ask: (asked: Ask) => void; children: ReactNode }) {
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
          columns={keyColumns(ask)}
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
      {people && <People session={session} ask={setAsked} />}
      {keys && (
        <Keys ask={setAsked}>
          <ChangeButton offer="Create key" variant="primary" onClick={() => setAsked({ kind: "create" })}>
            Create
          </ChangeButton>
        </Keys>
      )}
      {!people && !keys && <p>You can't see who has access.</p>}
      {asked?.kind === "person" && <SetAccess {...context} person={asked.person} />}
      {asked?.kind === "key" && <SetAccess {...context} operatorKey={asked.operatorKey} />}
      {asked?.kind === "system-admin" && <SetSystemAdmin {...context} person={asked.person} />}
      {asked?.kind === "revoke" && <RevokeKey {...context} revoked={asked.revoked} />}
      {asked?.kind === "create" && <CreateKey {...context} onMade={({ name, key }) => setAsked({ kind: "made", name, key })} />}
      {asked?.kind === "made" && <ShownOnce label={`Key ${asked.name}`} value={asked.key} onClose={context.onClose} />}
    </>
  );
}
