/** A flag's values of the project's flag fields, and setting them (design/fields.md). */
import { Link } from "@tanstack/react-router";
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
import { details } from "./details.ts";
import { Editing, type Held } from "./editing.tsx";

/** Each field the project gives its flags, with the flag's value or "No value"; where the
 * project has none, says where they are defined. */
export function FlagFields(props: { flag: Flag; project: string | undefined; readsFields: boolean; onEdit: (() => void) | undefined }) {
  const { flag, project, readsFields, onEdit } = props;
  const defined = useFields(project, { enabled: readsFields });
  // Whoever may not read the project's fields sees the flag's values alone.
  const rows = details(defined.data?.flag, flag.fields ?? {});
  return (
    <section aria-label="Flag fields" className="flex flex-col gap-3">
      <div className="flex min-h-8 items-end gap-2.5">
        <div className="mr-auto">
          <SectionHeading>Flag fields</SectionHeading>
        </div>
        {onEdit && (
          <ChangeButton offer="Edit flag fields" aria-label="Edit flag fields" onClick={onEdit}>
            Edit
          </ChangeButton>
        )}
      </div>
      <div className="rounded-lg border border-line bg-surface">
        {rows.length === 0 ? (
          <p className="px-4 py-2.5">
            {defined.data ? (
              <>
                The project has no flag fields. They are defined in{" "}
                <Link to="/project-settings" search={{ project }}>
                  Project settings
                </Link>
                .
              </>
            ) : (
              "No flag fields are set."
            )}
          </p>
        ) : (
          <dl>
            {rows.map(({ name, value }) => (
              <div key={name} className="grid min-h-10 grid-cols-[2fr_3fr] items-center gap-4 border-b border-line px-4 py-1.5 last:border-b-0">
                <dt className="break-words font-mono text-ink-muted">{name}</dt>
                <dd className="break-words">{value ?? <span className="text-ink-muted">No value</span>}</dd>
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

/** Sets the flag's value of every field the project gives its flags, starting with those set. */
export function EditFlagFields(props: Context & { name: string }) {
  const title = "Edit flag fields";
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
      {names?.length === 0 && <p className="mb-3">The project has no flag fields.</p>}
      {names?.map((name) => (
        <Labelled key={name} label={name}>
          <FieldValue value={given[name] ?? ""} choices={choices[name]} onChange={(value) => setGiven({ ...given, [name]: value })} />
        </Labelled>
      ))}
      <WhereDefined project={project} />
    </ChangeDialog>
  );
}

/** Where the project's flag fields, and their choices, are defined. */
export function WhereDefined({ project }: { project: string | undefined }) {
  return (
    <p className="text-xs text-ink-muted">
      Which fields there are, and their choices, is set in{" "}
      <Link to="/project-settings" search={{ project }}>
        Project settings
      </Link>
      .
    </p>
  );
}
