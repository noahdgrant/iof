/** Making, changing and deleting a flag template, and requiring one for every new flag, which
 * the project settings page asks (design/templates.md). */
import { Link } from "@tanstack/react-router";
import { X } from "lucide-react";
import { useState } from "react";

import { operator, type Session } from "../api/client.ts";
import { offeredOf, useDeclaredAttachments } from "../attachments/attachments.ts";
import { attachmentsOf, heldOf, TemplateAttachments, type Held } from "../attachments/TemplateAttachments.tsx";
import { Combobox } from "../components/combobox.tsx";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, inline, Labelled } from "../components/form.tsx";
import { Button } from "../components/ui/button.tsx";
import { choicesOn } from "../fields/fields.ts";
import { FieldValue } from "../fields/value.tsx";
import { FirmwareNote, FirmwareRow, HARDWARE, HardwareRows } from "../flags/limits-fields.tsx";
import { draftOf, BLANK, limitsOf, rowsOf, type Draft } from "../flags/limits.ts";
import { KINDS, useFound, type Kind } from "../flags/owners.tsx";
import { cn } from "../lib/cn.ts";
import { may } from "../lib/person.ts";
import { useFields, useGroupSearch } from "../lib/reads.ts";
import { useSettled } from "../lib/settled.ts";
import { NO_SETTING, offOnly, ownerWords, serveOf, valueOf, type OffOnly, type Owner, type Parts, type Serve, type Template } from "./template.ts";

const remove = "grid size-8 shrink-0 cursor-pointer place-items-center rounded-md text-ink-muted hover:bg-surface-muted hover:text-crit";

/** A setting's choice: none, on, off or a share, with the share's box beside it. */
function ServeBox({ label, value, onChange, none = true }: { label: string; value: Serve; onChange: (value: Serve) => void; none?: boolean }) {
  return (
    <span className="flex items-center gap-1.5">
      <select
        aria-label={label}
        className={inline}
        value={value.serve}
        onChange={(event) => onChange({ ...value, serve: event.target.value as Serve["serve"] })}
      >
        {none && <option value="none">No setting</option>}
        <option value="on">On</option>
        <option value="off">Off</option>
        <option value="percent">A percentage</option>
      </select>
      {value.serve === "percent" && (
        <input
          type="number"
          min="0"
          max="100"
          step="1"
          aria-label={`${label}, in percent`}
          className={cn(inline, "w-20")}
          value={value.share}
          onChange={(event) => onChange({ ...value, share: event.target.value })}
        />
      )}
    </span>
  );
}

interface GroupRow {
  group: string;
  serve: Serve;
}

/** One group's setting: the group, typed with those the server finds suggested, and its value. */
function GroupSetting(props: {
  row: GroupRow;
  number: number;
  reads: boolean;
  project: string | undefined;
  onChange: (row: GroupRow) => void;
  onRemove: () => void;
}) {
  const { row, number, reads, project, onChange, onRemove } = props;
  const settled = useSettled(row.group.trim());
  const found = useGroupSearch(project, settled, { enabled: reads });
  return (
    <div role="group" aria-label={`Group setting ${number}`} className="mb-2 flex flex-wrap items-center gap-1.5">
      <Combobox
        aria-label="Group"
        autoComplete="off"
        spellCheck={false}
        className={cn(inline, "min-w-0 flex-1 basis-32")}
        value={row.group}
        choices={found.data?.groups.map((group) => group.name) ?? []}
        onChange={(group) => onChange({ ...row, group })}
      />
      <ServeBox label="Serve" value={row.serve} none={false} onChange={(serve) => onChange({ ...row, serve })} />
      <button type="button" aria-label={`Remove group setting ${number}`} title="Remove" onClick={onRemove} className={remove}>
        <X aria-hidden="true" className="size-4" />
      </button>
    </div>
  );
}

/** Adds an owner to the template's list: picked from those a search finds, or by its ID
 * where the person may not list them. */
