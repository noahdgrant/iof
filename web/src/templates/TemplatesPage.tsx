/** The project's flag templates and what each gives a new flag (design/templates.md). Whether
 * the project requires one is set on its settings page. */
import { Link } from "@tanstack/react-router";
import { useState } from "react";

import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { mayUnlimited, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { useTemplateRequirement, useTemplates } from "../lib/reads.ts";
import { ApplyTemplate } from "./apply.tsx";
import { DeleteTemplate, EditTemplate } from "./dialogs.tsx";
import { gives, type OffOnly, type Template } from "./template.ts";

type Ask = { kind: "create" } | { kind: "edit" | "delete"; template: Template } | { kind: "apply"; template: Template; offer: OffOnly };

/** Whether the project requires a template, which is set on the project's settings page. */
function Requirement({ required, project }: { required: boolean | undefined; project: string | undefined }) {
  if (required === undefined) return null;
  return (
    <p className="rounded-lg border border-line bg-surface px-4 py-2.5">
      {required
        ? "Every new flag in the project must be created from one of these templates, an import's too."
        : "New flags can be created with or without a template."}{" "}
      Whether one is required is set in the{" "}
      <Link to="/project-settings" search={{ project }}>
        project settings
      </Link>
      .
    </p>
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
      <Requirement required={required} project={project} />
      {!templates && !error && <p>Loading…</p>}
      {templates && (
        <div className="rounded-lg border border-line bg-surface">
          {templates.length === 0 ? (
            <p className="px-3 py-4">No templates yet. A template gives each new flag made from it the same limits, owners, details and settings.</p>
          ) : (
            <Table aria-label="Flag templates" className="min-w-[40rem] [&_tr:last-child>td]:border-b-0">
              <colgroup>
                <col width="28%" />
                <col />
              </colgroup>
              <thead>
                <tr>
                  <TableHead scope="col">Template</TableHead>
                  <TableHead scope="col">Gives a new flag</TableHead>
                </tr>
              </thead>
              <tbody>
                {templates.map((template) => (
                  <tr key={template.name} className="align-top hover:bg-surface-hover">
                    <TableCell>
                      {manages ? (
                        <ChangeButton
                          plain
                          offer="Edit"
                          of={template.name}
                          title={template.name}
                          className="block max-w-full cursor-pointer truncate text-left font-mono font-semibold hover:text-primary hover:underline"
                          onClick={() => setAsked({ kind: "edit", template })}
                        >
                          {template.name}
                        </ChangeButton>
                      ) : (
                        <span className="block truncate font-mono font-semibold" title={template.name}>
                          {template.name}
                        </span>
                      )}
                      <span className="text-xs text-ink-muted">
                        Made <Ago at={template.created_at} />
                      </span>
                    </TableCell>
                    <TableCell className="whitespace-normal">
                      <Gives template={template} />
                    </TableCell>
                  </tr>
                ))}
              </tbody>
            </Table>
          )}
        </div>
      )}
      {asked?.kind === "create" && <EditTemplate {...context} session={session} />}
      {asked?.kind === "edit" && (
        <EditTemplate
          {...context}
          session={session}
          template={asked.template}
          last={current}
          onDelete={() => setAsked({ kind: "delete", template: asked.template })}
          onOffOnly={(offer) => setAsked({ kind: "apply", template: asked.template, offer })}
        />
      )}
      {asked?.kind === "apply" && <ApplyTemplate {...context} template={asked.template.name} offer={asked.offer} />}
      {asked?.kind === "delete" && <DeleteTemplate {...context} template={asked.template} last={required === true && templates?.length === 1} />}
    </>
  );
}
