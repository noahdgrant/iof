/** The custom fields the project's devices and flags can have (design/fields.md). */
import { useState } from "react";

import { ChangeButton } from "../components/change-button.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { admin, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { useFields } from "../lib/reads.ts";
import { CreateField, MakeGroups, RemoveField, SetChoices } from "./dialogs.tsx";
import { definitions, noChoices, type Field, groupsMade, operatorsSet, setBy } from "./fields.ts";

/** What a project's admin can do to a field. */
interface Changes {
  remove: (field: Field) => void;
  makeGroups: (field: Field) => void;
  choose: (field: Field) => void;
}

/** A field's choices as values, or why it has none. */
function Choices({ field }: { field: Field }) {
  const none = noChoices(field);
  if (none) return <span className="text-xs text-ink-muted">{none}</span>;
  if (!field.choices) return <span className="text-ink-muted">Any text</span>;
  return (
    <span className="flex flex-wrap gap-1">
      {field.choices.map((choice) => (
        <code key={choice} className="whitespace-nowrap rounded bg-surface-muted px-1.5 font-mono text-xs">
          {choice}
        </code>
      ))}
    </span>
  );
}

function FieldTable({ fields, changes }: { fields: Field[]; changes: Changes | undefined }) {
  return (
    <div className="rounded-lg border border-line bg-surface">
      <Table aria-label="Fields" className="min-w-[64rem] [&_tr:last-child>td]:border-b-0">
        <colgroup>
          {/* The field's name and its choices share what the others leave. */}
          <col />
          <col width="90px" />
          <col width="100px" />
          <col width="120px" />
          <col width="120px" />
          <col width="170px" />
          <col />
          {changes && <col width="250px" />}
        </colgroup>
        <thead>
          <tr>
            <TableHead scope="col">Field</TableHead>
            <TableHead scope="col">On</TableHead>
            <TableHead scope="col">Holds</TableHead>
            <TableHead scope="col">Set by</TableHead>
            <TableHead scope="col">Must be known</TableHead>
            <TableHead scope="col">Makes groups</TableHead>
            <TableHead scope="col">Choices</TableHead>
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
              <TableCell>{setBy(field)}</TableCell>
              <TableCell>{field.mustBeKnown ? "Yes" : "No"}</TableCell>
              <TableCell>{groupsMade(field)}</TableCell>
              <TableCell>
                <Choices field={field} />
              </TableCell>
              {changes && (
                <TableCell className="space-x-2 py-1.5 text-right">
                  {operatorsSet(field) && (
                    <ChangeButton offer="Set the choices" of={field.name} aria-label={`Set the choices of ${field.name}`} onClick={() => changes.choose(field)}>
                      Choices
                    </ChangeButton>
                  )}
                  {(field.connector || field.plugin) && (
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
  const [asked, setAsked] = useState<"create" | { remove: Field } | { makeGroups: Field } | { choose: Field }>();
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
            changes={
              manages
                ? { remove: (field) => setAsked({ remove: field }), makeGroups: (field) => setAsked({ makeGroups: field }), choose: (field) => setAsked({ choose: field }) }
                : undefined
            }
          />
        ))}
      {session && asked === "create" && <CreateField project={project} csrf={session.csrf} onClose={() => setAsked(undefined)} />}
      {session && typeof asked === "object" && "remove" in asked && (
        <RemoveField field={asked.remove} project={project} csrf={session.csrf} onClose={() => setAsked(undefined)} />
      )}
      {session && typeof asked === "object" && "makeGroups" in asked && (
        <MakeGroups field={asked.makeGroups} project={project} csrf={session.csrf} onClose={() => setAsked(undefined)} />
      )}
      {session && typeof asked === "object" && "choose" in asked && (
        <SetChoices field={asked.choose} project={project} csrf={session.csrf} onClose={() => setAsked(undefined)} />
      )}
    </>
  );
}
