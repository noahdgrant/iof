/** The custom fields the project's devices and flags can have (design/fields.md). */
import { useState } from "react";

import { ChangeButton } from "../components/change-button.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { admin, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { useFields } from "../lib/reads.ts";
import { CreateField, MakeGroups, RemoveField } from "./dialogs.tsx";
import { definitions, type Field, groupsMade } from "./fields.ts";

/** What a project's admin can do to a field. */
interface Changes {
  remove: (field: Field) => void;
  makeGroups: (field: Field) => void;
}

function FieldTable({ fields, changes }: { fields: Field[]; changes: Changes | undefined }) {
  return (
    <div className="rounded-lg border border-line bg-surface">
      <Table aria-label="Fields" className="min-w-[34rem] [&_tr:last-child>td]:border-b-0">
        <colgroup>
          <col />
          <col width="15%" />
          <col width="15%" />
          <col width="15%" />
          <col width="15%" />
          <col width="18%" />
          {changes && <col width="190px" />}
        </colgroup>
        <thead>
          <tr>
            <TableHead scope="col">Field</TableHead>
            <TableHead scope="col">On</TableHead>
            <TableHead scope="col">Holds</TableHead>
            <TableHead scope="col">Set by</TableHead>
            <TableHead scope="col">Must be known</TableHead>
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
            <tr key={`${field.on} ${field.name}`} className="hover:bg-surface-hover">
              <TableCell className="truncate font-semibold" title={field.name}>
                {field.name}
              </TableCell>
              <TableCell>{field.on === "device" ? "Devices" : "Flags"}</TableCell>
              <TableCell>{field.version ? "A version" : "Text"}</TableCell>
              <TableCell>{field.reported ? "The device" : field.connector ? "The connector" : "Operators"}</TableCell>
              <TableCell>{field.mustBeKnown ? "Yes" : "No"}</TableCell>
              <TableCell>{groupsMade(field)}</TableCell>
              {changes && (
                <TableCell className="space-x-2 py-1.5 text-right">
                  {field.connector && (
                    <ChangeButton offer="Set the groups" of={field.name} aria-label={`Set the groups ${field.name} makes`} onClick={() => changes.makeGroups(field)}>
                      Groups
                    </ChangeButton>
                  )}
                  <ChangeButton
                    offer="Remove"
                    of={`${field.name} from ${field.on}s`}
                    variant="warning"
                    aria-label={`Remove ${field.name} from ${field.on}s`}
                    onClick={() => changes.remove(field)}
                  >
                    Remove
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

export function FieldsPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  const { data, error, isPending } = useFields(project);
  const [asked, setAsked] = useState<"create" | { remove: Field } | { makeGroups: Field }>();
  const manages = admin(session) && !session?.own_flags;
  const fields = data && definitions(data);
  return (
    <>
      <PageHeader title="Fields">
        {manages && (
          <ChangeButton offer="Create field" variant="primary" onClick={() => setAsked("create")}>
            Create
          </ChangeButton>
        )}
      </PageHeader>
      {error && <p role="alert">{error.message}</p>}
      {isPending && <p>Loading…</p>}
      {fields &&
        (fields.length === 0 ? (
          <p className="rounded-lg border border-line bg-surface px-3 py-4">
            No fields yet. A field labels devices or flags, such as the site a device is at, and device fields can define groups.
          </p>
        ) : (
          <FieldTable
            fields={fields}
            changes={manages ? { remove: (field) => setAsked({ remove: field }), makeGroups: (field) => setAsked({ makeGroups: field }) } : undefined}
          />
        ))}
      {session && asked === "create" && <CreateField project={project} csrf={session.csrf} onClose={() => setAsked(undefined)} />}
      {session && typeof asked === "object" && "remove" in asked && (
        <RemoveField field={asked.remove} project={project} csrf={session.csrf} onClose={() => setAsked(undefined)} />
      )}
      {session && typeof asked === "object" && "makeGroups" in asked && (
        <MakeGroups field={asked.makeGroups} project={project} csrf={session.csrf} onClose={() => setAsked(undefined)} />
      )}
    </>
  );
}
