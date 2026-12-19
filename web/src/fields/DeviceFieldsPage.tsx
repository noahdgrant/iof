/** The fields the project's devices have, which groups can be defined by (design/fields.md). A
 * flag's fields are defined in Project settings and set in its details. */
import { Link } from "@tanstack/react-router";
import { useState } from "react";

import { ChangeButton } from "../components/change-button.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { admin, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { useFields } from "../lib/reads.ts";
import { Choices } from "./choices.tsx";
import { CreateField, DeleteField, MakeGroups, SetChoices } from "./dialogs.tsx";
import { definitions, type Field, groupsMade, marks, operatorsSet, setBy } from "./fields.ts";

/** What a project's admin can do to a field. */
interface Changes {
  edit: (field: Field) => void;
  delete: (field: Field) => void;
}

function Marks({ field }: { field: Field }) {
  const marked = marks(field);
  if (marked.length === 0) return <span className="text-ink-muted">None</span>;
  return (
    <span className="flex flex-wrap gap-1">
      {marked.map((mark) => (
        <Badge key={mark} kind={mark === "Must be known" ? "warn" : "neutral"}>
          {mark}
        </Badge>
      ))}
    </span>
  );
}

function FieldTable({ fields, changes }: { fields: Field[]; changes: Changes | undefined }) {
  return (
    <div className="rounded-lg border border-line bg-surface">
      <Table aria-label="Device fields" className="min-w-[52rem] [&_tr:last-child>td]:border-b-0">
        <colgroup>
          {/* The choices take what the others leave, so a field's sit on one line. */}
          <col width="15%" />
          <col width="13%" />
          <col width="15%" />
          <col />
          <col width="17%" />
          {changes && <col width="180px" />}
        </colgroup>
        <thead>
          <tr>
            <TableHead scope="col">Field</TableHead>
            <TableHead scope="col">Set by</TableHead>
            <TableHead scope="col">Marks</TableHead>
            <TableHead scope="col">Choices</TableHead>
            <TableHead scope="col">Makes groups</TableHead>
            {changes && (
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
              <TableCell>{setBy(field)}</TableCell>
              <TableCell>
                <Marks field={field} />
              </TableCell>
              <TableCell>
                <Choices field={field} />
              </TableCell>
              <TableCell>{groupsMade(field)}</TableCell>
              {changes && (
                <TableCell className="space-x-2 whitespace-nowrap py-1.5 text-right">
                  {/* IoF sets nothing about the values a device reports: such a field is only deleted. */}
                  {!field.reported && (
                    <ChangeButton offer="Edit" of={field.name} aria-label={`Edit ${field.name}`} onClick={() => changes.edit(field)}>
                      Edit
                    </ChangeButton>
                  )}
                  <ChangeButton offer="Delete" of={field.name} variant="warning" aria-label={`Delete ${field.name}`} onClick={() => changes.delete(field)}>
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

type Ask = { kind: "create" } | { kind: "edit"; field: Field } | { kind: "delete"; field: Field };

export function DeviceFieldsPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  const { data, error, isPending } = useFields(project);
  const [asked, setAsked] = useState<Ask>();
  const manages = admin(session) && !session?.own_flags;
  const fields = data && definitions(data, "device");
  const context = session && { project, csrf: session.csrf, onClose: () => setAsked(undefined) };
  return (
    <>
      <PageHeader title="Device fields">
        {manages && (
          <ChangeButton offer="Create device field" variant="primary" onClick={() => setAsked({ kind: "create" })}>
            Create
          </ChangeButton>
        )}
      </PageHeader>
      <p className="text-ink-muted">
        What devices are labelled with, which groups can be defined by. A flag's fields are set in its details, and defined in{" "}
        <Link to="/project-settings" search={{ project }}>
          Project settings
        </Link>
        .
      </p>
      {error && <p role="alert">{error.message}</p>}
      {isPending && <p>Loading…</p>}
      {fields &&
        (fields.length === 0 ? (
          <p className="rounded-lg border border-line bg-surface px-3 py-4">
            No device fields yet. A device field labels devices, such as the site each is at, and groups can be defined by its values.
          </p>
        ) : (
          <FieldTable
            fields={fields}
            changes={manages ? { edit: (field) => setAsked({ kind: "edit", field }), delete: (field) => setAsked({ kind: "delete", field }) } : undefined}
          />
        ))}
      {context && asked?.kind === "create" && <CreateField on="device" {...context} />}
      {context && asked?.kind === "edit" && (operatorsSet(asked.field) ? <SetChoices field={asked.field} {...context} /> : <MakeGroups field={asked.field} {...context} />)}
      {context && asked?.kind === "delete" && <DeleteField field={asked.field} {...context} />}
    </>
  );
}
