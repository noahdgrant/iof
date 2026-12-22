/** The project's decision hooks: each service asked before a change that can turn a flag
 * on, how long the change waits for it, and what its silence does. */
import { Link } from "@tanstack/react-router";
import { useState } from "react";

import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { ShownOnce } from "../components/secret.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { count } from "../lib/count.ts";
import { admin, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { RULES, SetDecisionHook, type DecisionHook } from "./dialogs.tsx";
import { useDecisionHooks } from "./reads.ts";

type Ask = { kind: "register" } | { kind: "secret"; secret: string };

function Row({ hook, project }: { hook: DecisionHook; project: string | undefined }) {
  return (
    <tr className="hover:bg-surface-hover">
      <TableCell>
        <Link
          to="/decision-hooks/$id"
          params={{ id: String(hook.id) }}
          search={{ project }}
          title={hook.url}
          className="block truncate font-semibold text-primary no-underline hover:underline"
        >
          {hook.url}
        </Link>
        <span className="block text-xs text-ink-muted">ID {hook.id}</span>
      </TableCell>
      <TableCell className="tabular-nums">{count(hook.timeout_ms)} ms</TableCell>
      <TableCell>{RULES[hook.on_no_answer]}</TableCell>
      <TableCell>
        <Ago at={hook.created_at} />
      </TableCell>
    </tr>
  );
}

export function DecisionHooksPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  const manages = admin(session);
  // A secret is held here alone, so that leaving the page loses it.
  const [asked, ask] = useState<Ask>();
  const { data, error } = useDecisionHooks(project, manages);
  if (!session) return <PageHeader title="Decision hooks" />;
  const context = { project, csrf: session.csrf, onClose: () => ask(undefined) };
  const onSecret = (secret: string) => ask({ kind: "secret", secret });
  return (
    <>
      <PageHeader title="Decision hooks">
        {manages && (
          <ChangeButton offer="Register decision hook" variant="primary" onClick={() => ask({ kind: "register" })}>
            Register
          </ChangeButton>
        )}
      </PageHeader>
      <p className="-mt-1.5 text-ink-muted">Each is asked before a change that can turn a flag on, and can refuse it. Turning a flag off is never held back.</p>
      {!manages && <p>Only the project's admins can see decision hooks.</p>}
      {error && <p role="alert">{error.message}</p>}
      {manages && !data && !error && <p>Loading…</p>}
      {data && (
        <div className="rounded-lg border border-line bg-surface">
          {data.hooks.length === 0 ? (
            <p className="px-3 py-4">No decision hooks yet.</p>
          ) : (
            <Table aria-label="Decision hooks" className="min-w-[46rem] [&_tr:last-child>td]:border-b-0">
              <colgroup>
                <col />
                <col width="11%" />
                <col width="17%" />
                <col width="12%" />
              </colgroup>
              <thead>
                <tr>
                  <TableHead scope="col">Service</TableHead>
                  <TableHead scope="col">Timeout</TableHead>
                  <TableHead scope="col">With no answer</TableHead>
                  <TableHead scope="col">Registered</TableHead>
                </tr>
              </thead>
              <tbody>
                {data.hooks.map((hook) => (
                  <Row key={hook.id} hook={hook} project={project} />
                ))}
              </tbody>
            </Table>
          )}
        </div>
      )}
      {asked?.kind === "register" && <SetDecisionHook {...context} onSecret={onSecret} />}
      {asked?.kind === "secret" && <ShownOnce label="Signing secret of the new decision hook" value={asked.secret} onClose={context.onClose} />}
    </>
  );
}
