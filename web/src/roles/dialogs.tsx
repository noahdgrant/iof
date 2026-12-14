/** The changes to a project's custom roles. */
import { useState } from "react";

import { operator } from "../api/client.ts";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { changed } from "../lib/changed.ts";
import { areas, permissionWords, type Permission } from "./permissions.ts";
import type { Role } from "../access/describe.ts";

/** A box for each of the permissions offered, under their headings. */
function Boxes({ offered, held, onChange }: { offered: Permission[]; held: Permission[]; onChange: (held: Permission[]) => void }) {
  return (
    <div className="max-h-[50vh] overflow-y-auto rounded-md border border-line px-3 py-2">
      {areas(offered).map(({ heading, permissions }, area) => (
        <fieldset key={heading} className="mb-2 last:mb-0">
          <legend className="py-1 text-xs text-ink-muted">{heading}</legend>
          {permissions.map((permission, at) => (
            <label key={permission} className="flex min-h-7 cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                // Where a dialog with no field before the boxes starts.
                data-start={(area === 0 && at === 0) || undefined}
                className="shrink-0 accent-primary"
                checked={held.includes(permission)}
                onChange={(event) => onChange(event.target.checked ? [...held, permission] : held.filter((each) => each !== permission))}
              />
              <span className="mr-auto">{permissionWords(permission)}</span>
              <span className="hidden font-mono text-xs text-ink-muted sm:inline">{permission}</span>
            </label>
          ))}
        </fieldset>
      ))}
    </div>
  );
}

const WIDE = "w-[min(620px,94%)]";

/** `offered` are the permissions the person holds, the only ones they may give. */
export function CreateRole({ offered, project, csrf, onClose }: Context & { offered: Permission[] }) {
  const [typed, setTyped] = useState("");
  const [held, setHeld] = useState<Permission[]>([]);
  const name = typed.trim();
  return (
    <ChangeDialog
      title="Create role"
      project={project}
      onClose={onClose}
      className={WIDE}
      label="Create"
      ready={name !== ""}
      change={() => operator(project).POST("/v1/roles", { headers: { "X-IoF-CSRF": csrf }, body: { name, permissions: held } })}
    >
      <Labelled label="Name">
        <input data-start required autoComplete="off" className={field} value={typed} onChange={(event) => setTyped(event.target.value)} placeholder="release-manager" />
      </Labelled>
      <Boxes offered={offered} held={held} onChange={setHeld} />
      <p className="mt-2 min-h-5 text-xs text-ink-muted" aria-live="polite">
        {held.length === 0 && "With no permission, it sees the flags, roles and teams, and changes nothing."}
      </p>
    </ChangeDialog>
  );
}

/** `last` is the role as last read, and `role` as it was when the dialog opened. */
export function SetRole({ role, last, offered, project, csrf, onClose }: Context & { role: Role; last: Role | undefined; offered: Permission[] }) {
  const [held, setHeld] = useState(role.permissions);
  const { removed, words } = changed(role.permissions, held);
  // What the role has and the person does not can be taken off it, and not kept.
  const beyond = held.filter((permission) => !offered.includes(permission));
  return (
    <ChangeDialog
      title={`Edit ${role.name}`}
      project={project}
      onClose={onClose}
      className={WIDE}
      label="Save"
      danger={removed > 0}
      replaces={last?.permissions}
      ready={words !== "" && beyond.length === 0}
      refused={beyond.length > 0 ? `You can't give what you do not have: ${beyond.join(", ")}.` : undefined}
      change={() =>
        operator(project).PUT("/v1/roles/{name}", {
          params: { path: { name: role.name } },
          headers: { "X-IoF-CSRF": csrf },
          body: { permissions: held },
        })
      }
    >
      <Boxes offered={[...new Set([...offered, ...role.permissions])]} held={held} onChange={setHeld} />
      <p className="mt-2 min-h-5 font-medium" aria-live="polite">
        {words && `This ${words}, at once for every person and key with the role.`}
      </p>
    </ChangeDialog>
  );
}

export function DeleteRole({ role, project, csrf, onClose }: Context & { role: Role }) {
  return (
    <ChangeDialog
      title={`Delete ${role.name}`}
      project={project}
      onClose={onClose}
      label="Delete"
      danger
      change={() => operator(project).DELETE("/v1/roles/{name}", { params: { path: { name: role.name } }, headers: { "X-IoF-CSRF": csrf } })}
    >
      <p>A role that a person, a key or the server's sign-in mapping still has is not deleted.</p>
    </ChangeDialog>
  );
}
