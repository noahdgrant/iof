/** The changes to a project's teams. */
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { useState } from "react";

import { answered, operator, type Session } from "../api/client.ts";
import { MemberPicker, type Pickable } from "../components/member-picker.tsx";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { changed } from "../lib/changed.ts";
import { cn } from "../lib/cn.ts";
import { may } from "../lib/person.ts";
import { byHand, idsTyped, membersOf, type Kind, type Team } from "./members.ts";

/** Creates a team, or edits one: its name, its provider group and its members, together.
 * Here and below, `last` is the team as last read, and `team` as it was when the dialog
 * opened. A new team has no members yet. */
export function EditTeam({ team, last, session, project, csrf, onClose }: Context & { team?: Team; last?: Team; session: Session }) {
  const [typed, setTyped] = useState(team?.name ?? "");
  const [linked, setLinked] = useState(team?.provider_group ?? "");
  const [people, setPeople] = useState(() => (team ? byHand(team, "person") : []));
  const [keys, setKeys] = useState(() => (team ? byHand(team, "key") : []));
  const [typedPeople, setTypedPeople] = useState("");
  const [typedKeys, setTypedKeys] = useState("");
  const body = { name: typed.trim(), provider_group: linked.trim() || null };
  const moved = team !== undefined && body.provider_group !== team.provider_group;
  const renamed = team !== undefined && body.name !== team.name;
  // Those the old group gave and nobody added by hand.
  const leaving = moved ? team.members.filter((member) => !member.by_hand) : [];

  const more = { people: idsTyped(typedPeople), keys: idsTyped(typedKeys) };
  const ids = (picked: Pickable[], typed: string[] = []) => [...picked.map(({ id }) => id), ...typed];
  const members = membersOf(ids(people, more.people), ids(keys, more.keys));
  const named = (each: { kind: Kind; id: number }) => `${each.kind} ${each.id}`;
  const handed = (of?: Team) => of?.members.filter((member) => member.by_hand).map(named) ?? [];
  const { removed, words } = changed(handed(team), members.map(named));
  const given = team?.members.filter((member) => member.from_provider) ?? [];

  const headers = { "X-IoF-CSRF": csrf };
  const api = operator(project);
  return (
    <ChangeDialog
      title={team ? `Edit ${team.name}` : "Create team"}
      project={project}
      onClose={onClose}
      className="w-[min(620px,94%)]"
      label={team ? "Save" : "Create"}
      danger={leaving.length > 0 || removed > 0}
      replaces={last && [last.name, last.provider_group, handed(last)]}
      ready={body.name !== "" && more.people !== undefined && more.keys !== undefined && (!team || renamed || moved || words !== "")}
      change={async () => {
        if (!team) return api.POST("/v1/teams", { headers, body });
        let answer: { error?: unknown; response: Response } = { response: new Response(null, { status: 204 }) };
        if (renamed || moved) {
          // Left out, the link stays as it is, whoever set it.
          answer = await api.PUT("/v1/teams/{id}", { params: { path: { id: team.id } }, headers, body: moved ? body : { name: body.name } });
        }
        if (!answer.response.ok || words === "") return answer;
        return api.PUT("/v1/teams/{id}/members", { params: { path: { id: team.id } }, headers, body: { members } });
      }}
    >
      <Labelled label="Name">
        <input
          data-start
          required
          autoComplete="off"
          className={field}
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
          placeholder="firmware"
        />
      </Labelled>
      <Labelled label="Provider group, if any" className="mb-1">
        <input autoComplete="off" spellCheck={false} className={field} value={linked} onChange={(event) => setLinked(event.target.value)} />
      </Labelled>
      <p className="mb-3 text-xs text-ink-muted">People in this group of the identity provider join the team as they sign in.</p>
      {leaving.length > 0 && (
        <p className="mb-2 text-warn" aria-live="polite">
          {leaving.map(({ name }) => name).join(", ")} {leaving.length === 1 ? "leaves" : "leave"} the team at once, and with it the flags it owns.
        </p>
      )}
      {team && (
        <>
          <div className="grid gap-x-4 sm:grid-cols-2">
            <Chosen kind="person" picked={people} typed={typedPeople} session={session} project={project} onPick={setPeople} onType={setTypedPeople} />
            <Chosen kind="key" picked={keys} typed={typedKeys} session={session} project={project} onPick={setKeys} onType={setTypedKeys} />
          </div>
          {given.length > 0 && (
            <p className="text-xs text-ink-muted">
              In it through the provider group {team.provider_group}, whatever is chosen here: {given.map(({ name }) => name).join(", ")}.
            </p>
          )}
          <p className="mt-2 min-h-5 font-medium" aria-live="polite">
            {words && `Members: ${words}.`}
          </p>
        </>
      )}
    </ChangeDialog>
  );
}