function AddOwner({ session, project, taken, onAdd }: { session: Session; project: string | undefined; taken: Owner[]; onAdd: (owner: Owner) => void }) {
  const [kind, setKind] = useState<Kind>("team");
  const [typed, setTyped] = useState("");
  const reads = kind === "team" || may(session, kind === "person" ? "people.manage" : "keys.manage");
  const { found } = useFound(kind, useSettled(typed.trim()), project, reads);
  const offered = (found ?? []).filter(({ id }) => !taken.some((owner) => owner.kind === kind && owner.id === id));
  const labelOf = ({ name, detail }: { name: string; detail: string }) => `${name} (${detail})`;
  const picked = reads ? offered.find((each) => labelOf(each) === typed) : undefined;
  const id = reads ? picked?.id : /^\d+$/.test(typed.trim()) ? Number(typed) : undefined;
  const add = () => {
    if (id === undefined || taken.some((owner) => owner.kind === kind && owner.id === id)) return;
    onAdd({ kind, id, name: picked?.name ?? `${KINDS[kind].toLowerCase()} ${id}` });
    setTyped("");
  };
  return (
    <div role="group" aria-label="Owner to add" className="mb-3 flex flex-wrap items-center gap-1.5">
      <select
        aria-label="Kind of owner"
        className={inline}
        value={kind}
        onChange={(event) => {
          setKind(event.target.value as Kind);
          setTyped("");
        }}
      >
        {(["team", "person", "key"] as const).map((each) => (
          <option key={each} value={each}>
            {KINDS[each]}
          </option>
        ))}
      </select>
      {reads ? (
        <Combobox
          aria-label={KINDS[kind]}
          autoComplete="off"
          className={cn(inline, "min-w-0 flex-1 basis-40")}
          value={typed}
          choices={offered.map(labelOf)}
          onChange={setTyped}
        />
      ) : (
        <input
          aria-label={`ID of the ${kind}`}
          inputMode="numeric"
          autoComplete="off"
          className={cn(inline, "min-w-0 flex-1 basis-40 font-mono")}
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
        />
      )}
      <Button disabled={id === undefined} onClick={add}>
        Add owner
      </Button>
    </div>
  );
}

/** The form's parts, as they start from a template or from nothing. */
function start(template: Template | undefined) {
  const groups = Object.entries(template?.settings.groups ?? {}).map(([group, value]): GroupRow => ({ group, serve: serveOf(value) }));
  return {
    description: template?.description ?? "",
    drafts: (template?.limits.firmware ?? []).map(draftOf),
    hardware: rowsOf(template?.limits ?? {}),
    owners: template?.owners ?? [],
    fields: template?.fields ?? {},
    all: serveOf(template?.settings.all_devices),
    groups,
  };
}

/** Makes a template, or with `template` replaces that one whole: what the form leaves out is
 * gone from it. `last` is the template as last read, to say when it changes meanwhile, and
 * `onDelete` asks to delete it instead. A saved change that only turns flags off goes to
 * `onOffOnly`, to offer it to the flags made from the template (IOF-392). */
type Editing = Context & { session: Session; template?: Template; last?: Template; onDelete?: () => void; onOffOnly?: (offer: OffOnly) => void };

export function EditTemplate(props: Editing) {
  const { template, last } = props;
  const [times, setTimes] = useState(0);
  const from = times === 0 ? template : last;
  return <TemplateForm key={times} {...props} from={from} onReload={template && (() => setTimes(times + 1))} />;
}

