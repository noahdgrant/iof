/** What a project's admins set about the project as a whole, and what IoF knows of it that
 * they should see (design/ui.md, design/projects.md). A later setting of the project joins
 * here as a section of its own. */
import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState } from "react";

import { answered, operator } from "../api/client.ts";
import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { Fact, Facts } from "../components/facts.tsx";
import { PageHeader, SectionHeading } from "../components/page-heading.tsx";
import { RowMenu } from "../components/row-menu.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { Choices } from "../fields/choices.tsx";
import { CreateField, DeleteField, SetChoices } from "../fields/dialogs.tsx";
import { definitions, type Field } from "../fields/fields.ts";
import { admin, may, mayEverywhere, mayUnlimited, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { useFields, useProjectDetail, useTemplateRequirement, useTemplates } from "../lib/reads.ts";
import { SetRequirement } from "../templates/dialogs.tsx";
import { AddExclusion, RemoveExclusion } from "./dialogs.tsx";
import type { StandingExclusion } from "./standing.ts";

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

/** The project's standing exclusions: each group, why it is held off every flag, and who
 * added it when (IOF-400). Any role reads them. */
function StandingExclusions(props: {
  project: string | undefined;
  exclusions: StandingExclusion[] | undefined;
  error: Error | null;
  manages: boolean;
  readsDevices: boolean;
  onRemove: (exclusion: StandingExclusion) => void;
}) {
  const { project, exclusions, error, manages, readsDevices, onRemove } = props;
  if (!exclusions) return error ? <p role="alert">{error.message}</p> : <p>Loading…</p>;
  return (
    <section aria-label="Standing exclusions" className="rounded-lg border border-line bg-surface">
      {exclusions.length === 0 ? (
        <p className="px-4 py-2.5">No group is held off every flag.</p>
      ) : (
        <Table aria-label="Standing exclusions" className="min-w-[40rem] [&_tr:last-child>td]:border-b-0">
          <colgroup>
            <col width="22%" />
            <col />
            <col width="18%" />
            <col width="13%" />
            {manages && <col width="52px" />}
          </colgroup>
          <thead>
            <tr>
              <TableHead scope="col">Group</TableHead>
              <TableHead scope="col">Why</TableHead>
              <TableHead scope="col">Added by</TableHead>
              <TableHead scope="col">Added</TableHead>
              {manages && (
                <TableHead scope="col">
                  <span className="sr-only">Changes</span>
                </TableHead>
              )}
            </tr>
          </thead>
          <tbody>
            {exclusions.map((exclusion) => (
              <tr key={exclusion.group} className="hover:bg-surface-hover">
                <TableCell className="truncate font-semibold" title={exclusion.group}>
                  {readsDevices ? (
                    <Link to="/groups/$name" params={{ name: exclusion.group }} search={{ project }} className="no-underline hover:underline">
                      {exclusion.group}
                    </Link>
                  ) : (
                    exclusion.group
                  )}
                </TableCell>
                <TableCell className="break-words">{exclusion.why}</TableCell>
                <TableCell className="truncate" title={exclusion.added_by}>
                  {exclusion.added_by}
                </TableCell>
                <TableCell>
                  <Ago at={exclusion.added_at} />
                </TableCell>
                {manages && (
                  <TableCell>
                    <RowMenu of={exclusion.group} changes={[{ label: "Remove", danger: true, onSelect: () => onRemove(exclusion) }]} />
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

/** The fields the project gives its flags, which each flag's details and each template's offer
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
  | { kind: "requirement"; required: boolean }
  | { kind: "create-field" }
  | { kind: "edit-field"; field: Field }
  | { kind: "delete-field"; field: Field }
  | { kind: "add-exclusion" }
  | { kind: "remove-exclusion"; exclusion: StandingExclusion };

export function ProjectSettingsPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  const templates = useTemplates(project);
  const standing = useQuery({
    queryKey: ["standing-exclusions", project],
    queryFn: () => answered(operator(project).GET("/v1/standing-exclusions")),
  });
  const [asked, setAsked] = useState<Ask>();
  if (!session) return <PageHeader title="Project settings" />;
  const manages = mayUnlimited(session, "flag-templates.manage");
  // A standing exclusion reaches devices of every group, so it needs a role not limited to them.
  const managesStanding = mayEverywhere(session, "standing-exclusions.manage");
  const readsDevices = may(session, "devices.read");
  // The server tells the fields to nobody limited to groups, and lets only an admin who is not
  // limited to their own flags define them.
  const readsFields = session.role !== null && session.groups === null;
  const managesFields = admin(session) && !session.own_flags;
  const exclusions = standing.data?.standing_exclusions;
  const context = { project, csrf: session.csrf, onClose: () => setAsked(undefined) };
  return (
    <>
      <PageHeader title="Project settings" />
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
            What each flag's details offer, on its page and in each template's form. A field with choices is a list; one without takes
            any text.
          </p>
          <FlagFields
            project={project}
            manages={managesFields}
            onEdit={(field) => setAsked({ kind: "edit-field", field })}
            onDelete={(field) => setAsked({ kind: "delete-field", field })}
          />
        </>
      )}
      <div className="flex items-end gap-2.5">
        <div className="mr-auto">
          <SectionHeading>Standing exclusions</SectionHeading>
        </div>
        {managesStanding && exclusions !== undefined && (
          <ChangeButton offer="Add standing exclusion" onClick={() => setAsked({ kind: "add-exclusion" })}>
            Add
          </ChangeButton>
        )}
      </div>
      <p className="-mt-1.5 text-ink-muted">
        Every flag of the project is off for each device these groups hold, whatever else says, flags made later included. A flag
        can't be closed as kept while one of them holds a device that declares it.
      </p>
      <StandingExclusions
        project={project}
        exclusions={exclusions}
        error={standing.error}
        manages={managesStanding}
        readsDevices={readsDevices}
        onRemove={(exclusion) => setAsked({ kind: "remove-exclusion", exclusion })}
      />
      {asked?.kind === "requirement" && <SetRequirement {...context} required={asked.required} templates={templates.data?.templates.length ?? 0} />}
      {asked?.kind === "create-field" && <CreateField on="flag" {...context} />}
      {asked?.kind === "edit-field" && <SetChoices field={asked.field} {...context} />}
      {asked?.kind === "delete-field" && <DeleteField field={asked.field} {...context} />}
      {asked?.kind === "add-exclusion" && <AddExclusion {...context} taken={exclusions?.map(({ group }) => group) ?? []} readsDevices={readsDevices} />}
      {asked?.kind === "remove-exclusion" && <RemoveExclusion {...context} exclusion={asked.exclusion} readsDevices={readsDevices} />}
    </>
  );
}
