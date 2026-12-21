/** The changes to a group. A change to what it holds takes its name typed in where the page
 * names none: a person may change a group they may not read. */
import { useQuery } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { FileText, X } from "lucide-react";
import { useState, type ReactNode } from "react";

import { answered, operator } from "../api/client.ts";
import { ChangeDialog, Failure, PREVIEW, type Context } from "../components/dialog.tsx";
import { FileDrop } from "../components/file-drop.tsx";
import { field, inline, Labelled } from "../components/form.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { Button } from "../components/ui/button.tsx";
import { cn } from "../lib/cn.ts";
import { count, devicesWord } from "../lib/count.ts";
import { choicesOn } from "../fields/fields.ts";
import { useFields } from "../lib/reads.ts";
import { conditionOf, conditionsOf, draftOf, FIRMWARE, listable, listed, OPS, opsOf, picks, valuesOf, type Draft, type Group, type Op } from "./conditions.ts";
import { headingIn, idsOf, sheetOf, sorted, type Sheet } from "./ids.ts";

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
      goTo={reads ? () => navigate({ to: "/groups/$name", params: { name }, search: { project } }) : undefined}
    >
      <Labelled label="Name">
        <input
          data-start
          required
          autoComplete="off"
          className={field}
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
          placeholder="beta-sites"
        />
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

/** The text files and tables a list of IDs is read from. */
const LISTS = ".txt,.csv,.tsv,text/plain,text/csv,text/tab-separated-values";

/** Device IDs typed one a line, or read from a file with the column of a table picked. */
function IdsInput(props: {
  typed: string;
  onType: (typed: string) => void;
  sheet: Sheet | undefined;
  onSheet: (sheet: Sheet | undefined) => void;
  files: boolean;
}) {
  const { typed, onType, sheet, onSheet, files } = props;
  const [failed, setFailed] = useState<string>();
  const read = async (file: File) => {
    setFailed(undefined);
    try {
      onSheet(sheetOf(file.name, file.type, await file.text()));
    } catch {
      setFailed(`${file.name} could not be read.`);
    }
  };
  return (
    <>
      <Labelled label="Device IDs, one a line">
        <textarea
          data-start
          rows={6}
          spellCheck={false}
          className={cn(field, "block resize-y font-mono")}
          value={typed}
          onChange={(event) => onType(event.target.value)}
        />
      </Labelled>
      {files && !sheet && (
        <FileDrop small accept={LISTS} onPick={(file) => void read(file)}>
          : text with one ID a line, or CSV
        </FileDrop>
      )}
      {sheet && (
        <div role="group" aria-label="File" className="rounded-md border border-line px-3 py-2">
          <p className="flex items-center gap-2">
            <FileText aria-hidden="true" className="size-4 shrink-0 text-ink-muted" />
            <span className="mr-auto truncate font-medium" title={sheet.file}>
              {sheet.file}
            </span>
            <Button onClick={() => onSheet(undefined)}>Remove</Button>
          </p>
          <div className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-2">
            {sheet.columns > 1 && (
              <label className="flex items-center gap-2">
                IDs in
                <select
                  aria-label="Column"
                  className={inline}
                  value={sheet.column}
                  // Whether its first row is a heading is the new column's to say.
                  onChange={(event) => {
                    const column = Number(event.target.value);
                    onSheet({ ...sheet, column, heading: headingIn(sheet.rows, column) });
                  }}
                >
                  {sheet.names.map((name, at) => (
                    <option key={at} value={at}>
                      {sheet.heading && name ? name : `Column ${at + 1}${name ? ` (${name})` : ""}`}
                    </option>
                  ))}
                </select>
              </label>
            )}
            <label className="flex items-center gap-2">
              <input
                type="checkbox"
                className="accent-primary"
                checked={sheet.heading}
                onChange={(event) => onSheet({ ...sheet, heading: event.target.checked })}
              />
              {sheet.columns > 1 ? "The first row names the columns" : "The first line is a heading"}
              {sheet.names[sheet.column] && <span className="font-mono text-xs text-ink-muted">{sheet.names[sheet.column]}</span>}
            </label>
          </div>
        </div>
      )}
      <Failure message={failed} />
    </>
  );
}

