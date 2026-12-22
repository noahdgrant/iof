/** One person: their role and where it comes from, their last sign-in, their teams and the
 * flags they own, and what they have changed, with the changes to their access as buttons. */
import { Link, useParams } from "@tanstack/react-router";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { answered, operator } from "../api/client.ts";
import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { Fact, Facts } from "../components/facts.tsx";
import { Breadcrumb, PageHeading } from "../components/page-heading.tsx";
import { RoleBadge } from "../components/role-badge.tsx";
import { HolderLog } from "../history/HolderLog.tsx";
import { count } from "../lib/count.ts";
import { may, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { useTeams } from "../lib/reads.ts";
import { shownRole } from "./describe.ts";
import { SetAccess, SetSystemAdmin } from "./dialogs.tsx";
import { usePerson } from "./reads.ts";

/** How many of the flags a person owns are named. */
const NAMED = 20;

export function PersonPage() {
  const project = useProject();
  const { id = "" } = useParams({ strict: false });
  const number = Number(id);
  const { data: session } = useSession(project);
  const manages = may(session, "people.manage");
  const known = manages && Number.isInteger(number);
  const { data: person, error, isPending } = usePerson(project, number, known);
  const teams = useTeams(project, { enabled: known });
  const owned = useQuery({
    queryKey: ["flags", "owned-by", project, "person", number],
    enabled: known,
    queryFn: () => answered(operator(project).GET("/v1/flags", { params: { query: { owner: `person:${number}`, limit: NAMED, sort: "name" } } })),
  });
  const [asked, setAsked] = useState<"access" | "system-admin">();

  const crumbs = <Breadcrumb to="/access" list="Access" name={person?.name ?? id} project={project} />;
  if (!session || !person) {
    // An ID that is not a number names nothing, and is not read.
    const failed = error?.message ?? ((!isPending || !Number.isInteger(number)) && manages ? `This project has no person ${id}.` : undefined);
    return (
      <>
        {crumbs}
        <PageHeading title={`Person ${id}`} />
        {failed ? <p role="alert">{failed}</p> : <p>{session && !manages ? "You can't see who has access." : "Loading…"}</p>}
      </>
    );
  }
  const context = { session, project, csrf: session.csrf, onClose: () => setAsked(undefined) };
  const memberOf = teams.data?.teams.filter(({ members }) => members.some(({ kind, id: member }) => kind === "person" && member === person.id)) ?? [];
  const flags = owned.data?.flags ?? [];
  return (
    <>
      {crumbs}
      <header className="-mt-1 flex flex-wrap items-center gap-2.5">
        <PageHeading title={person.name} />
        <span className="mr-auto" />
        {/* The role of a system admin is not set in a project. */}
        {!person.system_admin && (
          <ChangeButton offer="Set access of person" onClick={() => setAsked("access")}>
            Set access
          </ChangeButton>
        )}
        {session.system_admin && (
          <ChangeButton
            offer={person.system_admin ? "Remove system admin" : "Make system admin"}
            variant={person.system_admin ? "warning" : undefined}
            onClick={() => setAsked("system-admin")}
          >
            {person.system_admin ? "Remove system admin" : "Make system admin"}
          </ChangeButton>
        )}
      </header>
      <Facts label="Person">
        <Fact name="ID">{person.id}</Fact>
        <Fact name="Role">
          <RoleBadge role={person.role} systemAdmin={person.system_admin}>
            {shownRole(person)}
          </RoleBadge>
        </Fact>
        <Fact name="Access from">
          {/* A system admin's access comes from neither, and neither does that of no role. */}
          {person.system_admin || person.role === null ? "—" : person.access_from === "provider" ? "Identity provider" : "IoF"}
        </Fact>
        <Fact name="Last sign-in">
          <Ago at={person.last_sign_in} className="text-[length:inherit] text-ink" />
        </Fact>
        <Fact name="Signs in as" className="col-span-full">
          <span className="font-mono text-xs break-all">
            {person.subject} at {person.issuer}
          </span>
        </Fact>
        <Fact name="Teams" className="col-span-full">
          {teams.data ? (
            memberOf.length === 0 ? (
              <span className="text-ink-muted">None</span>
            ) : (
              <ul className="flex flex-wrap gap-x-4">
                {memberOf.map((team) => (
                  <li key={team.id}>
                    <Link to="/teams/$id" params={{ id: String(team.id) }} search={{ project }} className="inline-block py-0.5">
                      {team.name}
                    </Link>
                  </li>
                ))}
              </ul>
            )
          ) : (
            "Loading…"
          )}
        </Fact>
        <Fact name="Flags they own" className="col-span-full">
          {owned.data ? (
            flags.length === 0 ? (
              <span className="text-ink-muted">None</span>
            ) : (
              <>
                <ul className="flex flex-wrap gap-x-4">
                  {flags.map(({ name }) => (
                    <li key={name}>
                      <Link to="/flags/$name" params={{ name }} search={{ project }} className="inline-block py-1 font-mono text-xs">
                        {name}
                      </Link>
                    </li>
                  ))}
                </ul>
                {(owned.data.total ?? flags.length) > flags.length && (
                  <p className="text-xs text-ink-muted">and {count((owned.data.total ?? 0) - flags.length)} more</p>
                )}
              </>
            )
          ) : (
            "Loading…"
          )}
        </Fact>
      </Facts>
      <HolderLog kind="person" id={person.id} />
      {asked === "access" && <SetAccess {...context} person={person} />}
      {asked === "system-admin" && <SetSystemAdmin {...context} person={person} />}
    </>
  );
}
