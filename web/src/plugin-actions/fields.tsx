/** The inputs of a plugin action's form, one for each kind of field its schema makes
 * (schema.ts). A flag's and a group's name are picked from those the person may see, and a
 * string whose choices a reading action of the plugin lists from what that action answers. */
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { X } from "lucide-react";
import { useId, type ReactNode } from "react";

import { answered, operator, type Session } from "../api/client.ts";
import { Combobox } from "../components/combobox.tsx";
import { field as box } from "../components/form.tsx";
import { Button } from "../components/ui/button.tsx";
import { cn } from "../lib/cn.ts";
import { may } from "../lib/person.ts";
import { useGroupSearch } from "../lib/reads.ts";
import { useSettled } from "../lib/settled.ts";
import { useChoices } from "./actions.ts";
import type { Choices, Draft, Field, Named } from "./schema.ts";

/** Where the form is, for the pickers. */
export interface Where {
  project: string | undefined;
  session: Session;
  /** The plugin whose action the form runs, which lists a string's choices. */
  plugin?: string;
}

interface Given {
  id: string;
  label: string;
  required: boolean;
  draft: Draft;
  onChange: (draft: Draft) => void;
  where: Where;
  describedBy?: string;
}

const text = (draft: Draft) => (typeof draft === "string" ? draft : "");

function FlagPicker({ id, label, required, draft, onChange, where, describedBy }: Given) {
  const typed = text(draft);
  const settled = useSettled(typed.trim());
  const found = useQuery({
    queryKey: ["flags", where.project, "suggest", settled],
    refetchInterval: false,
    placeholderData: keepPreviousData,
    queryFn: async () => (await answered(operator(where.project).GET("/v1/flags", { params: { query: { q: settled || undefined, limit: 20 } } }))).flags,
  });
  return (
    <Combobox
      id={id}
      aria-label={label}
      aria-describedby={describedBy}
      required={required}
      spellCheck={false}
      placeholder="A flag's name"
      className={box}
      value={typed}
      choices={found.data?.map(({ name }) => name) ?? []}
      onChange={onChange}
    />
  );
}

function GroupPicker({ id, label, required, draft, onChange, where, describedBy }: Given) {
  const typed = text(draft);
  const settled = useSettled(typed.trim());
  const { session } = where;
  // One limited to groups has those alone; one who may not read devices types a name.
  const searched = useGroupSearch(where.project, settled, { enabled: session.groups === null && may(session, "devices.read") });
  const choices = session.groups ?? searched.data?.groups.map(({ name }) => name) ?? [];
  return (
    <Combobox
      id={id}
      aria-label={label}
      aria-describedby={describedBy}
      required={required}
      spellCheck={false}
      placeholder="A group's name"
      className={box}
      value={typed}
      choices={choices}
      onChange={onChange}
    />
  );
}

/** A string picked from what the plugin's reading action lists, by label. Until the list is
 * read, or where it fails or is empty, the value is typed, so nothing is blocked. */
function ChoicesPicker(props: Given & { from: Choices }) {
  const { id, label, required, draft, onChange, where, describedBy, from } = props;
  const listed = useChoices(where.project, where.session.csrf, where.plugin, from);
  const typed = text(draft);
  const shared = { id, "aria-label": label, "aria-describedby": describedBy, required };
  const choices = listed.data ?? [];
  if (choices.length === 0) {
    return <input {...shared} type="text" spellCheck={false} className={box} value={typed} onChange={(event) => onChange(event.target.value)} />;
  }
  // A value typed before the list was read stays a choice, so it is not lost.
  const kept = typed !== "" && !choices.some(({ value }) => value === typed) ? [{ value: typed, label: typed }] : [];
  return (
    <select {...shared} className={box} value={typed} onChange={(event) => onChange(event.target.value)}>
      <option value="">{required ? "Choose one" : "Not set"}</option>
      {[...choices, ...kept].map((choice) => (
        <option key={choice.value} value={choice.value}>
          {choice.label}
        </option>
      ))}
    </select>
  );
}

/** The input of a field that takes one value. */
function Single(props: Given & { field: Field }) {
  const { id, label, required, draft, onChange, field, describedBy } = props;
  const shared = { id, "aria-label": label, "aria-describedby": describedBy, required };
  switch (field.kind) {
    case "flag":
      return <FlagPicker {...props} />;
    case "group":
      return <GroupPicker {...props} />;
    case "choices":
      return <ChoicesPicker {...props} from={field.from} />;
    case "boolean":
      return (
        <input
          {...shared}
          type="checkbox"
          className="size-4 accent-primary"
          checked={draft === true}
          onChange={(event) => onChange(event.target.checked)}
        />
      );
    case "choice":
      return (
        <select {...shared} className={box} value={text(draft)} onChange={(event) => onChange(event.target.value)}>
          <option value="">{required ? "Choose one" : "Not set"}</option>
          {field.options.map((option) => (
            <option key={String(option)} value={String(option)}>
              {String(option)}
            </option>
          ))}
        </select>
      );
    case "json":
      return (
        <textarea
          {...shared}
          rows={3}
          spellCheck={false}
          placeholder="JSON"
          className={cn(box, "font-mono text-xs")}
          value={text(draft)}
          onChange={(event) => onChange(event.target.value)}
        />
      );
    default:
      return (
        <input
          {...shared}
          type="text"
          inputMode={field.kind === "integer" ? "numeric" : field.kind === "number" ? "decimal" : undefined}
          spellCheck={field.kind === "text" ? undefined : false}
          className={box}
          value={text(draft)}
          onChange={(event) => onChange(event.target.value)}
        />
      );
  }
}

