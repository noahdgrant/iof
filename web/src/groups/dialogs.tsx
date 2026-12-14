/** The changes to a group. Setting what it holds takes its name typed in where the page
 * names none: a person may change a group they may not read. */
import { useQuery } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { X } from "lucide-react";
import { useState, type ReactNode } from "react";

import { answered, operator } from "../api/client.ts";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, inline, Labelled } from "../components/form.tsx";
import { Button } from "../components/ui/button.tsx";
import { cn } from "../lib/cn.ts";
import { count, devicesWord } from "../lib/count.ts";
import { conditionOf, conditionsOf, draftOf, FIRMWARE, idsIn, OPS, opsOf, type Draft, type Group, type Op } from "./conditions.ts";

/** Makes a group with no devices, then shows it where the person may read it. */
export function CreateGroup({ reads, project, csrf, onClose }: Context & { reads: boolean }) {
  const [typed, setTyped] = useState("");
  const name = typed.trim();
  const navigate = useNavigate();
  return (
    <ChangeDialog
      title="Create group"
      project={project}
      onClose={onClose}
      label="Create"
      ready={name !== ""}
      change={() => operator(project).POST("/v1/groups", { headers: { "X-IoF-CSRF": csrf }, body: { name } })}
      leave={reads ? () => navigate({ to: "/groups/$name", params: { name }, search: { project } }) : undefined}
    >
      <Labelled label="Name">
        <input data-start required autoComplete="off" className={field} value={typed} onChange={(event) => setTyped(event.target.value)} placeholder="beta-sites" />
      </Labelled>
    </ChangeDialog>
  );
}

/** The group's name: the page's, or one typed in the box to show. */
function useGroupName(group: Group | undefined): { name: string; box: ReactNode } {
  const [typed, setTyped] = useState("");
  if (group) return { name: group.name, box: null };
  return {
    name: typed.trim(),
    box: (
      <Labelled label="Group">
        <input data-start required autoComplete="off" className={field} value={typed} onChange={(event) => setTyped(event.target.value)} />
      </Labelled>
    ),
  };
}

const REACHES = "Flags set for the group change on these devices at their next check-in.";

/** Sets the devices a group lists, starting with those it has. */
export function SetDevices({ group, project, csrf, onClose }: Context & { group?: Group }) {
  const { name, box } = useGroupName(group);
  const [typed, setTyped] = useState(group?.devices.join("\n") ?? "");
  const devices = idsIn(typed);
  const before = new Set(group?.devices);
  const added = devices.filter((id) => !before.has(id)).length;
  const removed = before.size - (devices.length - added);
  const changes = [added > 0 && `adds ${count(added)}`, removed > 0 && `removes ${count(removed)}`].filter(Boolean).join(" and ");
  return (
    <ChangeDialog
      title={group ? `Set the devices of ${group.name}` : "Set a group's devices"}
      project={project}
      onClose={onClose}
      label="Save"
      danger={removed > 0}
      ready={name !== "" && (!group || changes !== "")}
      change={() =>
        operator(project).PUT("/v1/groups/{group}/devices", {
          params: { path: { group: name } },
          headers: { "X-IoF-CSRF": csrf },
          body: { devices },
        })
      }
    >
      <p className="mb-3 text-ink-muted">
        {group ? "A device need not have checked in." : "These replace every device the group lists."} {REACHES}
      </p>
      {box}
      <Labelled label="Device IDs, one a line">
        <textarea data-start rows={10} spellCheck={false} className={cn(field, "block resize-y font-mono")} value={typed} onChange={(event) => setTyped(event.target.value)} />
      </Labelled>
      <p className="min-h-5 font-medium" aria-live="polite">
        {group
          ? changes && `This ${changes}, which leaves ${count(devices.length)} ${devicesWord(devices.length)}.`
          : `${count(devices.length)} ${devicesWord(devices.length)}`}
      </p>
    </ChangeDialog>
  );
}

const BLANK: Draft = { field: "", op: "equals", value: "", max: "" };

