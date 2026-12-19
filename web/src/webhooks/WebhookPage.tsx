/** One webhook: where it sends, the events it gets, and its latest deliveries. */
import { useParams } from "@tanstack/react-router";
import { useState } from "react";

import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { Fact, Facts } from "../components/facts.tsx";
import { Breadcrumb, PageHeading, SectionHeading } from "../components/page-heading.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { Table, TableCell, TableHead } from "../components/ui/table.tsx";
import { admin, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { host, outcome, type Delivery } from "./describe.ts";
import { EditWebhook, RemoveWebhook } from "./dialogs.tsx";
import { useDeliveries, useWebhooks } from "./reads.ts";
import { WebhooksOff } from "./WebhooksPage.tsx";

function Row({ delivery }: { delivery: Delivery }) {
  const { kind, words, detail } = outcome(delivery);
  return (
    <tr className="hover:bg-surface-hover">
      <TableCell className="font-mono text-xs">
        <span className="block truncate text-[13.5px]" title={delivery.type}>
          {delivery.type}
        </span>
        <span className="block truncate text-ink-muted" title={delivery.event_id}>
          {delivery.event_id}
        </span>
      </TableCell>
      <TableCell>
        <span className="flex items-baseline gap-2">
          <Badge kind={kind}>{words}</Badge>
          {detail && <span className="min-w-0 text-xs break-words text-ink-muted">{detail}</span>}
        </span>
      </TableCell>
      <TableCell className="tabular-nums">{delivery.attempts}</TableCell>
      <TableCell>
        <Ago at={delivery.created_at} />
      </TableCell>
      <TableCell>{delivery.last_attempt_at === null ? <span className="text-ink-muted">—</span> : <Ago at={delivery.last_attempt_at} />}</TableCell>
    </tr>
  );
}

function Deliveries({ project, id }: { project: string | undefined; id: number }) {
  const { data, error } = useDeliveries(project, id, true);
  if (!data) return error ? <p role="alert">{error.message}</p> : <p>Loading…</p>;
  return (
    <>
      {error && <p role="alert">{error.message}</p>}
      <div className="rounded-lg border border-line bg-surface">
        {data.deliveries.length === 0 ? (
          <p className="px-3 py-4">Nothing has been sent yet.</p>
        ) : (
          <Table aria-label="Deliveries" className="min-w-[46rem] [&_tr:last-child>td]:border-b-0">
            <colgroup>
              <col width="26%" />
              <col />
              <col width="88px" />
              <col width="12%" />
              <col width="12%" />
            </colgroup>
            <thead>
              <tr>
                <TableHead scope="col">Event</TableHead>
                <TableHead scope="col">Delivery</TableHead>
                <TableHead scope="col">Attempts</TableHead>
                <TableHead scope="col">Happened</TableHead>
                <TableHead scope="col">Last attempt</TableHead>
              </tr>
            </thead>
            <tbody>
              {data.deliveries.map((delivery) => (
                <Row key={delivery.event_id} delivery={delivery} />
              ))}
            </tbody>
          </Table>
        )}
      </div>
    </>
  );
}

export function WebhookPage() {
  const project = useProject();
  const { id = "" } = useParams({ strict: false });
  const { data: session } = useSession(project);
  const manages = admin(session);
  const { data, error } = useWebhooks(project, manages);
  const [asked, setAsked] = useState<"edit" | "remove">();
  const webhook = data?.webhooks.find((each) => String(each.id) === id);

  const crumbs = <Breadcrumb to="/webhooks" list="Webhooks" name={id} project={project} />;
  if (!session || !webhook) {
    const failed = error?.message ?? (data ? `This project has no webhook ${id}.` : undefined);
    return (
      <>
        {crumbs}
        <PageHeading title={`Webhook ${id}`} />
        {failed ? (
          <p role="alert">{failed}</p>
        ) : (
          <p>{session && !manages ? "Only the project's admins, not limited to groups, can see webhooks." : "Loading…"}</p>
        )}
      </>
    );
  }
  const context = { project, csrf: session.csrf, webhook, onClose: () => setAsked(undefined) };
  return (
    <>
      {crumbs}
      <header className="-mt-1 flex flex-wrap items-center gap-2.5">
        <PageHeading title={host(webhook.url)} />
        <span className="mr-auto" />
        {session.webhooks && <ChangeButton offer="Edit" onClick={() => setAsked("edit")}>Edit</ChangeButton>}
        <ChangeButton offer="Delete" variant="warning" onClick={() => setAsked("remove")}>
          Delete
        </ChangeButton>
      </header>
      {/* What was last read stays, and so does a change under way, when reading it again fails. */}
      {error && <p role="alert">{error.message}</p>}
      {!session.webhooks && <WebhooksOff />}
      <Facts label="Webhook">
        <Fact name="URL" className="col-span-full">
          <span className="font-mono text-xs break-all">{webhook.url}</span>
        </Fact>
        <Fact name="Events" className="col-span-full">
          <span className="mt-0.5 flex flex-wrap gap-1.5">
            {webhook.events.map((event) => (
              <Badge key={event} className="font-mono text-ink">
                {event}
              </Badge>
            ))}
          </span>
        </Fact>
        <Fact name="Registered">
          <Ago at={webhook.created_at} className="text-[length:inherit] text-ink" />
        </Fact>
      </Facts>
      <SectionHeading>Latest deliveries</SectionHeading>
      <Deliveries project={project} id={webhook.id} />
      {asked === "edit" && <EditWebhook {...context} />}
      {asked === "remove" && <RemoveWebhook {...context} />}
    </>
  );
}