function TemplateForm(props: Editing & { from?: Template; onReload?: () => void }) {
  const { session, template, from, last, onReload, onDelete, onOffOnly, project, csrf, onClose } = props;
  const [begun] = useState(() => start(from));
  const [name, setName] = useState("");
  const [description, setDescription] = useState(begun.description);
  const [drafts, setDrafts] = useState<Draft[]>(begun.drafts);
  const [hardware, setHardware] = useState(begun.hardware);
  const [owners, setOwners] = useState<Owner[]>(begun.owners);
  const [values, setValues] = useState<Record<string, string>>(begun.fields);
  const [all, setAll] = useState<Serve>(begun.all);
  const [groups, setGroups] = useState<GroupRow[]>(begun.groups);
  const defined = useFields(project);
  // Saving replaces the template whole, so its attachments are held once the plugins' are read.
  const declared = useDeclaredAttachments(project);
  const [held, setHeld] = useState<Held[]>();
  if (!held && declared.data) setHeld(offeredOf(declared.data, from?.attachments ?? []).map(heldOf));
  const attached = held && attachmentsOf(held);
  // One the template has a value of is there too, though it was removed since.
  const names = defined.data && [...new Set([...defined.data.flag, ...Object.keys(begun.fields)])];
  const limits = limitsOf(drafts, hardware);
  const allDevices = valueOf(all);
  const named = groups.map((row) => row.group.trim());
  const groupValues = groups.map((row) => valueOf(row.serve));
  const twice = named.find((group, at) => group !== "" && named.indexOf(group) !== at);
  const filled =
    (template !== undefined || name.trim() !== "") &&
    limits !== undefined &&
    allDevices !== undefined &&
    named.every((group) => group !== "") &&
    groupValues.every((value) => typeof value === "string") &&
    twice === undefined &&
    attached !== undefined &&
    attached.wrong.length === 0;
  const parts = (): Parts => ({
    description: description.trim(),
    limits: limits!,
    owners: owners.map(({ kind, id }) => ({ kind, id })),
    fields: Object.fromEntries(Object.entries(values).filter(([, value]) => value.trim() !== "")),
    settings: {
      all_devices: allDevices ?? null,
      groups: Object.fromEntries(named.map((group, at) => [group, groupValues[at] as string])),
    },
    attachments: attached!.attachments,
  });
  const headers = { "X-IoF-CSRF": csrf };
  return (
    <ChangeDialog
      title={template ? `Edit ${template.name}` : "Create flag template"}
      project={project}
      onClose={onClose}
      className="max-h-[92vh] w-[min(640px,94%)] overflow-y-auto"
      label={template ? "Save" : "Create"}
      ready={filled}
      refused={twice ? `The group ${twice} has two settings.` : attached?.wrong.join(" ") || defined.error?.message || declared.error?.message}
      replaces={template && last}
      onReload={onReload}
      aside={
        onDelete && (
          <Button variant="warning" onClick={onDelete}>
            Delete
          </Button>
        )
      }
      onDone={() => {
        const offer = from && onOffOnly && offOnly(from, parts());
        if (offer) onOffOnly!(offer);
        else onClose();
      }}
      change={() =>
        template
          ? operator(project).PUT("/v1/flag-templates/{name}", { params: { path: { name: template.name } }, headers, body: parts() })
          : operator(project).POST("/v1/flag-templates", { headers, body: { name: name.trim(), ...parts() } })
      }
    >
      <p className="mb-3 text-ink-muted">
        A new flag made from it starts with all it gives. The flag then changes as any flag does: changing the template later changes no flag, but a change that
        only turns flags off can then be applied to the open flags made from it.
      </p>
      {!template && (
        <Labelled label="Name">
          <input
            data-start
            required
            autoComplete="off"
            spellCheck={false}
            className={cn(field, "font-mono")}
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder="radio-change"
          />
        </Labelled>
      )}
      <Labelled label="Description">
        <input
          data-start={template ? true : undefined}
          autoComplete="off"
          className={field}
          value={description}
          onChange={(event) => setDescription(event.target.value)}
          placeholder="Each new flag's, unless its creator gives one"
        />
      </Labelled>

      <fieldset className="mb-3">
        <legend className="mb-1 text-xs text-ink-muted">Settings: who the new flag is on for</legend>
        <div className="mb-2 flex flex-wrap items-center gap-1.5">
          <span className="w-24">All devices</span>
          <ServeBox label="All devices" value={all} onChange={setAll} />
        </div>
        {groups.map((row, at) => (
          <GroupSetting
            // Rows hold nothing of their own, so their place tells them apart.
            key={at}
            row={row}
            number={at + 1}
            reads={may(session, "devices.read")}
            project={project}
            onChange={(changed) => setGroups(groups.map((each, index) => (index === at ? changed : each)))}
            onRemove={() => setGroups(groups.filter((_, index) => index !== at))}
          />
        ))}
        <Button onClick={() => setGroups([...groups, { group: "", serve: { ...NO_SETTING, serve: "on" } }])}>Add group</Button>
      </fieldset>

      <fieldset className="mb-3">
        <legend className="mb-1 text-xs text-ink-muted">Firmware the flag works on</legend>
        <FirmwareNote />
        {drafts.map((draft, at) => (
          <FirmwareRow
            key={at}
            draft={draft}
            number={at + 1}
            onChange={(changed) => setDrafts(drafts.map((each, index) => (index === at ? changed : each)))}
            onRemove={() => setDrafts(drafts.filter((_, index) => index !== at))}
          />
        ))}
        <Button onClick={() => setDrafts([...drafts, BLANK])}>Add firmware</Button>
      </fieldset>
      <fieldset className="mb-3">
        <legend className="mb-1 text-xs text-ink-muted">{HARDWARE}</legend>
        <HardwareRows rows={hardware} onRows={setHardware} />
      </fieldset>

      <fieldset className="mb-3">
        <legend className="mb-1 text-xs text-ink-muted">Owners, beside whoever creates the flag</legend>
        {owners.length > 0 && (
          <ul aria-label="Owners" className="mb-2">
            {owners.map((owner) => (
              <li key={`${owner.kind} ${owner.id}`} className="flex min-h-8 items-center gap-2">
                <span className="mr-auto min-w-0 break-words">
                  {ownerWords(owner)} <span className="text-xs text-ink-muted">{KINDS[owner.kind]}</span>
                </span>
                <button
                  type="button"
                  aria-label={`Remove ${ownerWords(owner)}`}
                  title="Remove"
                  className={remove}
                  onClick={() => setOwners(owners.filter((each) => each !== owner))}
                >
                  <X aria-hidden="true" className="size-4" />
                </button>
              </li>
            ))}
          </ul>
        )}
        <AddOwner session={session} project={project} taken={owners} onAdd={(owner) => setOwners([...owners, owner])} />
      </fieldset>

      {names && <TemplateFields project={project} names={names} values={values} choices={choicesOn(defined.data, "flag")} onChange={setValues} />}
      {held && held.length > 0 && <TemplateAttachments held={held} onChange={setHeld} project={project} session={session} />}
    </ChangeDialog>
  );
}

