/** The project's teams, whose members own the flags a team owns (design/roles.md). */
import { Link } from "@tanstack/react-router";
import { useState } from "react";

import { ChangeButton } from "../components/change-button.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { may, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { useTeams } from "../lib/reads.ts";
import { EditTeam } from "./dialogs.tsx";
import type { Team } from "./members.ts";

/** The members a row names before the rest are on request. */
const NAMED = 12;

export function Members({ members }: { members: Team["members"] }) {
  const people = members.filter(({ kind }) => kind === "person");
  const names = [...people, ...members.filter(({ kind }) => kind === "key")].map((member) => (
    <li key={`${member.kind}:${member.id}`} title={`${member.kind} ${member.id}`}>
      {member.name}
      {member.kind === "key" && <span className="text-xs text-ink-muted"> key</span>}
      {!member.by_hand && <span className="text-xs text-ink-muted"> from the provider</span>}
    </li>
  ));
  const list = "flex flex-wrap gap-x-4 gap-y-0.5 break-words";
  if (names.length === 0) return <span className="text-ink-muted">Nobody yet</span>;
  return (
    <>
      <ul className={list}>{names.slice(0, NAMED)}</ul>
      {names.length > NAMED && (
        <details>
          <summary className="cursor-pointer text-xs text-ink-muted">{names.length - NAMED} more</summary>
          <ul className={list}>{names.slice(NAMED)}</ul>
        </details>
      )}
    </>
  );
}

export function TeamsPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  const { data, error } = useTeams(project);
  const [creating, setCreating] = useState(false);
  if (!session) return <PageHeader title="Teams" />;
  const manages = may(session, "teams.manage");
  return (
    <>
      <PageHeader title="Teams">
        {manages && (
          <ChangeButton offer="Create team" variant="primary" onClick={() => setCreating(true)}>
            Create
          </ChangeButton>
        )}
      </PageHeader>
      {error && <p role="alert">{error.message}</p>}
      {!data && !error && <p>Loading…</p>}
      {data && (
        <div className="rounded-lg border border-line bg-surface">
          {data.teams.length === 0 ? (
            <p className="px-3 py-4">No teams yet.</p>
          ) : (
            <Table aria-label="Teams" className="min-w-[40rem] [&_tr:last-child>td]:border-b-0">
              <colgroup>
                <col width="24%" />
                <col width="22%" />
                <col />
              </colgroup>
              <thead>
                <tr>
                  <TableHead scope="col">Team</TableHead>
                  <TableHead scope="col">Provider group</TableHead>
                  <TableHead scope="col">Members</TableHead>
                </tr>
              </thead>
              <tbody>
                {data.teams.map((team) => (
                  <tr key={team.id} className="hover:bg-surface-hover">
                    <TableCell>
                      <Link
                        to="/teams/$id"
                        params={{ id: String(team.id) }}
                        search={{ project }}
                        title={team.name}
                        className="block truncate font-semibold text-primary no-underline hover:underline"
                      >
                        {team.name}
                      </Link>
                      <span className="text-xs text-ink-muted">ID {team.id}</span>
                    </TableCell>
                    <TableCell className="truncate" title={team.provider_group ?? undefined}>
                      {team.provider_group ?? "—"}
                    </TableCell>
                    <TableCell>
                      <Members members={team.members} />
                    </TableCell>
                  </tr>
                ))}
              </tbody>
            </Table>
          )}
        </div>
      )}
      {creating && <EditTeam project={project} csrf={session.csrf} session={session} onClose={() => setCreating(false)} />}
    </>
  );
}
