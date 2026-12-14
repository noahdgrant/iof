/** The project's teams, whose members own the flags a team owns (design/roles.md). */
import { useState } from "react";

import { PageHeader } from "../components/page-heading.tsx";
import { RowMenu } from "../components/row-menu.tsx";
import { Button } from "../components/ui/button.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { mayUnlimited, useSession } from "../lib/person.ts";
import { REFRESH_MS } from "../lib/polling.ts";
import { useProject } from "../lib/project.ts";
import { useTeams } from "../lib/reads.ts";
import { DeleteTeam, EditTeam, SetMembers } from "./dialogs.tsx";
import type { Team } from "./members.ts";

type Ask = { kind: "create" } | { kind: "edit" | "members" | "delete"; team: Team };

/** The members a row names before the rest are on request. */
const NAMED = 12;

function Members({ members }: { members: Team["members"] }) {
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
  const { data, error } = useTeams(project, { refetchInterval: REFRESH_MS });
  const [asked, setAsked] = useState<Ask>();
  if (!session) return <PageHeader title="Teams" />;
  const manages = mayUnlimited(session, "teams.manage");
  const context = { project, csrf: session.csrf, onClose: () => setAsked(undefined) };
  const last = asked && "team" in asked ? data?.teams.find(({ id }) => id === asked.team.id) : undefined;
  return (
    <>
      <PageHeader title="Teams">
        {manages && (
          <Button variant="primary" onClick={() => setAsked({ kind: "create" })}>
            Create
          </Button>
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
                {manages && <col width="52px" />}
              </colgroup>
              <thead>
                <tr>
                  <TableHead scope="col">Team</TableHead>
                  <TableHead scope="col">Provider group</TableHead>
                  <TableHead scope="col">Members</TableHead>
                  {manages && (
                    <TableHead scope="col">
                      <span className="sr-only">Changes</span>
                    </TableHead>
                  )}
                </tr>
              </thead>
              <tbody>
                {data.teams.map((team) => (
                  <tr key={team.id} className="hover:bg-surface-hover">
                    <TableCell>
                      <span className="block truncate font-semibold" title={team.name}>
                        {team.name}
                      </span>
                      <span className="text-xs text-ink-muted">ID {team.id}</span>
                    </TableCell>
                    <TableCell className="truncate" title={team.provider_group ?? undefined}>
                      {team.provider_group ?? "—"}
                    </TableCell>
                    <TableCell>
                      <Members members={team.members} />
                    </TableCell>
                    {manages && (
                      <TableCell>
                        <RowMenu
                          of={team.name}
                          changes={[
                            { label: "Set members", onSelect: () => setAsked({ kind: "members", team }) },
                            { label: "Edit", onSelect: () => setAsked({ kind: "edit", team }) },
                            { label: "Delete", danger: true, onSelect: () => setAsked({ kind: "delete", team }) },
                          ]}
                        />
                      </TableCell>
                    )}
                  </tr>
                ))}
              </tbody>
            </Table>
          )}
        </div>
      )}
      {asked?.kind === "create" && <EditTeam {...context} />}
      {asked?.kind === "edit" && <EditTeam {...context} team={asked.team} last={last} />}
      {asked?.kind === "members" && <SetMembers {...context} session={session} team={asked.team} last={last} />}
      {asked?.kind === "delete" && <DeleteTeam {...context} team={asked.team} />}
    </>
  );
}