/** The flag fields a template gives the flags made from it: a list of a field's choices when it
 * has them, and a box of text when it takes any. */
export function TemplateFields(props: {
  project: string | undefined;
  names: string[];
  values: Record<string, string>;
  choices: Record<string, string[]>;
  onChange: (values: Record<string, string>) => void;
}) {
  const { project, names, values, choices, onChange } = props;
  return (
    <fieldset>
      <legend className="mb-1 font-semibold">Flag fields</legend>
      {names.length === 0 ? (
        <p className="text-ink-muted">
          The project has no flag fields. They are defined in{" "}
          <Link to="/project-settings" search={{ project }}>
            Project settings
          </Link>
          .
        </p>
      ) : (
        <>
          <p className="mb-2 text-xs text-ink-muted">Each flag made from the template starts with these. One left empty has no value.</p>
          {names.map((each) => (
            <Labelled key={each} label={each}>
              <FieldValue value={values[each] ?? ""} choices={choices[each]} onChange={(value) => onChange({ ...values, [each]: value })} />
            </Labelled>
          ))}
        </>
      )}
    </fieldset>
  );
}

export function DeleteTemplate({ template, last, project, csrf, onClose }: Context & { template: Template; last: boolean }) {
  return (
    <ChangeDialog
      title={`Delete ${template.name}`}
      project={project}
      onClose={onClose}
      label="Delete"
      danger
      ready={!last}
      refused={last ? "It is the project's last template, and the project requires every new flag to come from one. Stop requiring it first." : undefined}
      change={() => operator(project).DELETE("/v1/flag-templates/{name}", { params: { path: { name: template.name } }, headers: { "X-IoF-CSRF": csrf } })}
    >
      <p>No new flag can be made from it. The flags made from it keep what it gave them, and still name it.</p>
    </ChangeDialog>
  );
}

/** Turns on or off the project's requirement that every new flag comes from a template. */
export function SetRequirement({ required, templates, project, csrf, onClose }: Context & { required: boolean; templates: number }) {
  const none = required && templates === 0;
  return (
    <ChangeDialog
      title={required ? "Require a template" : "Stop requiring a template"}
      project={project}
      onClose={onClose}
      label={required ? "Require" : "Stop requiring"}
      ready={!none}
      refused={none ? "The project has no template to require. Create one first." : undefined}
      change={() => operator(project).PUT("/v1/flag-template-requirement", { headers: { "X-IoF-CSRF": csrf }, body: { required } })}
    >
      {required ? (
        <p>
          Every new flag in the project must then be created from one of its templates: here, with <code>iof</code>, through the MCP server and in an import
          alike. The project's last template can't be deleted while this is on.
        </p>
      ) : (
        <p>New flags can then be created without a template.</p>
      )}
    </ChangeDialog>
  );
}
