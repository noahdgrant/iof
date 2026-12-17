/** The install's projects and its change log, for those who manage the install
 * (design/projects.md). */
import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { useState } from "react";

import { answered, operator } from "../api/client.ts";
import { Said } from "../change-log/Said.tsx";
import { MADE } from "../change-log/words.ts";
import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { PageHeader, SectionHeading } from "../components/page-heading.tsx";
import { RowMenu } from "../components/row-menu.tsx";
import { Button } from "../components/ui/button.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";

/** The changes shown at first, and at each press for more. */
const CHANGES = 20;

function CreateProject({ csrf, onClose }: Pick<Context, "csrf" | "onClose">) {
  const [typed, setTyped] = useState("");
  const name = typed.trim();
  return (
    <ChangeDialog
      title="Create project"
      project={undefined}
      onClose={onClose}
      label="Create"
      ready={name !== ""}
      change={() => operator(undefined).POST("/v1/projects", { headers: { "X-IoF-CSRF": csrf }, body: { name } })}
    >
      <Labelled label="Name">
        <input data-start required autoComplete="off" spellCheck={false} className={field} value={typed} onChange={(event) => setTyped(event.target.value)} placeholder="water-meters" />
      </Labelled>
      <p className="text-ink-muted">
        It starts with no flags, devices or keys, and can't be deleted. Its devices get flags once the server's
        configuration gives it a signing key.
      </p>
    </ChangeDialog>
  );
}

function RenameProject({ csrf, onClose, from, isDefault }: Pick<Context, "csrf" | "onClose"> & { from: string; isDefault: boolean }) {
  const [typed, setTyped] = useState(from);
  const name = typed.trim();
  const navigate = useNavigate();
  const shown = useProject();
  return (
    <ChangeDialog
      title={`Rename ${from}`}
      project={undefined}
      onClose={onClose}
      label="Rename"
      ready={name !== "" && name !== from}
      change={() =>
        operator(undefined).PUT("/v1/projects/{name}/name", {
          params: { path: { name: from } },
          headers: { "X-IoF-CSRF": csrf },
          body: { name },
        })
      }
      // A page of the project under its old name would find nothing.
      goTo={shown === from ? () => navigate({ to: "/projects", search: { project: name } }) : undefined}
    >
      <Labelled label="New name">
        <input data-start required autoComplete="off" spellCheck={false} className={field} value={typed} onChange={(event) => setTyped(event.target.value)} />
      </Labelled>
      <p className="text-ink-muted">
        Its flags, devices, keys and people's roles go with it. Saved links and scripts that name {from} stop working, and the name is
        free for a new project. Where the server's configuration names {from}, name the new name there and restart the server first.
        {isDefault && " It stays the default project, which a page or call that names no project is of."}
      </p>
    </ChangeDialog>
  );
}

function Projects({ onRename }: { onRename: (project: { name: string; isDefault: boolean }) => void }) {
  const { data, error } = useQuery({
    queryKey: ["projects"],
    queryFn: () => answered(operator(undefined).GET("/v1/projects")),
  });
  if (!data) return error ? <p role="alert">{error.message}</p> : <p>Loading…</p>;
  return (
    <div className="rounded-lg border border-line bg-surface">
      <Table aria-label="Projects" className="[&_tr:last-child>td]:border-b-0">
        <colgroup>
          <col />
          <col width="30%" />
          <col width="52px" />
        </colgroup>
        <thead>
          <tr>
            <TableHead scope="col">Project</TableHead>
            <TableHead scope="col">Created</TableHead>
            <TableHead scope="col">
              <span className="sr-only">Changes</span>
            </TableHead>
          </tr>
        </thead>
        <tbody>
          {data.projects.map(({ name, created_at, default: isDefault }) => (
            <tr key={name} className="hover:bg-surface-hover">
              <TableCell>
                <Link
                  to="/flags"
                  search={{ project: isDefault ? undefined : name }}
                  title={name}
                  className="block truncate font-semibold text-primary no-underline hover:underline"
                >
                  {name}
                </Link>
                {/* The one a page, call or key that names no project is of, whatever its name. */}
                {isDefault && <span className="text-xs text-ink-muted">Default</span>}
              </TableCell>
              {/* The default project is in every install from the start. */}
              <TableCell>{created_at === 0 ? <span className="text-xs text-ink-muted">With the install</span> : <Ago at={created_at} />}</TableCell>
              <TableCell>
                <RowMenu of={name} changes={[{ label: "Rename", onSelect: () => onRename({ name, isDefault: isDefault === true }) }]} />
              </TableCell>
            </tr>
          ))}
        </tbody>
      </Table>
    </div>
  );
}

function InstallLog() {
  const [shown, setShown] = useState(CHANGES);
  const { data, error } = useQuery({
    queryKey: ["install-log"],
    queryFn: () => answered(operator(undefined).GET("/v1/install/change-log")),
  });
  const entries = [...(data?.entries ?? [])].reverse();
  if (!data) return error ? <p role="alert">{error.message}</p> : <p>Loading…</p>;
  return (
    <>
      <div className="rounded-lg border border-line bg-surface">
        {entries.length === 0 && <p className="px-3 py-4">No changes yet.</p>}
        <ol aria-label="Changes to the install">
          {entries.slice(0, shown).map((entry) => (
            <li key={entry.id} className="flex items-baseline gap-2.5 border-b border-line px-3 py-2 last:border-b-0">
              <details className="mr-auto min-w-0">
                <summary className="cursor-pointer break-words">
                  <b className="font-semibold">{entry.by}</b> <Said entry={entry} project={undefined} />
                </summary>
                <p className="mt-1 text-xs text-ink-muted">{MADE[entry.by_kind]}</p>
                <pre className="mt-1 font-mono text-xs break-all whitespace-pre-wrap text-ink-muted">{JSON.stringify(entry.detail, null, 2)}</pre>
              </details>
              <Ago at={entry.at} />
            </li>
          ))}
        </ol>
      </div>
      {entries.length > shown && (
        <Button className="self-start" onClick={() => setShown(shown + CHANGES)}>
          Show older changes
        </Button>
      )}
    </>
  );
}

export function ProjectsPage() {
  const { data: session } = useSession(useProject());
  const [creating, setCreating] = useState(false);
  const [renaming, setRenaming] = useState<{ name: string; isDefault: boolean }>();
  if (!session) return <PageHeader title="Projects" />;
  if (!session.install_admin) {
    return (
      <>
        <PageHeader title="Projects" />
        <p>Only install admins manage projects.</p>
      </>
    );
  }
  return (
    <>
      <PageHeader title="Projects">
        <ChangeButton offer="Create project" variant="primary" onClick={() => setCreating(true)}>
          Create
        </ChangeButton>
      </PageHeader>
      <Projects onRename={setRenaming} />
      <SectionHeading>Changes to the install</SectionHeading>
      <InstallLog />
      {creating && <CreateProject csrf={session.csrf} onClose={() => setCreating(false)} />}
      {renaming && <RenameProject csrf={session.csrf} from={renaming.name} isDefault={renaming.isDefault} onClose={() => setRenaming(undefined)} />}
    </>
  );
}
