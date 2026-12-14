/** The changes to who may do what: a person's or a key's role and limits, making and
 * revoking keys, and who manages the install. */
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { answered, operator, type Session } from "../api/client.ts";
import type { components } from "../api/schema";
import { CheckList } from "../components/check-list.tsx";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { cn } from "../lib/cn.ts";
import { may } from "../lib/person.ts";
import { REFRESH_MS } from "../lib/polling.ts";
import { useRoles } from "../lib/reads.ts";
import { accessOf, draftOf, lacks, whole, type Draft, type Holder, type Key, type Person } from "./describe.ts";

type Asked = Context & { session: Session };

/** How many groups a search of them answers. */
const FOUND = 20;

/** The groups a limit names: picked from those the person may see, or else typed in. */
function Groups({ picked, session, project, onPick }: { picked: string[]; session: Session; project: string | undefined; onPick: (groups: string[]) => void }) {
  const [typed, setTyped] = useState("");
  const own = session.groups;
  const reads = may(session, "devices.read");
  const read = useQuery({
    queryKey: ["groups", project, "suggest", typed],
    enabled: own === null && reads,
    placeholderData: keepPreviousData,
    queryFn: () => answered(operator(project).GET("/v1/groups", { params: { query: { q: typed || undefined, limit: FOUND } } })),
  });
  const [lines, setLines] = useState(picked.join("\n"));
  if (own === null && !reads) {
    return (
      <Labelled label="Groups, one a line">
        <textarea
          rows={4}
          spellCheck={false}
          className={cn(field, "block resize-y")}
          value={lines}
          onChange={(event) => {
            setLines(event.target.value);
            onPick([...new Set(event.target.value.split("\n").map((line) => line.trim()).filter(Boolean))]);
          }}
        />
      </Labelled>
    );
  }
  const names = own ? own.filter((name) => name.toLowerCase().includes(typed.toLowerCase())) : (read.data?.groups.map(({ name }) => name) ?? []);
  const choice = (name: string) => ({ id: name, name });
  return (
    <>
      <CheckList
        label="Groups"
        picked={picked.map(choice)}
        found={names.map(choice)}
        more={read.data?.next_cursor !== undefined}
        onPick={(groups) => onPick(groups.map(({ name }) => name))}
        onSearch={setTyped}
        empty={read.isPending && own === null ? "Loading…" : "No groups yet."}
      />
      {read.error && <p role="alert">{read.error.message}</p>}
    </>
  );
}

/** The role and the two limits, of which a person is offered those within their own. */
function AccessFields({ draft, held, session, project, onChange }: { draft: Draft; held?: string | null; session: Session; project: string | undefined; onChange: (draft: Draft) => void }) {
  const roles = useRoles(project);
  // The role it has stays in the list, so that the form starts with it.
  const offered = (roles.data?.roles ?? []).filter((role) => role.name === held || lacks(session, role).length === 0);
  return (
    <>
      <Labelled label="Role">
        <select data-start required className={field} value={draft.role} onChange={(event) => onChange({ ...draft, role: event.target.value })}>
          <option value="">Choose a role</option>
          {offered.map(({ name }) => (
            <option key={name}>{name}</option>
          ))}
        </select>
      </Labelled>
      {roles.error && <p role="alert">{roles.error.message}</p>}
      <Labelled label="Devices">
        <select className={field} value={draft.limited ? "groups" : "all"} onChange={(event) => onChange({ ...draft, limited: event.target.value === "groups" })}>
          {session.groups === null && <option value="all">Every device</option>}
          <option value="groups">Only devices in some groups</option>
        </select>
      </Labelled>
      {draft.limited && <Groups picked={draft.groups} session={session} project={project} onPick={(groups) => onChange({ ...draft, groups })} />}
      <Labelled label="Flags">
        <select className={field} value={draft.ownFlags ? "own" : "all"} onChange={(event) => onChange({ ...draft, ownFlags: event.target.value === "own" })}>
          {!session.own_flags && <option value="all">Every flag</option>}
          <option value="own">Only flags owned directly or through a team</option>
        </select>
      </Labelled>
    </>
  );
}

/** The role and limits `holder` has now, which its row may no longer be on the page to say. */
function useLast(kind: "person" | "key", holder: Holder & { id: number; name: string }, project: string | undefined) {
  const query = { q: holder.name };
  const { data } = useQuery({
    queryKey: ["access", project, kind, holder.id],
    gcTime: 0,
    refetchInterval: REFRESH_MS,
    queryFn: async () => {
      const held: (Holder & { id: number })[] =
        kind === "person"
          ? (await answered(operator(project).GET("/v1/people", { params: { query } }))).people
          : (await answered(operator(project).GET("/v1/keys", { params: { query: { ...query, revoked: "false" } } }))).keys;
      return held.find(({ id }) => id === holder.id) ?? null;
    },
  });
  const now = data === undefined ? holder : data;
  return now && { role: now.role, groups: now.groups, own_flags: now.own_flags };
}