/** One condition of the form: the field, the test and what it is against. */
function ConditionRow(props: {
  draft: Draft;
  number: number;
  fields: string[];
  versions: string[];
  onChange: (draft: Draft) => void;
  onRemove: () => void;
}) {
  const { draft, number, fields, versions, onChange, onRemove } = props;
  const list = draft.op === "in" || draft.op === "not_in";
  const part = cn(inline, "min-w-0 flex-1 basis-24");
  return (
    <div role="group" aria-label={`Condition ${number}`} className="mb-2 flex flex-wrap items-center gap-1.5">
      <select
        aria-label="Field"
        className={part}
        value={draft.field}
        onChange={(event) => {
          const named = event.target.value;
          const ops = opsOf(named, versions);
          onChange({ ...draft, field: named, op: ops.includes(draft.op) ? draft.op : ops[0]! });
        }}
      >
        <option value="">Choose a field</option>
        {/* A field removed since the group was defined stays in its row. */}
        {[...new Set([...fields, FIRMWARE, ...(draft.field ? [draft.field] : [])])].map((name) => (
          <option key={name} value={name}>
            {name === FIRMWARE ? "Firmware" : name}
          </option>
        ))}
      </select>
      <select aria-label="Test" className={part} value={draft.op} onChange={(event) => onChange({ ...draft, op: event.target.value as Op })}>
        {opsOf(draft.field, versions).map((op) => (
          <option key={op} value={op}>
            {OPS[op]}
          </option>
        ))}
      </select>
      <input
        aria-label={draft.op === "range" ? "Lowest" : list ? "Values" : "Value"}
        placeholder={draft.op === "range" ? "1.0.0" : list ? "oslo, bergen" : undefined}
        className={part}
        value={draft.value}
        onChange={(event) => onChange({ ...draft, value: event.target.value })}
      />
      {draft.op === "range" && (
        <input
          aria-label="Highest"
          placeholder="2.0.0"
          className={part}
          value={draft.max}
          onChange={(event) => onChange({ ...draft, max: event.target.value })}
        />
      )}
      <button
        type="button"
        aria-label={`Remove condition ${number}`}
        title="Remove"
        onClick={onRemove}
        className="grid size-8 cursor-pointer place-items-center rounded-md text-ink-muted hover:bg-surface-muted hover:text-crit"
      >
        <X aria-hidden="true" className="size-4" />
      </button>
    </div>
  );
}

/** Defines a group by conditions on its devices' fields, starting with those it has. */
export function SetConditions({ group, project, csrf, onClose }: Context & { group?: Group }) {
  const { name, box } = useGroupName(group);
  const [drafts, setDrafts] = useState<Draft[]>(() => {
    const given = group ? conditionsOf(group).map(draftOf) : [];
    return given.length > 0 ? given : [BLANK];
  });
  const [any, setAny] = useState(group?.any ?? false);
  const defined = useQuery({ queryKey: ["fields", project], queryFn: () => answered(operator(project).GET("/v1/fields")) });
  const conditions = drafts.map(conditionOf).filter((condition) => condition !== undefined);
  const whole = conditions.length === drafts.length;
  const clears = drafts.length === 0;
  return (
    <ChangeDialog
      title={group ? `Set the conditions of ${group.name}` : "Set a group's conditions"}
      project={project}
      onClose={onClose}
      className="w-[min(620px,94%)]"
      label="Save"
      danger={clears}
      ready={name !== "" && whole && defined.isSuccess}
      refused={defined.error?.message}
      change={() =>
        operator(project).PUT("/v1/groups/{group}/match", {
          params: { path: { group: name } },
          headers: { "X-IoF-CSRF": csrf },
          body: { conditions, any },
        })
      }
    >
      <p className="mb-3 text-ink-muted">Devices join and leave the group as their fields change. {REACHES}</p>
      {box}
      {drafts.length > 1 && (
        <label className="mb-2 flex items-center gap-2">
          A device meets
          <select aria-label="Combine" className={inline} value={any ? "any" : "all"} onChange={(event) => setAny(event.target.value === "any")}>
            <option value="all">all of these</option>
            <option value="any">any of these</option>
          </select>
        </label>
      )}
      {drafts.map((draft, at) => (
        <ConditionRow
          // Rows hold nothing of their own, so their place tells them apart.
          key={at}
          draft={draft}
          number={at + 1}
          fields={defined.data?.device ?? []}
          versions={defined.data?.versions ?? []}
          onChange={(changed) => setDrafts(drafts.map((each, index) => (index === at ? changed : each)))}
          onRemove={() => setDrafts(drafts.filter((_, index) => index !== at))}
        />
      ))}
      {clears && <p className="mb-2 font-medium">With no condition, the group holds no devices.</p>}
      <Button onClick={() => setDrafts([...drafts, BLANK])}>Add condition</Button>
    </ChangeDialog>
  );
}