/** What was read, and what of it the group has already. */
function ReadWords({ ids, refused, spaced, members }: { ids: string[]; refused: string[]; spaced: string[]; members?: string[] }) {
  const parts = members ? [`${count(members.length)} already in the group`] : [];
  if (refused.length > 0) parts.push(`${count(refused.length)} refused`);
  const read = `${count(ids.length + refused.length)} ${ids.length + refused.length === 1 ? "ID" : "IDs"}`;
  return (
    <div aria-live="polite" className="mt-3 min-h-5">
      {ids.length + refused.length > 0 && (
        <p>
          Read {read}
          {parts.length > 0 && `: ${parts.join(", ")}`}.
        </p>
      )}
      {refused.length > 0 && (
        <p className="mt-1 break-words text-warn">
          A device ID has no control character, so these are refused: {refused.map((id) => JSON.stringify(id)).join(", ")}
        </p>
      )}
      {spaced.length > 0 && (
        <p className="mt-1 break-words text-warn">
          {spaced.length === 1 ? "This ID has a space" : "These IDs have a space"}, as a line of a table read whole would. Check{" "}
          {spaced.length === 1 ? "it" : "them"} before adding: {spaced.map((id) => JSON.stringify(id)).join(", ")}
        </p>
      )}
    </div>
  );
}

/** Adds devices to the group's list. A device need not have checked in. */
export function AddDevices({ group, project, csrf, onClose }: Context & { group?: Group }) {
  const { name, box } = useGroupName(group);
  const [typed, setTyped] = useState("");
  const [sheet, setSheet] = useState<Sheet>();
  const { ids, refused, spaced } = idsOf(typed, sheet);
  const { fresh, members } = sorted(ids, group?.devices ?? []);
  return (
    <ChangeDialog
      title={group ? `Add devices to the ${group.name} group` : "Add devices to a group"}
      project={project}
      onClose={onClose}
      className="w-[min(560px,94%)]"
      label="Add"
      ready={name !== "" && fresh.length > 0}
      change={() =>
        operator(project).PATCH("/v1/groups/{group}/devices", {
          params: { path: { group: name } },
          headers: { "X-IoF-CSRF": csrf },
          body: { add: fresh },
        })
      }
    >
      {box}
      <IdsInput typed={typed} onType={setTyped} sheet={sheet} onSheet={setSheet} files />
      <ReadWords ids={ids} refused={refused} spaced={spaced} members={group ? members : undefined} />
      {fresh.length > 0 && (
        <p className="mt-1 font-medium">
          {group ? `This adds ${count(fresh.length)} ${devicesWord(fresh.length)}. ` : ""}
          {REACHES}
        </p>
      )}
    </ChangeDialog>
  );
}

/** The most devices a removal names one by one. */
const NAMED = 200;

/** Removes the devices `chosen` from the group's list, naming them; or those typed in, for a
 * person who may change the group but not read it. */