/** How many people or keys a search answers. */
const FOUND = 20;

/** The people or the keys a search finds, for someone who may list them. */
function useFound(kind: Kind, project: string | undefined, enabled: boolean) {
  const [typed, setTyped] = useState("");
  const query = { q: typed || undefined, limit: FOUND, sort: "name" as const };
  const read = useQuery({
    queryKey: ["members", project, kind, typed],
    enabled,
    placeholderData: keepPreviousData,
    queryFn: async () => {
      if (kind === "person") {
        const { people, next_cursor } = await answered(operator(project).GET("/v1/people", { params: { query } }));
        return { found: people, more: next_cursor !== undefined };
      }
      const { keys, next_cursor } = await answered(operator(project).GET("/v1/keys", { params: { query: { ...query, revoked: "false" } } }));
      // A connector key has no role, so it can't join.
      return { found: keys.filter((key) => key.kind === "operator"), more: next_cursor !== undefined };
    },
  });
  return { read, search: setTyped };
}

const LABELS: Record<Kind, string> = { person: "People", key: "Keys" };

function Chosen({
  kind,
  picked,
  typed,
  session,
  project,
  onPick,
  onType,
}: {
  kind: Kind;
  picked: Pickable[];
  typed: string;
  session: Session;
  project: string | undefined;
  onPick: (picked: Pickable[]) => void;
  onType: (typed: string) => void;
}) {
  const reads = may(session, kind === "person" ? "people.manage" : "keys.manage");
  const { read, search } = useFound(kind, project, reads);
  const found = (read.data?.found ?? []).map(({ id, name }) => ({ id: String(id), name, detail: `ID ${id}` }));
  return (
    <div className="min-w-0">
      {(reads || picked.length > 0) && (
        <MemberPicker
          label={LABELS[kind]}
          picked={picked}
          found={found}
          more={read.data?.more}
          onPick={onPick}
          onSearch={search}
          empty={read.isPending ? "Loading…" : kind === "person" ? "Nobody has signed in yet." : "No keys yet."}
        />
      )}
      {read.error && <p role="alert">{read.error.message}</p>}
      {!reads && (
        <Labelled label={`${kind === "person" ? "People" : "Keys"} to add, by ID`}>
          <input autoComplete="off" className={cn(field, "font-mono")} value={typed} onChange={(event) => onType(event.target.value)} placeholder="3 14" />
        </Labelled>
      )}
    </div>
  );
}

export function DeleteTeam({ team, project, csrf, onClose }: Context & { team: Team }) {
  const navigate = useNavigate();
  return (
    <ChangeDialog
      title={`Delete ${team.name}`}
      project={project}
      onClose={onClose}
      label="Delete"
      danger
      change={() => operator(project).DELETE("/v1/teams/{id}", { params: { path: { id: team.id } }, headers: { "X-IoF-CSRF": csrf } })}
      // Its page is gone with it, so the list takes its place.
      goTo={() => navigate({ to: "/teams", search: { project } })}
    >
      <p>Its members no longer own the flags it owns. A team that is a flag's only owner is not deleted.</p>
    </ChangeDialog>
  );
}
