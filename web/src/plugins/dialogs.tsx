/** The changes to a plugin but its grant (grant.tsx), each made on its own. */
import { useNavigate } from "@tanstack/react-router";
import { useState } from "react";

import { operator } from "../api/client.ts";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { bytes } from "../lib/bytes.ts";
import { cn } from "../lib/cn.ts";
import { acts, bars, blank, settingsOf, supplies, type Grant, type Plugin, unproven } from "./describe.ts";
import { LimitBoxes, limitsOf } from "./limits.tsx";
import { usePublishers } from "./reads.ts";

type Props = Context & { plugin: Plugin };

const at = (plugin: Plugin, csrf: string) => ({ params: { path: { name: plugin.name } }, headers: { "X-IoF-CSRF": csrf } });

const setEnabled = (plugin: Plugin, csrf: string, enabled: boolean) => () =>
  operator(undefined).PUT("/v1/plugins/{name}/enabled", { ...at(plugin, csrf), body: { enabled } });

/** Turns a plugin on, or one that failed on again. */
export function TurnOn({ plugin, csrf, onClose }: Props) {
  const grant = plugin.grant as Grant;
  const asked = bars(grant);
  const source = supplies(grant);
  const as = acts(grant);
  const unsure = unproven(plugin.signed_by);
  const again = plugin.state === "failed";
  return (
    <ChangeDialog
      title={`${again ? "Run" : "Turn on"} ${plugin.name}${again ? " again" : ""}`}
      project={undefined}
      onClose={onClose}
      label={again ? "Run again" : "Turn on"}
      change={setEnabled(plugin, csrf, true)}
    >
      <p>
        {grant.projects.length === 0
          ? "It runs, but it is granted no project, so it hears and changes nothing."
          : `It runs in ${grant.projects.join(", ")}, ${as ? `as a ${as.toLowerCase()}` : "with no level"}.`}
      </p>
      {grant.hosts.length > 0 && <p className="mt-2 break-words">It may call {grant.hosts.join(", ")}.</p>}
      {asked && <p className="mt-2 font-medium">{asked}.</p>}
      {source && <p className="mt-2 font-medium">{source}.</p>}
      {unsure && <p className="mt-2 font-medium">{unsure}</p>}
    </ChangeDialog>
  );
}

export function TurnOff({ plugin, csrf, onClose }: Props) {
  const hook = (plugin.grant as Grant).decision_hook;
  return (
    <ChangeDialog title={`Turn off ${plugin.name}`} project={undefined} onClose={onClose} label="Turn off" danger change={setEnabled(plugin, csrf, false)}>
      <p>It stops, and the events and timers that wait for it are dropped. Its storage, grant and settings stay.</p>
      {hook && <p className="mt-2 font-medium">It can no longer refuse a change.</p>}
    </ChangeDialog>
  );
}

export function RemovePlugin({ plugin, project, csrf, onClose }: Props) {
  const navigate = useNavigate();
  const hook = plugin.enabled && (plugin.grant as Grant).decision_hook;
  return (
    <ChangeDialog
      title={`Delete ${plugin.name}`}
      project={undefined}
      onClose={onClose}
      label="Delete"
      danger
      change={() => operator(undefined).DELETE("/v1/plugins/{name}", at(plugin, csrf))}
      // Its page is gone with it, so the list takes its place.
      goTo={() => navigate({ to: "/plugins", search: { project } })}
    >
      <p>Its storage, grant and settings are deleted with it. This can't be undone.</p>
      {hook && <p className="mt-2 font-medium">It can no longer refuse a change.</p>}
    </ChangeDialog>
  );
}

/** Takes the newest release of the plugin's repository. A publisher who changed its key is
 * followed only when the person names the new one. */