export function RemoveDevices({ group, chosen, project, csrf, onClose, onDone }: Context & { group?: Group; chosen?: string[]; onDone?: () => void }) {
  const { name, box } = useGroupName(group);
  const [typed, setTyped] = useState("");
  const { ids, refused, spaced } = idsOf(typed);
  const devices = chosen ?? ids;
  // Read once, as the dialog opens: the flags whose setting for the group the devices lose.
  const flags = useQuery({
    queryKey: [PREVIEW, "group-flags", project, group?.name],
    enabled: group !== undefined,
    queryFn: async () => (await answered(operator(project).GET("/v1/flags", { params: { query: { group: group?.name } } }))).flags,
    refetchInterval: false,
    refetchOnWindowFocus: false,
  });
  const lost = (flags.data ?? []).map(({ name: flag, settings }) => `${flag} ${settings.groups[group?.name ?? ""] ?? ""}`.trim());
  const one = devices.length === 1 ? devices[0] : undefined;
  return (
    <ChangeDialog
      title={group ? `Remove ${one ?? `${count(devices.length)} devices`} from ${group.name}` : "Remove devices from a group"}
      project={project}
      onClose={onClose}
      onDone={onDone}
      className="w-[min(520px,94%)]"
      label="Remove"
      danger
      ready={name !== "" && devices.length > 0}
      change={() =>
        operator(project).PATCH("/v1/groups/{group}/devices", {
          params: { path: { group: name } },
          headers: { "X-IoF-CSRF": csrf },
          body: { remove: devices },
        })
      }
    >
      {box}
      {chosen ? (
        <ul aria-label="Devices to remove" className="mb-3 max-h-40 overflow-y-auto rounded-md border border-line px-3 py-1.5 font-mono text-xs">
          {/* A fleet's worth would be slow to draw, and too many to read. */}
          {chosen.slice(0, NAMED).map((id) => (
            <li key={id} className="truncate py-0.5" title={id}>
              {id}
            </li>
          ))}
          {chosen.length > NAMED && <li className="py-0.5 font-sans text-ink-muted">and {count(chosen.length - NAMED)} more</li>}
        </ul>
      ) : (
        <>
          <IdsInput typed={typed} onType={setTyped} sheet={undefined} onSheet={() => undefined} files={false} />
          <ReadWords ids={ids} refused={refused} spaced={spaced} />
        </>
      )}
      {devices.length > 0 && (
        <div aria-live="polite" className="mt-1">
          {group && flags.isSuccess && lost.length === 0 && (
            <p>
              No flag has a setting for {group.name}, so leaving it changes no flag on {one ? "it" : "them"}.
            </p>
          )}
          {group && lost.length > 0 && (
            <>
              <p>
                {one ? "It loses" : "They lose"} the group&apos;s {lost.length === 1 ? "setting" : "settings"} at {one ? "its" : "their"} next check-in:
              </p>
              <ul aria-label="Settings lost" className="my-1 flex flex-wrap gap-1.5">
                {lost.map((setting) => (
                  <li key={setting}>
                    <Badge className="px-2 py-0.5 font-mono text-ink">{setting}</Badge>
                  </li>
                ))}
              </ul>
            </>
          )}
          {(!group || lost.length > 0 || flags.isError) && (
            <p>
              {one ? "Its" : "Their"} other groups, {one ? "its" : "their"} own settings and the setting for all devices then decide{" "}
              {group ? "those flags" : "each flag the group set"}.
            </p>
          )}
          <Failure message={flags.error?.message} />
        </div>
      )}
    </ChangeDialog>
  );
}

const BLANK: Draft = { field: "", op: "equals", value: "", max: "" };

/** What a condition is against, where its field lists the values it may take: one of them, or
 * several for a test against a list. A value the field no longer lists stays offered. */
function ChoiceOf(props: { list: boolean; draft: Draft; choices: string[]; className: string; onChange: (value: string) => void }) {
  const { list, draft, choices, className, onChange } = props;
  const held = list ? valuesOf(draft) : draft.value ? [draft.value] : [];
  const offered = [...held.filter((value) => !choices.includes(value)), ...choices];
  if (!list) {
    return (
      <select aria-label="Value" className={className} value={draft.value} onChange={(event) => onChange(event.target.value)}>
        <option value="">Choose a value</option>
        {offered.map((value) => (
          <option key={value} value={value}>
            {value}
          </option>
        ))}
      </select>
    );
  }
  const unlistable = choices.filter((value) => !listable(value));
  return (
    <fieldset className="flex min-w-0 flex-1 basis-24 flex-wrap items-center gap-x-3">
      <legend className="sr-only">Values</legend>
      {offered.map((value) => (
        <label key={value} className="flex min-h-7 cursor-pointer items-center gap-1.5">
          <input
            type="checkbox"
            className="accent-primary"
            disabled={!listable(value)}
            checked={held.includes(value)}
            onChange={(event) => onChange(offered.filter((each) => (each === value ? event.target.checked : held.includes(each))).join(", "))}
          />
          {value}
        </label>
      ))}
      {unlistable.length > 0 && (
        <p className="w-full text-xs text-ink-muted">A value with a comma, or a space at either end, can't be in a list. Give it a condition of its own.</p>
      )}
    </fieldset>
  );
}

