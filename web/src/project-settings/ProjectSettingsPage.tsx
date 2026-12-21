/** What a project's admins set about the project as a whole, and what IoF knows of it that
 * they should see (design/ui.md, design/projects.md). A later setting of the project joins
 * here as a section of its own. */
import { Link, useNavigate } from "@tanstack/react-router";
import { useState } from "react";

import { operator } from "../api/client.ts";
import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { Fact, Facts } from "../components/facts.tsx";
import { field, Labelled } from "../components/form.tsx";
import { PageHeader, SectionHeading } from "../components/page-heading.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { Choices } from "../fields/choices.tsx";
import { CreateField, DeleteField, SetChoices } from "../fields/dialogs.tsx";
import { definitions, type Field } from "../fields/fields.ts";
import { admin, may, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { useFields, useProjectDetail, useTemplateRequirement, useTemplates } from "../lib/reads.ts";
import { SetRequirement } from "../templates/dialogs.tsx";

type Signer = { kind: "file" | "service"; key_id?: number } | null;

/** What signs the project's flag sets, which only the server's configuration sets. */
function signs(signer: Signer): string {
  if (signer === null) return "None: its devices get no flag sets until the server's configuration gives it a signer";
  if (signer.kind === "service") return "A signing service, which names its keys itself";
  return `Key ID ${signer.key_id}, from a key file`;
}

function About({ project }: { project: string | undefined }) {
  const { data, error } = useProjectDetail(project);
  if (!data) return error ? <p role="alert">{error.message}</p> : <p>Loading…</p>;
  return (
    <Facts label="Project">
      <Fact name="Name">
        <span className="font-mono">{data.name}</span>
      </Fact>
      {/* The default project is in every install from the start. */}
      <Fact name="Created">{data.created_at === 0 ? "With the install" : <Ago at={data.created_at} />}</Fact>
      <Fact name="Signing key" className="col-span-2">
        {signs(data.signer as Signer)}
      </Fact>
    </Facts>
  );
}

/** Renames the project the page is of, which only a system admin may (IOF-386). The page
 * then follows it to its new name; the default project's names none. */
function RenameProject({ project, csrf, onClose, from }: Context & { from: string }) {
  const [typed, setTyped] = useState(from);
  const name = typed.trim();
  const navigate = useNavigate();
  const isDefault = project === undefined;
  return (
    <ChangeDialog
      title={`Rename ${from}`}
      project={undefined}
      onClose={onClose}
      label="Rename"
      ready={name !== "" && name !== from}
      change={() =>
        operator(undefined).PUT("/v1/projects/{name}/name", {
          params: { path: { name: from } },
          headers: { "X-IoF-CSRF": csrf },
          body: { name },
        })
      }
      // A page of the project under its old name would find nothing.
      goTo={isDefault ? undefined : () => navigate({ to: "/project-settings", search: { project: name } })}
    >
      <Labelled label="Name">
        <input data-start required autoComplete="off" spellCheck={false} className={field} value={typed} onChange={(event) => setTyped(event.target.value)} />
      </Labelled>
      <p className="text-ink-muted">
        Its flags, devices, keys and people's levels go with it. Saved links and scripts that name {from} stop working, and the name is
        free for a new project. Where the server's configuration names {from}, name the new name there and restart the server first.
        {isDefault && " It stays the default project, which a page or call that names no project is of."}
      </p>
    </ChangeDialog>
  );
}

function Templates({ project, manages, onSet }: { project: string | undefined; manages: boolean; onSet: (required: boolean) => void }) {
  const { data, error } = useTemplateRequirement(project);
  if (!data) return error ? <p role="alert">{error.message}</p> : <p>Loading…</p>;
  const { required } = data;
  return (
    <section aria-label="Flag templates" className="flex flex-wrap items-center gap-2.5 rounded-lg border border-line bg-surface px-4 py-2.5">
      <p className="mr-auto">
        {required
          ? "Every new flag must be created from one of the project's templates, an import's too."
          : "New flags can be created with or without a template."}{" "}
        <Link to="/flag-templates" search={{ project }}>
          See the templates
        </Link>
      </p>
      {manages && (
        <ChangeButton offer={required ? "Stop requiring a template" : "Require a template"} onClick={() => onSet(!required)}>
          {required ? "Stop requiring" : "Require"}
        </ChangeButton>
      )}
    </section>
  );
}

/** The fields the project gives its flags, which each flag and each template offer
 * (design/fields.md). */
function FlagFields(props: { project: string | undefined; manages: boolean; onEdit: (field: Field) => void; onDelete: (field: Field) => void }) {
  const { project, manages, onEdit, onDelete } = props;
  const { data, error } = useFields(project);
  if (!data) return error ? <p role="alert">{error.message}</p> : <p>Loading…</p>;
  const fields = definitions(data, "flag");
  return (
    <section aria-label="Flag fields" className="rounded-lg border border-line bg-surface">
      {fields.length === 0 ? (
        <p className="px-4 py-2.5">No flag fields yet. A flag field labels flags, such as the ticket each answers.</p>
      ) : (
        <Table aria-label="Flag fields" className="min-w-[40rem] [&_tr:last-child>td]:border-b-0">
          <colgroup>
            <col width="20%" />
            <col />
            {manages && <col width="180px" />}
          </colgroup>
          <thead>
            <tr>
              <TableHead scope="col">Field</TableHead>
              <TableHead scope="col">Choices</TableHead>
              {manages && (
                <TableHead scope="col">
                  <span className="sr-only">Changes</span>
                </TableHead>
              )}
            </tr>
          </thead>
          <tbody>
            {fields.map((field) => (
              <tr key={field.name} className="hover:bg-surface-hover">
                <TableCell className="truncate font-mono font-semibold" title={field.name}>
                  {field.name}
                </TableCell>
                <TableCell>
                  <Choices field={field} />
                </TableCell>
                {manages && (
                  <TableCell className="space-x-2 whitespace-nowrap py-1.5 text-right">
                    <ChangeButton offer="Edit" of={field.name} aria-label={`Edit ${field.name}`} onClick={() => onEdit(field)}>
                      Edit
                    </ChangeButton>
                    <ChangeButton offer="Delete" of={field.name} variant="warning" aria-label={`Delete ${field.name}`} onClick={() => onDelete(field)}>
                      Delete
                    </ChangeButton>
                  </TableCell>
                )}
              </tr>
            ))}
          </tbody>
        </Table>
      )}
    </section>
  );
}

type Ask =
  | { kind: "rename"; from: string }
  | { kind: "requirement"; required: boolean }
  | { kind: "create-field" }
  | { kind: "edit-field"; field: Field }
  | { kind: "delete-field"; field: Field };

export function ProjectSettingsPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  const templates = useTemplates(project);
  const detail = useProjectDetail(project);
  const [asked, setAsked] = useState<Ask>();
  if (!session) return <PageHeader title="Project settings" />;
  const manages = may(session, "flag-templates.manage");
  // The server tells the fields to anyone with a level, and lets only a project admin define them.
  const readsFields = session.level !== null;
  const managesFields = admin(session);
  const context = { project, csrf: session.csrf, onClose: () => setAsked(undefined) };
  const name = detail.data?.name;
  return (
    <>
      <PageHeader title="Project settings">
        {session.system_admin && name !== undefined && (
          <ChangeButton offer="Rename project" onClick={() => setAsked({ kind: "rename", from: name })}>
            Rename
          </ChangeButton>
        )}
      </PageHeader>
      <p className="text-ink-muted">The project's signer is set in the server's configuration, and can't be changed here.</p>
      <About project={project} />
      <SectionHeading>Flag templates</SectionHeading>
      <Templates project={project} manages={manages && templates.data !== undefined} onSet={(required) => setAsked({ kind: "requirement", required })} />
      {readsFields && (
        <>
          <div className="flex items-end gap-2.5">
            <div className="mr-auto">
              <SectionHeading>Flag fields</SectionHeading>
            </div>
            {managesFields && (
              <ChangeButton offer="Create flag field" aria-label="Create flag field" onClick={() => setAsked({ kind: "create-field" })}>
                Create
              </ChangeButton>
            )}
          </div>
          <p className="-mt-1.5 text-ink-muted">
            A flag field is something the project records about each of its flags, such as the team that owns it or the ticket it answers. Each flag sets it under
            Flag fields on its page or as it is created, and a template can give it.
          </p>
          <FlagFields
            project={project}
            manages={managesFields}
            onEdit={(field) => setAsked({ kind: "edit-field", field })}
            onDelete={(field) => setAsked({ kind: "delete-field", field })}
          />
        </>
      )}
      {asked?.kind === "rename" && <RenameProject {...context} from={asked.from} />}
      {asked?.kind === "requirement" && <SetRequirement {...context} required={asked.required} templates={templates.data?.templates.length ?? 0} />}
      {asked?.kind === "create-field" && <CreateField on="flag" {...context} />}
      {asked?.kind === "edit-field" && <SetChoices field={asked.field} {...context} />}
      {asked?.kind === "delete-field" && <DeleteField field={asked.field} {...context} />}
    </>
  );
}
