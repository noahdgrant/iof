/** The project's roles: the built-in ones and those its admins made, each with its
 * permissions (design/roles.md). */
import { useState } from "react";

import { PageHeader } from "../components/page-heading.tsx";
import { RowMenu } from "../components/row-menu.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { Button } from "../components/ui/button.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { mayUnlimited, useSession } from "../lib/person.ts";
import { REFRESH_MS } from "../lib/polling.ts";
import { useProject } from "../lib/project.ts";
import { useRoles } from "../lib/reads.ts";
import type { Role } from "../access/describe.ts";
import { CreateRole, DeleteRole, SetRole } from "./dialogs.tsx";
import { permissionWords, type Permission } from "./permissions.ts";

type Ask = { kind: "create" } | { kind: "set" | "delete"; role: Role };

export function RolesPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  const { data, error } = useRoles(project, { refetchInterval: REFRESH_MS });
  const [asked, setAsked] = useState<Ask>();
  if (!session) return <PageHeader title="Roles" />;
  const manages = mayUnlimited(session, "roles.manage");
  const context = { project, csrf: session.csrf, onClose: () => setAsked(undefined) };
  // The admin role holds every permission there is, in the API's order.
  const every = data?.roles.find(({ name, built_in }) => built_in && name === "admin")?.permissions ?? [];
  const offered: Permission[] = every.filter((permission) => session.permissions.includes(permission));
  return (
    <>
      <PageHeader title="Roles">
        {manages && data && (
          <Button variant="primary" onClick={() => setAsked({ kind: "create" })}>
            Create
          </Button>
        )}
      </PageHeader>
      {error && <p role="alert">{error.message}</p>}
      {!data && !error && <p>Loading…</p>}
      {data && (
        <div className="rounded-lg border border-line bg-surface">
          <Table aria-label="Roles" className="min-w-[40rem] [&_tr:last-child>td]:border-b-0">
            <colgroup>
              <col width="24%" />
              <col />
              {manages && <col width="52px" />}
            </colgroup>
            <thead>
              <tr>
                <TableHead scope="col">Role</TableHead>
                <TableHead scope="col">Permissions</TableHead>
                {manages && (
                  <TableHead scope="col">
                    <span className="sr-only">Changes</span>
                  </TableHead>
                )}
              </tr>
            </thead>
            <tbody>
              {data.roles.map((role) => (
                <tr key={role.name} className="hover:bg-surface-hover">
                  <TableCell className="align-top">
                    <span className="block truncate font-semibold" title={role.name}>
                      {role.name}
                    </span>
                    {role.built_in && <span className="text-xs text-ink-muted">Built in</span>}
                  </TableCell>
                  <TableCell className="align-top">
                    {role.permissions.length === 0 ? (
                      <span className="text-ink-muted">None</span>
                    ) : (
                      <ul className="flex flex-wrap gap-1.5">
                        {role.permissions.map((permission) => (
                          <li key={permission} title={permission}>
                            <Badge className="py-0.5 text-ink whitespace-normal">{permissionWords(permission)}</Badge>
                          </li>
                        ))}
                      </ul>
                    )}
                  </TableCell>
                  {manages && (
                    <TableCell className="align-top">
                      <RowMenu
                        of={role.name}
                        changes={
                          role.built_in
                            ? []
                            : [
                                { label: "Edit", onSelect: () => setAsked({ kind: "set", role }) },
                                { label: "Delete", danger: true, onSelect: () => setAsked({ kind: "delete", role }) },
                              ]
                        }
                      />
                    </TableCell>
                  )}
                </tr>
              ))}
            </tbody>
          </Table>
        </div>
      )}
      {asked?.kind === "create" && <CreateRole {...context} offered={offered} />}
      {asked?.kind === "set" && <SetRole {...context} role={asked.role} last={data?.roles.find(({ name }) => name === asked.role.name)} offered={offered} />}
      {asked?.kind === "delete" && <DeleteRole {...context} role={asked.role} />}
    </>
  );
}
