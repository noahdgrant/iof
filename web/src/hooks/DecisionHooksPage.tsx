/** The project's decision hooks: each service asked before a change that can turn a flag
 * on, how long the change waits for it, and what its silence does. */
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { answered, operator } from "../api/client.ts";
import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { RowMenu } from "../components/row-menu.tsx";
import { ShownOnce } from "../components/secret.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { count } from "../lib/count.ts";
import { admin, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { RemoveDecisionHook, RULES, SetDecisionHook, type DecisionHook } from "./dialogs.tsx";

type Ask = { kind: "register" } | { kind: "edit" | "remove"; hook: DecisionHook } | { kind: "secret"; secret: string };

function Row({ hook, ask }: { hook: DecisionHook; ask: (ask: Ask) => void }) {
  return (
    <tr className="hover:bg-surface-hover">
      <TableCell>
        <span className="block truncate font-semibold" title={hook.url}>
          {hook.url}
        </span>
        <span className="block text-xs text-ink-muted">ID {hook.id}</span>
      </TableCell>
      <TableCell className="tabular-nums">{count(hook.timeout_ms)} ms</TableCell>
      <TableCell>{RULES[hook.on_no_answer]}</TableCell>
      <TableCell>
        <Ago at={hook.created_at} />
      </TableCell>
      <TableCell>
        <RowMenu
          of={hook.url}
          changes={[
            { label: "Edit", onSelect: () => ask({ kind: "edit", hook }) },
            { label: "Remove", danger: true, onSelect: () => ask({ kind: "remove", hook }) },
          ]}
        />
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
  const { data, error } = useQuery({
    queryKey: ["decision-hooks", project],
    enabled: manages,
    queryFn: () => answered(operator(project).GET("/v1/decision-hooks")),
  });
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
      <p className="-mt-1.5 text-ink-muted">
        Each is asked before a change that can turn a flag on, and can refuse it. Turning a flag off is never held back.
      </p>
      {!manages && <p>Only the project's admins, not limited to groups, can see decision hooks.</p>}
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
                <col width="52px" />
              </colgroup>
              <thead>
                <tr>
                  <TableHead scope="col">Service</TableHead>
                  <TableHead scope="col">Timeout</TableHead>
                  <TableHead scope="col">With no answer</TableHead>
                  <TableHead scope="col">Registered</TableHead>
                  <TableHead scope="col">
                    <span className="sr-only">Changes</span>
                  </TableHead>
                </tr>
              </thead>
              <tbody>
                {data.hooks.map((hook) => (
                  <Row key={hook.id} hook={hook} ask={ask} />
                ))}
              </tbody>
            </Table>
          )}
        </div>
      )}
      {asked?.kind === "register" && <SetDecisionHook {...context} onSecret={onSecret} />}
      {asked?.kind === "edit" && <SetDecisionHook {...context} hook={asked.hook} last={data?.hooks.find(({ id }) => id === asked.hook.id)} onSecret={onSecret} />}
      {asked?.kind === "remove" && <RemoveDecisionHook {...context} hook={asked.hook} />}
      {asked?.kind === "secret" && <ShownOnce label="Signing secret of the new decision hook" value={asked.secret} onClose={context.onClose} />}
    </>
  );
}