/** One condition of the form: the field, the test and what it is against. */
function ConditionRow(props: {
  draft: Draft;
  number: number;
  fields: string[];
  versions: string[];
  /** The values each field that lists them may take, by its name. */
  choices: Record<string, string[]>;
  onChange: (draft: Draft) => void;
  onRemove: () => void;
}) {
  const { draft, number, fields, versions, choices, onChange, onRemove } = props;
  const offered = picks(draft.op) ? choices[draft.field] : undefined;
  const list = listed(draft.op);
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
          // A value of another field is no choice of one that lists its own.
          const kept = choices[named] || choices[draft.field] ? { value: "", max: "" } : {};
          onChange({ ...draft, ...kept, field: named, op: ops.includes(draft.op) ? draft.op : ops[0]! });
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
      <select
        aria-label="Test"
        className={part}
        value={draft.op}
        onChange={(event) => {
          const op = event.target.value as Op;
          // One value is picked where a list was: its first stays.
          // One no list can hold goes.
          const value =
            choices[draft.field] && listed(draft.op) !== listed(op)
              ? listed(op)
                ? listable(draft.value)
                  ? draft.value
                  : ""
                : (valuesOf(draft)[0] ?? "")
              : draft.value;
          onChange({ ...draft, op, value });
        }}
      >
        {opsOf(draft.field, versions).map((op) => (
          <option key={op} value={op}>
            {OPS[op]}
          </option>
        ))}
      </select>
      {offered ? (
        <ChoiceOf list={list} draft={draft} choices={offered} className={part} onChange={(value) => onChange({ ...draft, value })} />
      ) : (
        <input
          aria-label={draft.op === "range" ? "Lowest" : list ? "Values" : "Value"}
          placeholder={draft.op === "range" ? "1.0.0" : draft.op === "starts_with" ? "1FT, 1FM" : list ? "oslo, bergen" : undefined}
          className={part}
          value={draft.value}
          onChange={(event) => onChange({ ...draft, value: event.target.value })}
        />
      )}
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
  const defined = useFields(project);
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
          choices={choicesOn(defined.data, "device")}
          onChange={(changed) => setDrafts(drafts.map((each, index) => (index === at ? changed : each)))}
          onRemove={() => setDrafts(drafts.filter((_, index) => index !== at))}
        />
      ))}
      {clears && <p className="mb-2 font-medium">With no condition, the group holds no devices.</p>}
      <Button onClick={() => setDrafts([...drafts, BLANK])}>Add condition</Button>
    </ChangeDialog>
  );
}

/** Deletes a group, which the server refuses while a flag has a setting for it. A group a
 * field made comes back at the next check-in with its value. */
export function DeleteGroup({ group, project, csrf, onClose }: Context & { group: Group }) {
  const navigate = useNavigate();
  // Read once, as the dialog opens: the flags whose setting for the group holds it.
  const flags = useQuery({
    queryKey: [PREVIEW, "group-flags", project, group.name],
    queryFn: async () => (await answered(operator(project).GET("/v1/flags", { params: { query: { group: group.name } } }))).flags,
    refetchInterval: false,
    refetchOnWindowFocus: false,
  });
  const set = (flags.data ?? []).map(({ name }) => name);
  return (
    <ChangeDialog
      title={`Delete ${group.name}`}
      project={project}
      onClose={onClose}
      className="w-[min(520px,94%)]"
      label="Delete"
      danger
      ready={flags.isSuccess && set.length === 0}
      refused={
        set.length > 0
          ? `${set.join(", ")} ${set.length === 1 ? "has a setting" : "have settings"} for the group: unset ${set.length === 1 ? "it" : "them"} first.`
          : undefined
      }
      goTo={() => navigate({ to: "/groups", search: { project } })}
      change={() => operator(project).DELETE("/v1/groups/{group}", { params: { path: { group: group.name } }, headers: { "X-IoF-CSRF": csrf } })}
    >
      <p>
        Deletes the group {conditionsOf(group).length > 0 ? "and its conditions" : "and its list of devices"}. Its devices stay.
        {group.made_by && ` The field ${group.made_by} made it, so a device that checks in with its value makes it again.`}
      </p>
    </ChangeDialog>
  );
}
