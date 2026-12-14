/** The changes to a webhook. */
import { useNavigate } from "@tanstack/react-router";
import { useState, type ReactNode } from "react";

import { operator } from "../api/client.ts";
import { EventBoxes } from "../components/events.tsx";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { cn } from "../lib/cn.ts";
import type { EventType } from "../lib/events.ts";
import type { Webhook } from "./describe.ts";

const WIDE = "w-[min(620px,94%)]";

/** Where a webhook sends and what it gets: a new one's, or an existing one's as it is. */
function useEndpoint(webhook?: Webhook) {
  const [typed, setTyped] = useState(webhook?.url ?? "");
  const [events, setEvents] = useState<EventType[]>(webhook?.events ?? []);
  const url = typed.trim();
  const fields: ReactNode = (
    <>
      <Labelled label="URL">
        <input
          data-start
          required
          type="url"
          autoComplete="off"
          spellCheck={false}
          placeholder="https://hooks.example.net/iof"
          className={cn(field, "font-mono")}
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
        />
      </Labelled>
      <EventBoxes legend="Events it gets" chosen={events} onChange={setEvents} />
    </>
  );
  return { body: { url, events }, ready: url !== "" && events.length > 0, fields };
}

/** Registers a webhook, and hands on the secret it is answered. */
export function RegisterWebhook({ project, csrf, onClose, onSecret }: Context & { onSecret: (secret: string) => void }) {
  const { body, ready, fields } = useEndpoint();
  return (
    <ChangeDialog
      title="Register a webhook"
      project={project}
      onClose={onClose}
      className={WIDE}
      label="Register"
      ready={ready}
      change={() => operator(project).POST("/v1/webhooks", { headers: { "X-IoF-CSRF": csrf }, body })}
      onSecret={({ secret }) => onSecret(secret)}
    >
      {fields}
    </ChangeDialog>
  );
}

export function EditWebhook({ webhook, project, csrf, onClose }: Context & { webhook: Webhook }) {
  const { body, ready, fields } = useEndpoint(webhook);
  return (
    <ChangeDialog
      title="Edit the webhook"
      project={project}
      onClose={onClose}
      className={WIDE}
      label="Save"
      ready={ready}
      replaces={[webhook.url, webhook.events]}
      change={() =>
        operator(project).PUT("/v1/webhooks/{id}", { params: { path: { id: webhook.id } }, headers: { "X-IoF-CSRF": csrf }, body })
      }
    >
      <p className="mb-3 text-ink-muted">Its signing secret stays the same.</p>
      {fields}
    </ChangeDialog>
  );
}

export function RemoveWebhook({ webhook, project, csrf, onClose }: Context & { webhook: Webhook }) {
  const navigate = useNavigate();
  return (
    <ChangeDialog
      title="Remove the webhook"
      project={project}
      onClose={onClose}
      label="Remove"
      danger
      change={() =>
        operator(project).DELETE("/v1/webhooks/{id}", { params: { path: { id: webhook.id } }, headers: { "X-IoF-CSRF": csrf } })
      }
      // Its page is gone with it, so the list takes its place.
      goTo={() => navigate({ to: "/webhooks", search: { project } })}
    >
      <p className="font-mono text-xs break-all">{webhook.url}</p>
      <p className="mt-2">It gets nothing more, deliveries still waiting included. Its secret and its deliveries are deleted.</p>
    </ChangeDialog>
  );
}
