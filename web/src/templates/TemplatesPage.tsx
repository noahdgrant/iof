/** The project's flag templates, what each gives a new flag, and whether the project requires
 * one for every new flag (design/templates.md). */
import { useState } from "react";

import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { RowMenu } from "../components/row-menu.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { mayUnlimited, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { useTemplateRequirement, useTemplates } from "../lib/reads.ts";
import { DeleteTemplate, EditTemplate, SetRequirement } from "./dialogs.tsx";
import { gives, type Template } from "./template.ts";

type Ask = { kind: "create" } | { kind: "edit" | "delete"; template: Template } | { kind: "require"; required: boolean };

function Requirement({ required, manages, onSet }: { required: boolean | undefined; manages: boolean; onSet: (required: boolean) => void }) {
  if (required === undefined) return null;
  return (
    <section aria-label="Requirement" className="flex flex-wrap items-center gap-2.5 rounded-lg border border-line bg-surface px-4 py-2.5">
      <p className="mr-auto">
        {required
          ? "Every new flag in the project must be created from one of these templates, an import's too."
          : "New flags can be created with or without a template."}
      </p>
      {manages && (
        <ChangeButton offer={required ? "Stop requiring a template" : "Require a template"} onClick={() => onSet(!required)}>
          {required ? "Stop requiring" : "Require"}
        </ChangeButton>
      )}
    </section>
  );
}

function Gives({ template }: { template: Template }) {
  const said = gives(template);
  if (said.length === 0) return <span className="text-ink-muted">Nothing: a flag made from it starts empty</span>;
  return (
    <ul className="flex flex-col gap-0.5">
      {said.map((line) => (
        <li key={line} className="break-words">
          {line}
        </li>
      ))}
    </ul>
  );
}

export function TemplatesPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  const { data, error } = useTemplates(project);
  const requirement = useTemplateRequirement(project);
  const [asked, setAsked] = useState<Ask>();
  if (!session) return <PageHeader title="Flag templates" />;
  const manages = mayUnlimited(session, "flag-templates.manage");
  const context = { project, csrf: session.csrf, onClose: () => setAsked(undefined) };
  const templates = data?.templates;
  const required = requirement.data?.required;
  // The template asked about as last read, which may have changed or gone since.
  const current = asked && "template" in asked ? templates?.find(({ name }) => name === asked.template.name) : undefined;
  return (
    <>
      <PageHeader title="Flag templates">
        {manages && (
          <ChangeButton offer="Create flag template" variant="primary" onClick={() => setAsked({ kind: "create" })}>
            Create
          </ChangeButton>
        )}
      </PageHeader>
      <p className="text-ink-muted">
        A template is what a new flag starts with. Creating a flag from one needs only the permission to create a flag, so a template is trusted as far as
        what it sets.
      </p>
      {(error ?? requirement.error) && <p role="alert">{(error ?? requirement.error)?.message}</p>}
      <Requirement required={required} manages={manages} onSet={(to) => setAsked({ kind: "require", required: to })} />
      {!templates && !error && <p>Loading…</p>}
      {templates && (
        <div className="rounded-lg border border-line bg-surface">
          {templates.length === 0 ? (
            <p className="px-3 py-4">No templates yet. A template gives each new flag made from it the same limits, owners, fields and settings.</p>
          ) : (
            <Table aria-label="Flag templates" className="min-w-[40rem] [&_tr:last-child>td]:border-b-0">
              <colgroup>
                <col width="28%" />
                <col />
                {manages && <col width="52px" />}
              </colgroup>
              <thead>
                <tr>
                  <TableHead scope="col">Template</TableHead>
                  <TableHead scope="col">Gives a new flag</TableHead>
                  {manages && (
                    <TableHead scope="col">
                      <span className="sr-only">Changes</span>
                    </TableHead>
                  )}
                </tr>
              </thead>
              <tbody>
                {templates.map((template) => (
                  <tr key={template.name} className="align-top hover:bg-surface-hover">
                    <TableCell>
                      <span className="block truncate font-mono font-semibold" title={template.name}>
                        {template.name}
                      </span>
                      <span className="text-xs text-ink-muted">
                        Made <Ago at={template.created_at} />
                      </span>
                    </TableCell>
                    <TableCell className="whitespace-normal">
                      <Gives template={template} />
                    </TableCell>
                    {manages && (
                      <TableCell>
                        <RowMenu
                          of={template.name}
                          changes={[
                            { label: "Edit", onSelect: () => setAsked({ kind: "edit", template }) },
                            { label: "Delete", danger: true, onSelect: () => setAsked({ kind: "delete", template }) },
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
      {asked?.kind === "create" && <EditTemplate {...context} session={session} />}
      {asked?.kind === "edit" && <EditTemplate {...context} session={session} template={asked.template} last={current} />}
      {asked?.kind === "delete" && <DeleteTemplate {...context} template={asked.template} last={required === true && templates?.length === 1} />}
      {asked?.kind === "require" && <SetRequirement {...context} required={asked.required} templates={templates?.length ?? 0} />}
    </>
  );
}
