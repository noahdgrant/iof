/** The rollout schedules plugin's schedule templates: named steps, share and revert limit that
 * a new schedule copies (IOF-387). Whoever may set any flag for all devices manages them;
 * whoever may read devices reads them (design/rollout-schedules.md, "Schedule templates"). */
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { ChangeButton } from "../components/change-button.tsx";
import { Breadcrumb, PageHeading } from "../components/page-heading.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { admin, may, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { RemoveScheduleTemplate, SaveScheduleTemplate, scheduleTemplatesQuery } from "./dialogs.tsx";
import { ladder, rule, type ScheduleTemplate } from "./schedule.ts";

type Asked = "create" | { edit: ScheduleTemplate } | { remove: ScheduleTemplate };

function ScheduleTemplateTable({ scheduleTemplates, ask }: { scheduleTemplates: ScheduleTemplate[]; ask: ((asked: Asked) => void) | undefined }) {
  return (
    <div className="rounded-lg border border-line bg-surface">
      <Table aria-label="Schedule templates" className="min-w-[40rem] [&_tr:last-child>td]:border-b-0">
        <colgroup>
          <col width="22%" />
          <col />
          <col width="30%" />
          {ask && <col width="210px" />}
        </colgroup>
        <thead>
          <tr>
            <TableHead scope="col">Schedule template</TableHead>
            <TableHead scope="col">Steps</TableHead>
            <TableHead scope="col">Each step</TableHead>
            {ask && (
              <TableHead scope="col">
                <span className="sr-only">Changes</span>
              </TableHead>
            )}
          </tr>
        </thead>
        <tbody>
          {scheduleTemplates.map((scheduleTemplate) => (
            <tr key={scheduleTemplate.name} className="hover:bg-surface-hover">
              <TableCell className="truncate font-semibold" title={scheduleTemplate.name}>
                {scheduleTemplate.name}
              </TableCell>
              <TableCell className="text-xs [overflow-wrap:anywhere]">{ladder(scheduleTemplate.steps)}</TableCell>
              <TableCell className="text-xs">{rule(scheduleTemplate)}</TableCell>
              {ask && (
                <TableCell className="space-x-2 py-1.5 text-right whitespace-nowrap">
                  <ChangeButton
                    offer="Edit schedule template"
                    of={scheduleTemplate.name}
                    aria-label={`Edit ${scheduleTemplate.name}`}
                    onClick={() => ask({ edit: scheduleTemplate })}
                  >
                    Edit
                  </ChangeButton>
                  <ChangeButton
                    offer="Delete schedule template"
                    of={scheduleTemplate.name}
                    variant="warning"
                    aria-label={`Delete ${scheduleTemplate.name}`}
                    onClick={() => ask({ remove: scheduleTemplate })}
                  >
                    Delete
                  </ChangeButton>
                </TableCell>
              )}
            </tr>
          ))}
        </tbody>
      </Table>
    </div>
  );
}

export function ScheduleTemplatesPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  const [asked, setAsked] = useState<Asked>();
  const reads = may(session, "devices.read");
  const on = session?.schedules ?? false;
  const read = useQuery({ ...scheduleTemplatesQuery(project, session?.csrf ?? "", on && reads) });
  const crumbs = <Breadcrumb to="/schedules" list="Rollout schedules" name="Schedule templates" project={project} />;
  if (!session) {
    return (
      <>
        {crumbs}
        <PageHeading title="Schedule templates" />
      </>
    );
  }
  // A schedule template reaches every flag, so the server holds it to a project admin.
  const manages = on && admin(session);
  const context = { project, csrf: session.csrf, onClose: () => setAsked(undefined) };
  const scheduleTemplates = read.data?.schedule_templates;
  return (
    <>
      {crumbs}
      <header className="-mt-1 flex min-h-8 flex-wrap items-center gap-2.5">
        <PageHeading title="Schedule templates" />
        <span className="mr-auto" />
        {manages && (
          <ChangeButton offer="Create schedule template" variant="primary" onClick={() => setAsked("create")}>
            Create
          </ChangeButton>
        )}
      </header>
      <p className="text-ink-muted">
        A schedule template is the steps, share and revert limit a new schedule can copy. A schedule copies them when it is created.
      </p>
      {!on && <p>Rollout schedules are not on in this project. A system admin turns on their plugin.</p>}
      {on && !reads && <p>You can't see schedule templates.</p>}
      {read.isError && <p role="alert">{read.error.message}</p>}
      {on && reads && read.isPending && <p>Loading…</p>}
      {scheduleTemplates?.length === 0 && <p className="rounded-lg border border-line bg-surface px-3 py-4">No schedule templates yet.</p>}
      {scheduleTemplates && scheduleTemplates.length > 0 && (
        <ScheduleTemplateTable scheduleTemplates={scheduleTemplates} ask={manages ? setAsked : undefined} />
      )}
      {asked === "create" && <SaveScheduleTemplate {...context} />}
      {typeof asked === "object" && "edit" in asked && <SaveScheduleTemplate {...context} scheduleTemplate={asked.edit} />}
      {typeof asked === "object" && "remove" in asked && <RemoveScheduleTemplate {...context} scheduleTemplate={asked.remove} />}
    </>
  );
}
