/** One team: its name, provider group and members, with the changes to them as buttons. */
import { useParams } from "@tanstack/react-router";
import { useState } from "react";

import { ChangeButton } from "../components/change-button.tsx";
import { Fact, Facts } from "../components/facts.tsx";
import { Breadcrumb, PageHeading } from "../components/page-heading.tsx";
import { may, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { useTeams } from "../lib/reads.ts";
import { DeleteTeam, EditTeam } from "./dialogs.tsx";
import type { Team } from "./members.ts";
import { Members } from "./TeamsPage.tsx";

export function TeamPage() {
  const project = useProject();
  const { id = "" } = useParams({ strict: false });
  const { data: session } = useSession(project);
  const { data, error } = useTeams(project);
  const [asked, setAsked] = useState<{ kind: "edit" | "delete"; team: Team }>();
  const team = data?.teams.find((each) => String(each.id) === id);

  const crumbs = <Breadcrumb to="/teams" list="Teams" name={team?.name ?? id} project={project} />;
  if (!session || !team) {
    const failed = error?.message ?? (data ? `This project has no team ${id}.` : undefined);
    return (
      <>
        {crumbs}
        <PageHeading title={`Team ${id}`} />
        {failed ? <p role="alert">{failed}</p> : <p>Loading…</p>}
      </>
    );
  }
  const manages = may(session, "teams.manage");
  const context = { project, csrf: session.csrf, onClose: () => setAsked(undefined) };
  return (
    <>
      {crumbs}
      <header className="-mt-1 flex flex-wrap items-center gap-2.5">
        <PageHeading title={team.name} />
        <span className="mr-auto" />
        {manages && (
          <>
            <ChangeButton offer="Edit team" onClick={() => setAsked({ kind: "edit", team })}>
              Edit
            </ChangeButton>
            <ChangeButton offer="Delete team" variant="warning" onClick={() => setAsked({ kind: "delete", team })}>
              Delete
            </ChangeButton>
          </>
        )}
      </header>
      {/* What was last read stays, and so does a change under way, when reading it again fails. */}
      {error && <p role="alert">{error.message}</p>}
      <Facts label="Team">
        <Fact name="ID">{team.id}</Fact>
        <Fact name="Provider group">{team.provider_group ?? "—"}</Fact>
        <Fact name="Members" className="col-span-full">
          <Members members={team.members} />
        </Fact>
      </Facts>
      {asked?.kind === "edit" && <EditTeam {...context} session={session} team={asked.team} last={team} />}
      {asked?.kind === "delete" && <DeleteTeam {...context} team={asked.team} />}
    </>
  );
}
