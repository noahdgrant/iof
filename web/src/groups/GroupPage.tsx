/** One group: what decides its devices, and those of them that have checked in. */
import { useQuery } from "@tanstack/react-query";
import { useParams } from "@tanstack/react-router";
import { useState } from "react";

import { answered, operator } from "../api/client.ts";
import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { field } from "../components/form.tsx";
import { Breadcrumb, PageHeading, SectionHeading } from "../components/page-heading.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { cn } from "../lib/cn.ts";
import { count, devicesWord } from "../lib/count.ts";
import { may, mayEverywhere, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { DeviceList } from "../devices/DeviceList.tsx";
import { conditionsOf, conditionWords, type Group } from "./conditions.ts";
import { SetConditions, SetDevices } from "./dialogs.tsx";

/** The devices the group holds by its conditions, or by its list. */
function Holds({ group }: { group: Group }) {
  const conditions = conditionsOf(group);
  const size = group.devices.length;
  return (
    <section aria-label="Holds" className="rounded-lg border border-line bg-surface px-4 py-3.5">
      <p>
        <b className="text-lg font-semibold tabular-nums">{count(size)}</b> <span className="text-ink-muted">{devicesWord(size)}</span>
      </p>
      {conditions.length > 0 ? (
        <>
          <p className="mt-1 text-ink-muted">
            {conditions.length === 1 ? "Every device whose" : `Every device that meets ${group.any ? "any" : "all"} of these:`}
            {conditions.length === 1 && <b className="font-semibold text-ink"> {conditionWords(conditions[0]!)}</b>}
          </p>
          {conditions.length > 1 && (
            <ul className="mt-1.5 flex flex-wrap gap-2">
              {conditions.map((condition) => (
                <li key={conditionWords(condition)}>
                  <Badge className="px-2 py-0.5 text-ink">{conditionWords(condition)}</Badge>
                </li>
              ))}
            </ul>
          )}
        </>
      ) : (
        size === 0 && <p className="mt-1 text-ink-muted">It lists no devices and has no conditions.</p>
      )}
      {size > 0 && (
        <details className="mt-2">
          <summary className="cursor-pointer text-xs text-ink-muted">Device IDs</summary>
          {/* A box, so that a long list stays quick to show and can be copied whole. */}
          <textarea readOnly aria-label="Device IDs" rows={Math.min(size, 10)} className={cn(field, "font-mono text-xs")} value={group.devices.join("\n")} />
        </details>
      )}
    </section>
  );
}

export function GroupPage() {
  const project = useProject();
  const { name = "" } = useParams({ strict: false });
  const { data: session } = useSession(project);
  const reads = may(session, "devices.read");
  const [asked, setAsked] = useState<"devices" | "conditions">();
  const { data: groups, error } = useQuery({
    queryKey: ["group", project, name],
    enabled: reads,
    // The API has no route for one group: these are the few whose name holds this one.
    queryFn: async () => (await answered(operator(project).GET("/v1/groups", { params: { query: { q: name } } }))).groups,
  });
  const group = groups?.find((each) => each.name === name);

  const crumbs = <Breadcrumb to="/groups" list="Groups" name={name} project={project} />;
  if (!session || !group) {
    const missing = groups ? `No group you can see has the name "${name}".` : undefined;
    const failed = error?.message ?? missing;
    return (
      <>
        {crumbs}
        <PageHeading title={name} />
        {failed ? <p role="alert">{failed}</p> : <p>{session && !reads ? "You can't see groups." : "Loading…"}</p>}
      </>
    );
  }
  // A group lists its devices or is defined by their fields, and an empty one may be either.
  const matches = conditionsOf(group).length > 0;
  const manages = mayEverywhere(session, "groups.manage");
  const context = { project, csrf: session.csrf, group, onClose: () => setAsked(undefined) };
  return (
    <>
      {crumbs}
      <header className="-mt-1 flex flex-col gap-1">
        <div className="flex flex-wrap items-center gap-2.5">
          <PageHeading title={group.name} />
          <span className="mr-auto" />
          {manages && !matches && (
            <ChangeButton offer="Set devices" onClick={() => setAsked("devices")}>
              Set devices
            </ChangeButton>
          )}
          {manages && (matches || group.devices.length === 0) && (
            <ChangeButton offer="Set conditions" onClick={() => setAsked("conditions")}>
              Set conditions
            </ChangeButton>
          )}
        </div>
        <p className="text-xs text-ink-muted">
          Created <Ago at={group.created_at} />
        </p>
      </header>
      {/* What was last read stays, and so does a change under way, when reading it again fails. */}
      {error && <p role="alert">{error.message}</p>}
      <Holds group={group} />
      {group.devices.length > 0 && (
        <>
          <SectionHeading>Devices that have checked in</SectionHeading>
          <DeviceList group={group.name} />
        </>
      )}
      {asked === "devices" && <SetDevices {...context} />}
      {asked === "conditions" && <SetConditions {...context} />}
    </>
  );
}
