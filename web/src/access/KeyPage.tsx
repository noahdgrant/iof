/** One key: its role, when it was made and last used, and what it has changed, with the
 * changes to it as buttons. */
import { useParams } from "@tanstack/react-router";
import { useState } from "react";

import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { Fact, Facts } from "../components/facts.tsx";
import { Breadcrumb, PageHeading } from "../components/page-heading.tsx";
import { RoleBadge } from "../components/role-badge.tsx";
import { HolderLog } from "../history/HolderLog.tsx";
import { may, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { shownRole } from "./describe.ts";
import { RevokeKey, SetAccess } from "./dialogs.tsx";
import { useKey } from "./reads.ts";

export function KeyPage() {
  const project = useProject();
  const { id = "" } = useParams({ strict: false });
  const number = Number(id);
  const { data: session } = useSession(project);
  const manages = may(session, "keys.manage");
  const { data: key, error, isPending } = useKey(project, number, manages && Number.isInteger(number));
  const [asked, setAsked] = useState<"access" | "revoke">();

  const crumbs = <Breadcrumb to="/access" list="Access" name={key?.name ?? id} project={project} />;
  if (!session || !key) {
    // An ID that is not a number names nothing, and is not read.
    const failed = error?.message ?? ((!isPending || !Number.isInteger(number)) && manages ? `This project has no key ${id}.` : undefined);
    return (
      <>
        {crumbs}
        <PageHeading title={`Key ${id}`} />
        {failed ? <p role="alert">{failed}</p> : <p>{session && !manages ? "You can't see who has access." : "Loading…"}</p>}
      </>
    );
  }
  const context = { session, project, csrf: session.csrf, onClose: () => setAsked(undefined) };
  const live = key.revoked_at === null;
  return (
    <>
      {crumbs}
      <header className="-mt-1 flex flex-wrap items-center gap-2.5">
        <PageHeading title={key.name} />
        <span className="mr-auto" />
        {/* A connector key and a system admin key have no role to set. */}
        {live && key.kind === "operator" && !key.system_admin && (
          <ChangeButton offer="Set access of key" onClick={() => setAsked("access")}>
            Set access
          </ChangeButton>
        )}
        {live && (
          <ChangeButton offer="Revoke key" variant="warning" onClick={() => setAsked("revoke")}>
            Revoke
          </ChangeButton>
        )}
      </header>
      <Facts label="Key">
        <Fact name="ID">{key.id}</Fact>
        <Fact name="Role">
          <RoleBadge role={key.role} systemAdmin={key.system_admin}>
            {shownRole(key)}
          </RoleBadge>
        </Fact>
        <Fact name="Created by">{key.created_by}</Fact>
        <Fact name="Created">
          <Ago at={key.created_at} className="text-[length:inherit] text-ink" />
        </Fact>
        <Fact name="Last used">{key.last_used_at == null ? "Never" : <Ago at={key.last_used_at} className="text-[length:inherit] text-ink" />}</Fact>
        {key.revoked_at !== null && (
          <Fact name="Revoked">
            <Ago at={key.revoked_at} className="text-[length:inherit] text-ink" />
          </Fact>
        )}
      </Facts>
      <HolderLog kind="key" id={key.id} />
      {asked === "access" && <SetAccess {...context} operatorKey={key} />}
      {asked === "revoke" && <RevokeKey {...context} revoked={key} />}
    </>
  );
}
