/** The fields the project's devices have, which groups can be defined by (design/fields.md). */
import { useState } from "react";

import { ChangeButton } from "../components/change-button.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { admin, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { useFields } from "../lib/reads.ts";
import { Choices } from "./choices.tsx";
import { CreateField, DeleteField, EditField } from "./dialogs.tsx";
import { definitions, type Field, groupsMade, SETS, sourceOf } from "./fields.ts";

/** What a project's admin can do to a field. */
interface Changes {
  edit: (field: Field) => void;
  delete: (field: Field) => void;
}

function FieldTable({ fields, changes }: { fields: Field[]; changes: Changes | undefined }) {
  return (
    <div className="rounded-lg border border-line bg-surface">
      <Table aria-label="Device fields" className="min-w-[52rem] [&_tr:last-child>td]:border-b-0">
        <colgroup>
          {/* The allowed values take what the others leave, so a field's sit on one line. */}
          <col width="16%" />
          <col width="9%" />
          <col width="14%" />
          <col width="10%" />
          <col />
          <col width="17%" />
          {changes && <col width="180px" />}
        </colgroup>
        <thead>
          <tr>
            <TableHead scope="col">Field</TableHead>
            <TableHead scope="col">Type</TableHead>
            <TableHead scope="col">Set by</TableHead>
            <TableHead scope="col">Required</TableHead>
            <TableHead scope="col">Allowed values</TableHead>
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
              <TableCell>{field.version ? "Version" : "Text"}</TableCell>
              <TableCell>{SETS[sourceOf(field)]}</TableCell>
              <TableCell>{field.mustBeKnown ? "Yes" : "No"}</TableCell>
              <TableCell>
                <Choices field={field} />
              </TableCell>
              <TableCell>{groupsMade(field)}</TableCell>
              {changes && (
                <TableCell className="space-x-2 whitespace-nowrap py-1.5 text-right">
                  <ChangeButton offer="Edit" of={field.name} aria-label={`Edit ${field.name}`} onClick={() => changes.edit(field)}>
                    Edit
                  </ChangeButton>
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
  const manages = admin(session);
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
        Labels for your devices, such as the site each is at. Groups can be defined by them.
      </p>
      {error && <p role="alert">{error.message}</p>}
      {isPending && <p>Loading…</p>}
      {fields &&
        (fields.length === 0 ? (
          <p className="rounded-lg border border-line bg-surface px-3 py-4">
            No device fields yet.
          </p>
        ) : (
          <FieldTable
            fields={fields}
            changes={manages ? { edit: (field) => setAsked({ kind: "edit", field }), delete: (field) => setAsked({ kind: "delete", field }) } : undefined}
          />
        ))}
      {context && asked?.kind === "create" && <CreateField on="device" {...context} />}
      {context && asked?.kind === "edit" && <EditField field={asked.field} {...context} />}
      {context && asked?.kind === "delete" && <DeleteField field={asked.field} {...context} />}
    </>
  );
}