/** Sets the role and limits of a person or a key, starting with what it has. */
export function SetAccess({ person, operatorKey, session, project, csrf, onClose }: Asked & { person?: Person; operatorKey?: Key }) {
  const holder = (person ?? operatorKey)!;
  const [draft, setDraft] = useState(() => draftOf(session, holder));
  const last = useLast(person ? "person" : "key", holder, project);
  const role = useRoles(project).data?.roles.find(({ name }) => name === draft.role);
  const beyond = role ? lacks(session, role) : [];
  const at = { params: { path: { id: holder.id } }, headers: { "X-IoF-CSRF": csrf }, body: accessOf(draft) };
  const same = JSON.stringify(accessOf(draft)) === JSON.stringify(accessOf(draftOf(session, holder)));
  return (
    <ChangeDialog
      title={`Set the access of ${holder.name}`}
      project={project}
      onClose={onClose}
      label="Save"
      ready={whole(draft) && !same && beyond.length === 0}
      refused={beyond.length > 0 ? `You can't give the role ${draft.role}, which has what you do not: ${beyond.join(", ")}.` : undefined}
      replaces={last}
      change={() => (person ? operator(project).PUT("/v1/people/{id}/access", at) : operator(project).PUT("/v1/keys/{id}/access", at))}
    >
      <AccessFields draft={draft} held={holder.role} session={session} project={project} onChange={setDraft} />
      {person?.access_from === "provider" && person.role !== null && (
        <p className="text-warn">Their access comes from the identity provider. Once set here, signing in no longer changes it.</p>
      )}
    </ChangeDialog>
  );
}

type Kind = "operator" | "connector" | "install-admin";

const KINDS: Record<Kind, { label: string; says: string }> = {
  operator: { label: "Operator", says: "Calls the operator API, as a script or a person's iof does." },
  connector: { label: "Connector", says: "Makes the check-in call for devices, and no other." },
  "install-admin": { label: "Install admin", says: "Does everything in every project, and manages the install." },
};

/** Makes a key. `onMade` is given the key itself, which nothing shows again. */
export function CreateKey({ session, project, csrf, onClose, onMade }: Asked & { onMade: (made: components["schemas"]["NewKeyCreated"]) => void }) {
  const [typed, setTyped] = useState("");
  const [kind, setKind] = useState<Kind>("operator");
  const [draft, setDraft] = useState(() => draftOf(session));
  const name = typed.trim();
  // A connector key counts as reaching every device and flag.
  const kinds: Kind[] = [
    "operator",
    ...(session.groups === null && !session.own_flags ? (["connector"] as const) : []),
    ...(session.install_admin ? (["install-admin"] as const) : []),
  ];
  const body =
    kind === "operator"
      ? { name, kind, ...accessOf(draft) }
      : kind === "connector"
        ? { name, kind }
        : { name, kind: "operator" as const, install_admin: true };
  return (
    <ChangeDialog<components["schemas"]["NewKeyCreated"]>
      title="Create key"
      project={kind === "install-admin" ? undefined : project}
      onClose={onClose}
      label="Create"
      ready={name !== "" && (kind !== "operator" || whole(draft))}
      change={() => operator(project).POST("/v1/keys", { headers: { "X-IoF-CSRF": csrf }, body })}
      onSecret={onMade}
    >
      <Labelled label="Name">
        <input data-start required autoComplete="off" className={field} value={typed} onChange={(event) => setTyped(event.target.value)} placeholder="nightly-build" />
      </Labelled>
      {kinds.length > 1 && (
        <Labelled label="Kind" className="mb-1">
          <select className={field} value={kind} onChange={(event) => setKind(event.target.value as Kind)}>
            {kinds.map((each) => (
              <option key={each} value={each}>
                {KINDS[each].label}
              </option>
            ))}
          </select>
        </Labelled>
      )}
      <p className="mb-3 text-xs text-ink-muted">{KINDS[kind].says}</p>
      {kind === "operator" && <AccessFields draft={draft} session={session} project={project} onChange={setDraft} />}
    </ChangeDialog>
  );
}

export function RevokeKey({ revoked, project, csrf, onClose }: Asked & { revoked: Key }) {
  return (
    <ChangeDialog
      title={`Revoke ${revoked.name}`}
      project={revoked.install_admin ? undefined : project}
      onClose={onClose}
      label="Revoke"
      danger
      change={() => operator(project).DELETE("/v1/keys/{id}", { params: { path: { id: revoked.id } }, headers: { "X-IoF-CSRF": csrf } })}
    >
      <p>
        Every request that uses it is refused from now on, and it can't be restored.
        {revoked.kind === "connector" && " Devices that check in through it keep the flags they have until their connector gets another key."}
      </p>
    </ChangeDialog>
  );
}

/** Makes a person an install admin, or stops them being one. */
export function SetInstallAdmin({ person, project, csrf, onClose }: Asked & { person: Person }) {
  const made = !person.install_admin;
  return (
    <ChangeDialog
      title={made ? `Make ${person.name} an install admin` : `Remove ${person.name} as an install admin`}
      project={undefined}
      onClose={onClose}
      label={made ? "Make install admin" : "Remove"}
      danger={!made}
      change={() =>
        operator(project).PUT("/v1/people/{id}/install-admin", {
          params: { path: { id: person.id } },
          headers: { "X-IoF-CSRF": csrf },
          body: { install_admin: made },
        })
      }
    >
      <p>
        {made
          ? "They can do everything in every project, and manage people, projects, plugins and the install."
          : "They keep the role they were given in each project, and have none where they were given none."}
      </p>
    </ChangeDialog>
  );
}
