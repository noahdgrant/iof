/** One plugin action as a form made from its input's schema, with what it answered last. One
 * that changes something is confirmed first, in a dialog; one that changes nothing runs at
 * once. What was typed stays after a refusal. */
import { useId, useMemo, useState } from "react";

import { ChangeButton } from "../components/change-button.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { ChangeDialog, Failure, useMake } from "../components/dialog.tsx";
import { run, type PluginAction } from "./actions.ts";
import { Fields, type Where } from "./fields.tsx";
import { Shown } from "./result.tsx";
import { bodyOf, draftOf, formOf, viewOf, type Draft } from "./schema.ts";

export function ActionForm({ action, flag, where: around }: { action: PluginAction; flag?: string; where: Where }) {
  const { project, session } = around;
  const where = useMemo(() => ({ ...around, plugin: action.plugin }), [around, action.plugin]);
  const fields = useMemo(() => formOf(action.input, flag === undefined ? "project" : "flag"), [action.input, flag]);
  const [draft, setDraft] = useState<Draft>(() => draftOf(fields));
  const [tried, setTried] = useState(false);
  const [confirming, setConfirming] = useState<Record<string, unknown>>();
  const [answer, setAnswer] = useState<{ data: unknown }>();
  const heading = useId();
  const making = useMake<unknown>((data) => setAnswer({ data }));
  const { body, wrong } = bodyOf(fields, draft as Record<string, Draft>, flag);
  const title = flag === undefined ? `Run ${action.name}` : `Run ${action.name} on ${flag}`;

  return (
    <section aria-labelledby={heading} className="rounded-lg border border-line bg-surface px-4 py-3.5">
      <div className="flex flex-wrap items-center gap-2">
        <h3 id={heading} className="font-semibold">
          {action.name}
        </h3>
        {action.changes ? <Badge kind="warn">Changes what it holds</Badge> : <Badge>Reads only</Badge>}
      </div>
      {action.description && <p className="mb-3 text-xs text-ink-muted">{action.description}</p>}
      <form
        noValidate
        onSubmit={(event) => {
          event.preventDefault();
          setTried(true);
          if (wrong.length > 0 || making.busy) return;
          if (action.changes) setConfirming(body);
          else void making.make(() => run(project, session.csrf, action, body));
        }}
      >
        <Fields fields={fields} draft={draft} onChange={setDraft} where={where} />
        {tried && wrong.length > 0 && (
          <ul role="alert" className="mb-2 text-crit">
            {wrong.map((each) => (
              <li key={each}>{each}</li>
            ))}
          </ul>
        )}
        <Failure message={making.failed} />
        <div className="mt-2 flex justify-end">
          <ChangeButton type="submit" offer="Run" of={action.name} variant={action.changes ? "secondary" : "primary"} disabled={making.busy}>
            Run
          </ChangeButton>
        </div>
      </form>
      {answer && (
        <section aria-label={`Result of ${action.name}`} className="mt-3 border-t border-line pt-3">
          <h4 className="mb-1.5 text-xs font-medium text-ink-muted">Result</h4>
          <Shown view={viewOf(action.result, answer.data)} label={`Result of ${action.name}`} />
        </section>
      )}
      {confirming && (
        <ChangeDialog
          title={title}
          project={project}
          onClose={() => setConfirming(undefined)}
          className="w-[min(560px,94%)]"
          label="Run"
          change={() => run(project, session.csrf, action, confirming)}
          onDone={(data) => {
            setAnswer({ data });
            setConfirming(undefined);
          }}
        >
          <p className="mb-2">{action.description || `It runs ${action.name} of the plugin ${action.plugin}.`}</p>
          <p className="mb-1 text-xs text-ink-muted">What it sends</p>
          <div className="mb-1 rounded-md border border-line px-3 py-2">
            <Shown view={viewOf(action.input, confirming)} label="What it sends" />
          </div>
          <p className="text-xs text-ink-muted">The plugin {action.plugin} runs it and may change what it holds.</p>
        </ChangeDialog>
      )}
    </section>
  );
}
