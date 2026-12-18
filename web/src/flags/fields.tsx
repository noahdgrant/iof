/** A flag's custom fields, and setting them (design/fields.md). */
import { useState } from "react";

import { operator } from "../api/client.ts";
import { ChangeButton } from "../components/change-button.tsx";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { Labelled } from "../components/form.tsx";
import { SectionHeading } from "../components/page-heading.tsx";
import { choicesOn } from "../fields/fields.ts";
import { FieldValue } from "../fields/value.tsx";
import { useFields } from "../lib/reads.ts";
import type { Flag } from "./describe.ts";
import { Editing, type Held } from "./editing.tsx";

export function Fields({ flag, onEdit }: { flag: Flag; onEdit: (() => void) | undefined }) {
  const fields = Object.entries(flag.fields ?? {});
  return (
    <section aria-label="Fields" className="flex flex-col gap-3">
      <div className="flex min-h-8 items-end gap-2.5">
        <div className="mr-auto">
          <SectionHeading>Fields</SectionHeading>
        </div>
        {onEdit && (
          <ChangeButton offer="Edit fields" onClick={onEdit}>
            Edit
          </ChangeButton>
        )}
      </div>
      <div className="rounded-lg border border-line bg-surface">
        {fields.length === 0 ? (
          <p className="px-4 py-2.5">No fields are set.</p>
        ) : (
          <dl>
            {fields.map(([name, value]) => (
              <div key={name} className="grid min-h-10 grid-cols-[2fr_3fr] items-center gap-4 border-b border-line px-4 py-1.5 last:border-b-0">
                <dt className="break-words text-ink-muted">{name}</dt>
                <dd className="break-words">{value}</dd>
              </div>
            ))}
          </dl>
        )}
      </div>
    </section>
  );
}

type Values = Record<string, string>;

const valuesIn = (flag: Flag): Values => flag.fields ?? {};

/** Sets the values of every field the project gives its flags, starting with those set. */
export function SetFields(props: Context & { name: string }) {
  const title = `Edit the fields of ${props.name}`;
  return (
    <Editing {...props} title={title} values={valuesIn}>
      {(before, held) => <FieldsForm {...props} title={title} before={before} held={held} />}
    </Editing>
  );
}

function FieldsForm(props: Context & { name: string; title: string; before: Values; held: Held<Values> }) {
  const { name: flag, title, before, held, project, csrf, onClose } = props;
  const [given, setGiven] = useState<Values>(before);
  const defined = useFields(project);
  // One the flag has a value of is there too, though it was defined since the list was read.
  const names = defined.data && [...new Set([...defined.data.flag, ...Object.keys(before)])];
  const choices = choicesOn(defined.data, "flag");
  const fields = Object.fromEntries(Object.entries(given).filter(([, value]) => value));
  const changes = names?.some((name) => (given[name] ?? "") !== (before[name] ?? "")) ?? false;
  return (
    <ChangeDialog
      title={title}
      project={project}
      onClose={onClose}
      label="Save"
      ready={changes}
      refused={defined.error?.message}
      {...held}
      change={() =>
        operator(project).PUT("/v1/flags/{name}/fields", {
          params: { path: { name: flag } },
          headers: { "X-IoF-CSRF": csrf },
          body: { fields },
        })
      }
    >
      {names?.length === 0 ? (
        <p>The project has no fields for flags.</p>
      ) : (
        <p className="mb-3 text-ink-muted">They describe the flag and change nothing on a device. One left empty has no value.</p>
      )}
      {names?.map((name) => (
        <Labelled key={name} label={name}>
          <FieldValue value={given[name] ?? ""} choices={choices[name]} onChange={(value) => setGiven({ ...given, [name]: value })} />
        </Labelled>
      ))}
    </ChangeDialog>
  );
}
