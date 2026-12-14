/** A flag's custom fields, and setting them (design/fields.md). */
import { useState } from "react";

import { operator } from "../api/client.ts";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { SectionHeading } from "../components/page-heading.tsx";
import { Button } from "../components/ui/button.tsx";
import { useFields } from "../lib/reads.ts";
import type { Flag } from "./describe.ts";

export function Fields({ flag, onEdit }: { flag: Flag; onEdit: (() => void) | undefined }) {
  const fields = Object.entries(flag.fields ?? {});
  return (
    <section aria-label="Fields" className="flex flex-col gap-3">
      <div className="flex min-h-8 items-end gap-2.5">
        <div className="mr-auto">
          <SectionHeading>Fields</SectionHeading>
        </div>
        {onEdit && <Button onClick={onEdit}>Edit</Button>}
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

/** Sets the values of every field the project gives its flags, starting with those set. */
export function SetFields({ flag, project, csrf, onClose }: Context & { flag: Flag }) {
  const before = flag.fields ?? {};
  const [given, setGiven] = useState<Record<string, string>>(before);
  const defined = useFields(project);
  const names = defined.data?.flag;
  const fields = Object.fromEntries((names ?? []).flatMap((name) => (given[name] ? [[name, given[name]]] : [])));
  const changes = names?.some((name) => (given[name] ?? "") !== (before[name] ?? "")) ?? false;
  return (
    <ChangeDialog
      title={`Edit the fields of ${flag.name}`}
      project={project}
      onClose={onClose}
      label="Save"
      ready={changes}
      refused={defined.error?.message}
      change={() =>
        operator(project).PUT("/v1/flags/{name}/fields", {
          params: { path: { name: flag.name } },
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
          <input
            className={field}
            autoComplete="off"
            value={given[name] ?? ""}
            onChange={(event) => setGiven({ ...given, [name]: event.target.value })}
          />
        </Labelled>
      ))}
    </ChangeDialog>
  );
}