const Required = () => (
  <span aria-hidden="true" className="text-crit">
    {" "}
    *
  </span>
);

function RemoveButton({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-label={`Remove ${label}`}
      title="Remove"
      onClick={onClick}
      className="grid size-8 shrink-0 cursor-pointer place-items-center rounded-md text-ink-muted hover:bg-surface-muted hover:text-crit"
    >
      <X aria-hidden="true" className="size-4" />
    </button>
  );
}

/** A list's items, each with a way to remove it, and a way to add one. */
function List(props: { label: string; help: ReactNode; item: Field; itemDefault: Draft; draft: Draft; onChange: (draft: Draft) => void; where: Where }) {
  const { label, help, item, itemDefault, onChange, where } = props;
  const items = Array.isArray(props.draft) ? props.draft : [];
  const set = (at: number, changed: Draft) => onChange(items.map((each, index) => (index === at ? changed : each)));
  const remove = (at: number) => onChange(items.filter((_, index) => index !== at));
  return (
    <fieldset className="mb-3 min-w-0">
      <legend className="text-xs text-ink-muted">{label}</legend>
      {help}
      {items.map((each, at) => {
        const name = `${label} ${at + 1}`;
        return item.kind === "object" ? (
          // Items hold nothing of their own, so their place tells them apart.
          <div key={at} role="group" aria-label={name} className="mt-1.5 flex items-start gap-1.5 rounded-md border border-line px-3 pt-2">
            <div className="min-w-0 flex-1">
              <Fields fields={item.fields} draft={each} onChange={(changed) => set(at, changed)} where={where} />
            </div>
            <RemoveButton label={name} onClick={() => remove(at)} />
          </div>
        ) : (
          <div key={at} className="mt-1 flex items-center gap-1.5 [&>*:first-child]:mt-0">
            <ItemInput label={name} item={item} draft={each} onChange={(changed) => set(at, changed)} where={where} />
            <RemoveButton label={name} onClick={() => remove(at)} />
          </div>
        );
      })}
      <Button className="mt-1.5" aria-label={`Add to ${label}`} onClick={() => onChange([...items, itemDefault])}>
        Add
      </Button>
    </fieldset>
  );
}

/** An item of a list that is no object: a value, or a list of its own. */
function ItemInput(props: { label: string; item: Field; draft: Draft; onChange: (draft: Draft) => void; where: Where }) {
  const { label, item, draft, onChange, where } = props;
  const id = useId();
  if (item.kind === "list") return <List label={label} help={null} item={item.item} itemDefault={item.itemDefault} draft={draft} onChange={onChange} where={where} />;
  return <Single id={id} label={label} required field={item} draft={draft} onChange={onChange} where={where} />;
}

/** One field under its label, with its help. */
function FieldInput({ named, draft, onChange, where }: { named: Named; draft: Draft; onChange: (draft: Draft) => void; where: Where }) {
  const { label, help, required, field } = named;
  const id = useId();
  const helpId = help ? `${id}-help` : undefined;
  const said = help && (
    <p id={helpId} className="mt-0.5 text-xs text-ink-muted">
      {help}
    </p>
  );
  if (field.kind === "list") {
    return <List label={label} help={said} item={field.item} itemDefault={field.itemDefault} draft={draft} onChange={onChange} where={where} />;
  }
  if (field.kind === "object") {
    return (
      <fieldset className="mb-3 min-w-0 rounded-md border border-line px-3 pt-2">
        <legend className="px-1 text-xs text-ink-muted">
          {label}
          {required && <Required />}
        </legend>
        {said}
        <Fields fields={field.fields} draft={draft} onChange={onChange} where={where} />
      </fieldset>
    );
  }
  const input = <Single id={id} label={label} required={required} field={field} draft={draft} onChange={onChange} where={where} describedBy={helpId} />;
  if (field.kind === "boolean") {
    return (
      <div className="mb-3">
        <label htmlFor={id} className="flex min-h-7 cursor-pointer items-center gap-2">
          {input}
          <span>
            {label}
            {required && <Required />}
          </span>
        </label>
        {said}
      </div>
    );
  }
  return (
    <div className="mb-3 text-xs text-ink-muted [&_input]:text-[13.5px] [&_select]:text-[13.5px] [&_textarea]:text-xs">
      <label htmlFor={id}>
        {label}
        {required && <Required />}
      </label>
      {input}
      {said}
    </div>
  );
}

/** The fields of an object, each holding its part of `draft`. */
export function Fields({ fields, draft, onChange, where }: { fields: Named[]; draft: Draft; onChange: (draft: Draft) => void; where: Where }) {
  const held = typeof draft === "object" && !Array.isArray(draft) ? draft : {};
  return (
    <>
      {fields.map((named) => (
        <FieldInput key={named.name} named={named} draft={held[named.name] ?? named.initial} onChange={(changed) => onChange({ ...held, [named.name]: changed })} where={where} />
      ))}
    </>
  );
}
