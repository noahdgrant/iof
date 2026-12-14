/** The project's webhooks: where each sends, and the events it gets. */
import { Link } from "@tanstack/react-router";
import { useState } from "react";

import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { PageHeader } from "../components/page-heading.tsx";
import { ShownOnce } from "../components/secret.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { admin, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { chosen, type Webhook } from "./describe.ts";
import { RegisterWebhook } from "./dialogs.tsx";
import { useWebhooks } from "./reads.ts";

export const WebhooksOff = () => (
  <p className="rounded-lg border border-warn bg-warn-soft px-4 py-2.5 text-warn">
    Webhooks are off on this server, so nothing is sent: its configuration has no <code>[webhooks]</code> table.
  </p>
);

function Row({ webhook, project }: { webhook: Webhook; project: string | undefined }) {
  const events = chosen(webhook.events);
  return (
    <tr className="hover:bg-surface-hover">
      <TableCell>
        <Link
          to="/webhooks/$id"
          params={{ id: String(webhook.id) }}
          search={{ project }}
          title={webhook.url}
          className="block truncate font-semibold text-primary no-underline hover:underline"
        >
          {webhook.url}
        </Link>
      </TableCell>
      <TableCell className="truncate font-mono text-xs text-ink-muted" title={events}>
        {events}
      </TableCell>
      <TableCell>
        <Ago at={webhook.created_at} />
      </TableCell>
    </tr>
  );
}

export function WebhooksPage() {
  const project = useProject();
  const { data: session } = useSession(project);
  const manages = admin(session);
  const { data, error } = useWebhooks(project, manages);
  const [registering, setRegistering] = useState(false);
  // Held here alone, so that leaving the page loses it.
  const [secret, setSecret] = useState<string>();
  if (!session) return <PageHeader title="Webhooks" />;
  const close = () => setRegistering(false);
  return (
    <>
      <PageHeader title="Webhooks">
        {manages && session.webhooks && (
          <ChangeButton offer="Register webhook" variant="primary" onClick={() => setRegistering(true)}>
            Register
          </ChangeButton>
        )}
      </PageHeader>
      {!manages && <p>Only the project's admins, not limited to groups, can see webhooks.</p>}
      {!session.webhooks && <WebhooksOff />}
      {error && <p role="alert">{error.message}</p>}
      {manages && !data && !error && <p>Loading…</p>}
      {data && (
        <div className="rounded-lg border border-line bg-surface">
          {data.webhooks.length === 0 ? (
            <p className="px-3 py-4">No webhooks yet.</p>
          ) : (
            <Table aria-label="Webhooks" className="min-w-[40rem] [&_tr:last-child>td]:border-b-0">
              <colgroup>
                <col />
                <col width="45%" />
                <col width="12%" />
              </colgroup>
              <thead>
                <tr>
                  <TableHead scope="col">Webhook</TableHead>
                  <TableHead scope="col">Events</TableHead>
                  <TableHead scope="col">Registered</TableHead>
                </tr>
              </thead>
              <tbody>
                {data.webhooks.map((webhook) => (
                  <Row key={webhook.id} webhook={webhook} project={project} />
                ))}
              </tbody>
            </Table>
          )}
        </div>
      )}
      {registering && (
        <RegisterWebhook
          project={project}
          csrf={session.csrf}
          onClose={close}
          onSecret={(given) => {
            setSecret(given);
            close();
          }}
        />
      )}
      {secret !== undefined && <ShownOnce label="Signing secret of the new webhook" value={secret} onClose={() => setSecret(undefined)} />}
    </>
  );
}
