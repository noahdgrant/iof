/** The install's projects and its change log, for those who manage the install
 * (design/projects.md). */
import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState } from "react";

import { answered, operator } from "../api/client.ts";
import { Ago } from "../components/ago.tsx";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { PageHeader, SectionHeading } from "../components/page-heading.tsx";
import { Button } from "../components/ui/button.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { useSession } from "../lib/person.ts";
import { REFRESH_MS } from "../lib/polling.ts";
import { useProject } from "../lib/project.ts";
import { didToInstall, MADE } from "./history.ts";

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
        It starts with no flags, devices or keys, and can't be renamed or deleted. Its devices get flags once the server's
        configuration gives it a signing key.
      </p>
    </ChangeDialog>
  );
}

function Projects() {
  const { data, error } = useQuery({
    queryKey: ["projects"],
    refetchInterval: REFRESH_MS,
    queryFn: () => answered(operator(undefined).GET("/v1/projects")),
  });
  if (!data) return error ? <p role="alert">{error.message}</p> : <p>Loading…</p>;
  return (
    <div className="rounded-lg border border-line bg-surface">
      <Table aria-label="Projects" className="[&_tr:last-child>td]:border-b-0">
        <colgroup>
          <col />
          <col width="30%" />
        </colgroup>
        <thead>
          <tr>
            <TableHead scope="col">Project</TableHead>
            <TableHead scope="col">Created</TableHead>
          </tr>
        </thead>
        <tbody>
          {data.projects.map(({ name, created_at }) => (
            <tr key={name} className="hover:bg-surface-hover">
              <TableCell>
                <Link
                  to="/flags"
                  search={{ project: name === "default" ? undefined : name }}
                  title={name}
                  className="block truncate font-semibold text-primary no-underline hover:underline"
                >
                  {name}
                </Link>
              </TableCell>
              {/* The default project is in every install from the start. */}
              <TableCell>{created_at === 0 ? <span className="text-xs text-ink-muted">With the install</span> : <Ago at={created_at} />}</TableCell>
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
    refetchInterval: REFRESH_MS,
    queryFn: () => answered(operator(undefined).GET("/v1/install/change-log")),
  });
  const entries = [...(data?.entries ?? [])].reverse();
  const people = useQuery({
    queryKey: ["people", "all"],
    enabled: entries.some((entry) => (entry.action as string) === "set_install_admin"),
    queryFn: () => answered(operator(undefined).GET("/v1/people")),
  });
  const person = (id: number) => people.data?.people.find((each) => each.id === id)?.name;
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
                  <b className="font-semibold">{entry.by}</b> {didToInstall(entry, person)}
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
        <Button variant="primary" onClick={() => setCreating(true)}>
          Create
        </Button>
      </PageHeader>
      <Projects />
      <SectionHeading>Changes to the install</SectionHeading>
      <InstallLog />
      {creating && <CreateProject csrf={session.csrf} onClose={() => setCreating(false)} />}
    </>
  );
}
