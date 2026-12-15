/** The custom fields the project's devices and flags can have (design/fields.md). */
import { useState } from "react";

import { ChangeButton } from "../components/change-button.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { admin, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { useFields } from "../lib/reads.ts";
import { CreateField, RemoveField } from "./dialogs.tsx";
import { definitions, type Field } from "./fields.ts";

function FieldTable({ fields, remove }: { fields: Field[]; remove: ((field: Field) => void) | undefined }) {
  return (
    <div className="rounded-lg border border-line bg-surface">
      <Table aria-label="Fields" className="min-w-[34rem] [&_tr:last-child>td]:border-b-0">
        <colgroup>
          <col />
          <col width="15%" />
          <col width="15%" />
          <col width="15%" />
          <col width="15%" />
          {remove && <col width="110px" />}
        </colgroup>
        <thead>
          <tr>
            <TableHead scope="col">Field</TableHead>
            <TableHead scope="col">On</TableHead>
            <TableHead scope="col">Holds</TableHead>
            <TableHead scope="col">Set by</TableHead>
            <TableHead scope="col">Must be known</TableHead>
            {remove && (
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
              {remove && (
                <TableCell className="py-1.5 text-right">
                  <ChangeButton
                    offer="Remove"
                    of={`${field.name} from ${field.on}s`}
                    variant="warning"
                    aria-label={`Remove ${field.name} from ${field.on}s`}
                    onClick={() => remove(field)}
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
  const [asked, setAsked] = useState<"create" | Field>();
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
          <FieldTable fields={fields} remove={manages ? setAsked : undefined} />
        ))}
      {session && asked === "create" && <CreateField project={project} csrf={session.csrf} onClose={() => setAsked(undefined)} />}
      {session && typeof asked === "object" && (
        <RemoveField field={asked} project={project} csrf={session.csrf} onClose={() => setAsked(undefined)} />
      )}
    </>
  );
}
