/** Setting a flag's limits, starting with those it has. */
import { useState } from "react";

import { operator } from "../api/client.ts";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { Button } from "../components/ui/button.tsx";
import { cn } from "../lib/cn.ts";
import { useSettled } from "../lib/settled.ts";
import type { Flag } from "./describe.ts";
import { ReachLine, useReach } from "./dialogs.tsx";
import { Editing, type Held } from "./editing.tsx";
import { FirmwareRow } from "./limits-fields.tsx";
import { BLANK, draftOf, limited, limitsOf, sameLimits, type Draft, type Limits } from "./limits.ts";
import { does } from "./reach.ts";

export function SetLimits(props: Context & { name: string }) {
  const title = `Edit the limits of ${props.name}`;
  return (
    <Editing {...props} title={title} values={limitsIn}>
      {(before, held) => <LimitsForm {...props} title={title} before={before} held={held} />}
    </Editing>
  );
}

const limitsIn = (flag: Flag) => flag.limits;

function LimitsForm(props: Context & { name: string; title: string; before: Limits; held: Held<Limits> }) {
  const { name, title, before, held, project, csrf, onClose } = props;
  const [drafts, setDrafts] = useState<Draft[]>(() => (before.firmware ?? []).map(draftOf));
  const [hardware, setHardware] = useState((before.hardware ?? []).join("\n"));
  const limits = limitsOf(drafts, hardware);
  const changes = limits !== undefined && !sameLimits(limits, before);
  const typed = JSON.stringify(limits);
  const settled = useSettled(typed);
  const asked = changes && typed === settled;
  const reach = useReach(name, asked ? { change: "limits", ...(JSON.parse(settled) as Limits) } : undefined, props);
  const clears = limits !== undefined && !limited(limits);
  return (
    <ChangeDialog
      title={title}
      project={project}
      onClose={onClose}
      className="w-[min(540px,94%)]"
      label="Save"
      danger={!clears}
      ready={asked && reach.isSuccess}
      refused={asked ? reach.error?.message : undefined}
      {...held}
      change={() =>
        operator(project).PUT("/v1/flags/{name}/limits", {
          params: { path: { name } },
          headers: { "X-IoF-CSRF": csrf },
          body: limits!,
        })
      }
    >
      <p className="mb-3 text-ink-muted">
        {clears
          ? "With no limits, the flag works on every firmware version and hardware revision."
          : "The flag is off on every device these leave out, whatever its settings say."}
      </p>
      <p className="mb-1 text-xs text-ink-muted">Firmware it works on</p>
      {drafts.map((draft, at) => (
        <FirmwareRow
          // Rows hold nothing of their own, so their place tells them apart.
          key={at}
          draft={draft}
          number={at + 1}
          onChange={(changed) => setDrafts(drafts.map((each, index) => (index === at ? changed : each)))}
          onRemove={() => setDrafts(drafts.filter((_, index) => index !== at))}
        />
      ))}
      <Button className="mb-3" onClick={() => setDrafts([...drafts, BLANK])}>
        Add firmware
      </Button>
      <Labelled label="Hardware revisions it works on, one a line">
        <textarea
          rows={3}
          spellCheck={false}
          className={cn(field, "block resize-y font-mono")}
          value={hardware}
          onChange={(event) => setHardware(event.target.value)}
        />
      </Labelled>
      <ReachLine>{asked && reach.data && does(reach.data)}</ReachLine>
    </ChangeDialog>
  );
}