export function UpdatePlugin({ plugin, csrf, onClose }: Props) {
  const publishers = usePublishers(true);
  const [publisher, setPublisher] = useState("");
  const others = publishers.data?.filter(({ fingerprint }) => fingerprint !== plugin.signed_by?.fingerprint) ?? [];
  return (
    <ChangeDialog
      title={`Upgrade ${plugin.name}`}
      project={undefined}
      onClose={onClose}
      label="Upgrade"
      change={() => operator(undefined).POST("/v1/plugins/{name}/upgrade", { ...at(plugin, csrf), body: publisher ? { publisher } : {} })}
    >
      <p>
        Takes the newest release after version {plugin.version} of{" "}
        <span className="font-mono text-xs break-all">{plugin.source?.replace(/^github:|@.*$/g, "")}</span>. Its grant, storage and settings stay.
        {plugin.enabled && " It starts again."}
      </p>
      <p className="mt-2">
        The release must be signed by {plugin.signed_by?.publisher}, the publisher of this version{others.length > 0 && ", unless you choose another"}.
      </p>
      {others.length > 0 && (
        <Labelled label="Signed by" className="mt-3">
          <select className={field} value={publisher} onChange={(event) => setPublisher(event.target.value)}>
            <option value="">{plugin.signed_by?.publisher}, with the key that signed this version</option>
            {others.map(({ name, fingerprint }) => (
              <option key={fingerprint} value={fingerprint}>
                {name}, with another key ({fingerprint.slice(0, 12)})
              </option>
            ))}
          </select>
        </Labelled>
      )}
    </ChangeDialog>
  );
}

export function LimitPlugin({ plugin, csrf, onClose }: Props) {
  const { given, declared } = plugin;
  const [draft, setDraft] = useState({
    memory: given.memory_bytes === null ? "" : bytes(given.memory_bytes),
    time: given.call_timeout_ms === null ? "" : String(given.call_timeout_ms),
  });
  const limits = limitsOf(draft);
  return (
    <ChangeDialog
      title={`Limit ${plugin.name}`}
      project={undefined}
      onClose={onClose}
      label="Save"
      ready={limits !== undefined}
      replaces={given}
      change={() => operator(undefined).PUT("/v1/plugins/{name}/limits", { ...at(plugin, csrf), body: limits! })}
    >
      <p className="mb-3 text-ink-muted">
        A call that passes either one stops the plugin. Empty is what the plugin asks for.{plugin.enabled && " Saving starts it again."}
      </p>
      <LimitBoxes draft={draft} declared={declared} onChange={setDraft} />
    </ChangeDialog>
  );
}

export function SetPlugin({ plugin, csrf, onClose }: Props) {
  const [typed, setTyped] = useState(() => blank(plugin));
  return (
    <ChangeDialog
      title={`Set up ${plugin.name}`}
      project={undefined}
      onClose={onClose}
      className="w-[min(540px,94%)]"
      label="Save"
      replaces={plugin.settings}
      change={() => operator(undefined).PUT("/v1/plugins/{name}/settings", { ...at(plugin, csrf), body: { settings: settingsOf(typed) } })}
    >
      {plugin.enabled && <p className="mb-3 text-ink-muted">Saving starts it again.</p>}
      {plugin.settings_schema.map(({ name, description, kind }, index) => {
        const given = {
          "data-start": index === 0 || undefined,
          value: typed[name],
          onChange: (event: { target: { value: string } }) => setTyped({ ...typed, [name]: event.target.value }),
        };
        return (
          <Labelled
            key={name}
            label={
              <>
                <b className="font-semibold text-ink">{name}</b> {description}
              </>
            }
          >
            {kind === "boolean" ? (
              <select className={field} {...given}>
                <option value="">Not set</option>
                <option value="true">true</option>
                <option value="false">false</option>
              </select>
            ) : kind === "number" ? (
              <input inputMode="decimal" autoComplete="off" placeholder="Not set" className={field} {...given} />
            ) : (
              <textarea rows={2} spellCheck={false} placeholder="Not set" className={cn(field, "block resize-y")} {...given} />
            )}
          </Labelled>
        );
      })}
    </ChangeDialog>
  );
}
