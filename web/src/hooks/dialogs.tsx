/** The changes to a decision hook. A new one's timeout and rule start empty: the server
 * has no default for either (design/decision-hooks.md). */
import { useNavigate } from "@tanstack/react-router";
import { useState } from "react";

import { operator } from "../api/client.ts";
import type { components } from "../api/schema";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { Checked, field, Labelled } from "../components/form.tsx";
import { wholeIn, wrongTime } from "../lib/bytes.ts";
import { cn } from "../lib/cn.ts";
import { count } from "../lib/count.ts";

export type DecisionHook = components["schemas"]["DecisionHook"];
export type Rule = DecisionHook["on_no_answer"];

/** What becomes of a change that a hook gives no answer about. */
export const RULES: Record<Rule, string> = { deny: "Refuse the change", allow: "Allow the change" };

const DOES: Record<Rule, string> = {
  deny: "Nothing can be turned on while the service is down.",
  allow: "While the service is down, changes are made without it.",
};

/** Registers a hook and hands on the secret it is answered, or changes `hook`, which is as it
 * was when the form opened. `last` is that hook as last read. */
export function SetDecisionHook(props: Context & { hook?: DecisionHook; last?: DecisionHook; onSecret: (secret: string) => void }) {
  const { hook, last, project, csrf, onClose, onSecret } = props;
  const [url, setUrl] = useState(hook?.url ?? "");
  const [timeout, setTimeout] = useState(hook ? String(hook.timeout_ms) : "");
  const [rule, setRule] = useState<Rule | "">(hook?.on_no_answer ?? "");
  const waits = wholeIn(timeout);
  const api = operator(project);
  const headers = { "X-IoF-CSRF": csrf };
  return (
    <ChangeDialog
      title={hook ? "Edit the decision hook" : "Register a decision hook"}
      project={project}
      onClose={onClose}
      label={hook ? "Save" : "Register"}
      ready={url.trim() !== "" && waits !== undefined && rule !== ""}
      change={async (): Promise<{ data?: { secret?: string }; error?: unknown; response: Response }> => {
        // `ready` holds the button until both are there.
        const body = { url: url.trim(), timeout_ms: waits!, on_no_answer: rule as Rule };
        if (!hook) return api.POST("/v1/decision-hooks", { headers, body });
        const { error, response } = await api.PUT("/v1/decision-hooks/{id}", { params: { path: { id: hook.id } }, headers, body });
        return { error, response };
      }}
      replaces={last && [last.url, last.timeout_ms, last.on_no_answer]}
      onSecret={hook ? undefined : (made) => onSecret(made.secret!)}
    >
      {hook && <p className="mb-3 text-ink-muted">Its signing secret stays the same.</p>}
      <Labelled label="URL">
        <input
          data-start
          required
          type="url"
          autoComplete="off"
          spellCheck={false}
          placeholder="https://decide.example.net/iof"
          className={cn(field, "font-mono")}
          value={url}
          onChange={(event) => setUrl(event.target.value)}
        />
      </Labelled>
      <Checked label="How long a change waits for its answer, in ms" wrong={wrongTime(timeout)}>
        {(given) => (
          <input
            required
            inputMode="numeric"
            autoComplete="off"
            className={field}
            value={timeout}
            onChange={(event) => setTimeout(event.target.value)}
            {...given}
          />
        )}
      </Checked>
      <Labelled label="With no answer">
        <select required className={field} value={rule} onChange={(event) => setRule(event.target.value as Rule)}>
          <option value="" disabled>
            Choose
          </option>
          {Object.entries(RULES).map(([value, words]) => (
            <option key={value} value={value}>
              {words}
            </option>
          ))}
        </select>
      </Labelled>
      <p className="min-h-5" aria-live="polite">
        {rule && DOES[rule]}
        {rule && waits !== undefined && ` A change waits up to ${count(waits)} ms.`}
      </p>
    </ChangeDialog>
  );
}

export function RemoveDecisionHook({ hook, project, csrf, onClose }: Context & { hook: DecisionHook }) {
  const navigate = useNavigate();
  return (
    <ChangeDialog
      title="Delete the decision hook"
      project={project}
      onClose={onClose}
      label="Delete"
      danger
      change={() => operator(project).DELETE("/v1/decision-hooks/{id}", { params: { path: { id: hook.id } }, headers: { "X-IoF-CSRF": csrf } })}
      // Its page is gone with it, so the list takes its place.
      goTo={() => navigate({ to: "/decision-hooks", search: { project } })}
    >
      <p className="font-mono text-xs break-all">{hook.url}</p>
      <p className="mt-2">It is no longer asked, and can no longer refuse a change. Its secret is deleted.</p>
    </ChangeDialog>
  );
}
