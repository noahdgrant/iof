import { useQuery } from "@tanstack/react-query";
import { X } from "lucide-react";
import { useState, type ReactNode } from "react";

import { answered, operator } from "../api/client.ts";
import { ChangeDialog, type Context, PREVIEW } from "../components/dialog.tsx";
import { Checked, Choice, field as box, inline, Labelled } from "../components/form.tsx";
import { Button } from "../components/ui/button.tsx";
import { cn } from "../lib/cn.ts";
import { count, devicesWord } from "../lib/count.ts";
import { useFields } from "../lib/reads.ts";
import { creation, definitions, type Draft, draftOf, edited, type Field, type Making, NEW, readOf, SETS, supplied, withChoice, wrongMax } from "./fields.ts";

const Help = ({ children }: { children: ReactNode }) => <p className="mt-1 text-xs text-ink-muted">{children}</p>;

/** The choice of whether a field makes groups, and its limit. */
function MakingGroups({ name, given, onChange }: { name: string; given: Making; onChange: (making: Making) => void }) {
  return (
    <>
      <Choice
        label="Groups from its values"
        value={given.makes}
        onPick={(makes) => onChange({ ...given, makes })}
        options={{ none: "None", each: "One for each value" }}
        note={given.makes === "each" && `IoF makes a group, such as ${name || "site"}=oslo, when a device first checks in with the value.`}
      />
      {given.makes === "each" && (
        <Checked label="Most groups (optional)" wrong={wrongMax(given.max)}>
          {(invalid) => (
            <input
              {...invalid}
              inputMode="numeric"
              autoComplete="off"
              className={box}
              value={given.max}
              onChange={(event) => onChange({ ...given, max: event.target.value })}
              placeholder="No limit"
            />
          )}
        </Checked>
      )}
    </>
  );
}

/** The values a field may take, each an entry of its own that can be removed, and a box that
 * adds one; none for any text. */
function AllowedValues({ choices, onChange, example }: { choices: string[]; onChange: (choices: string[]) => void; example: string }) {
  const [typed, setTyped] = useState("");
  const added = withChoice(choices, typed);
  const add = () => {
    onChange(added);
    setTyped("");
  };
  return (
    <fieldset className="mb-3">
      <legend className="mb-1 text-xs text-ink-muted">Allowed values (optional)</legend>
      {choices.length > 0 && (
        <ul aria-label="Allowed values" className="mb-2">
          {choices.map((choice) => (
            <li key={choice} className="flex min-h-8 items-center gap-2">
              <code className="mr-auto rounded bg-surface-muted px-1.5 font-mono text-xs">{choice}</code>
              <button
                type="button"
                title="Remove"
                aria-label={`Remove ${choice}`}
                className="grid size-8 shrink-0 cursor-pointer place-items-center rounded-md text-ink-muted hover:bg-surface-muted hover:text-crit"
                onClick={() => onChange(choices.filter((each) => each !== choice))}
              >
                <X aria-hidden="true" className="size-4" />
              </button>
            </li>
          ))}
        </ul>
      )}
      <div className="flex flex-wrap gap-1.5">
        <input
          aria-label="Value to add"
          autoComplete="off"
          spellCheck={false}
          placeholder={example}
          className={cn(inline, "min-w-0 flex-1 basis-36 font-mono")}
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
          onKeyDown={(event) => {
            if (event.key !== "Enter") return;
            event.preventDefault();
            add();
          }}
        />
        <Button aria-label="Add value" disabled={added === choices} onClick={add}>
          Add
        </Button>
      </div>
      <Help>{choices.length ? "Operators pick one of these, in this order. IoF refuses anything else." : "With none listed, any text is allowed."}</Help>
    </fieldset>
  );
}

const TYPE_NOTES: Record<Draft["type"], string> = {
  text: "Groups can match it, such as site = oslo.",
  version: "Groups can also compare it, such as modem at or above 2.1.0.",
};

const SOURCE_NOTES: Record<Draft["source"], string> = {
  operators: "People set it on each device's page, or import it.",
  device: "The device's firmware reports it.",
  connector: "Your gateway or device server sends it at each check-in.",
  plugin: "The project's field source plugin looks it up at each check-in.",
};

/** What a device with no value gets, by an example that makes sense whatever the field is called. */
function noValue(known: Draft["known"]): string {
  const example = "Say a flag is on for all devices and off for the group tier=vip. A device with no tier gets it";
  if (known === "optional") return `${example} on: it is not in the group.`;
  if (known === "required") return `${example} off, in case it is a vip.`;
  return `${example} on if the value is optional, and off, to be safe, if it is required.`;
}

/** What a new name means for whoever gives the values, or nothing where the name stays. */
function renamed(field: Field, draft: Draft): string | undefined {
  const name = draft.name.trim();
  if (name === "" || name === field.name) return undefined;
  const follows =
    field.on === "flag"
      ? "Flags and flag templates keep their values under the new name."
      : `Devices keep their values, and conditions use the new name.${field.makesGroups ? " The groups it made keep their names." : ""}`;
  const sender = { operators: undefined, device: "The firmware", connector: "The connector", plugin: "The plugin" }[draft.source];
  return sender ? `${follows} ${sender} must send ${name} instead of ${field.name}, or devices lose the value.` : follows;
}

/** The parts of a field, for the dialogs that create and edit one. */
function Parts({
  on,
  field,
  draft,
  onChange,
  children,
}: {
  on: Field["on"];
  field?: Field;
  draft: Draft;
  onChange: (draft: Draft) => void;
  children?: ReactNode;
}) {
  const { type, source, known, groups, choices } = draft;
  const name = draft.name.trim();
  const device = on === "device";
  const set = (parts: Partial<Draft>) => onChange({ ...draft, ...parts });
  const before = field && draftOf(field);
  const asBefore = supplied(before?.source ?? "operators");
  const pickSource = (picked: Draft["source"]) =>
    // One the connector or a plugin comes to set has no default: either answer is wrong for some fields.
    set({ source: picked, known: supplied(picked) === supplied(source) ? known : supplied(picked) && !asBefore ? undefined : (before?.known ?? "optional") });
  const moved = before && source !== before.source;
  const rename = field && renamed(field, draft);
  return (
    <>
      <div className="mb-3">
        <Labelled label="Name" className="mb-0">
          <input
            data-start
            required
            autoComplete="off"
            spellCheck={false}
            className={cn(box, "font-mono")}
            value={draft.name}
            onChange={(event) => set({ name: event.target.value })}
            placeholder={device ? "site" : "ticket"}
          />
        </Labelled>
        {rename && <Help>{rename}</Help>}
      </div>
      {device && (
        <>
          <Choice label="Type" value={type} onPick={(picked) => set({ type: picked })} options={{ text: "Text", version: "Version" }} note={TYPE_NOTES[type]} />
          <Choice
            label="Who sets the value"
            value={source}
            onPick={pickSource}
            options={SETS}
            note={
              <>
                {SOURCE_NOTES[source]}
                {moved &&
                  ` Devices keep the values they have until ${source === "operators" ? "someone changes them" : `${SETS[source].toLowerCase()} gives new ones`}.`}
              </>
            }
          />
          <Choice
            label="If a device has no value"
            value={known}
            onPick={(picked) => set({ known: picked })}
            options={{ optional: "Optional: it is in none of the field's groups", required: "Required: it is also kept off, to be safe" }}
            note={noValue(known)}
          />
          {children}
          {supplied(source) && <MakingGroups name={name} given={groups} onChange={(making) => set({ groups: making })} />}
          {before?.groups.makes === "each" && !(supplied(source) && groups.makes === "each") && (
            <p className="mb-3 text-warn">The field stops making groups. Those it made stay, as ordinary groups.</p>
          )}
        </>
      )}
      {source === "operators" ? (
        <AllowedValues choices={choices} onChange={(listed) => set({ choices: listed })} example={device ? "oslo" : "pending"} />
      ) : (
        choices.length > 0 && <p className="mb-3 text-warn">The list of allowed values is removed: only a field operators set has one.</p>
      )}
    </>
  );
}

/** Whether the draft can be sent as it stands. */
const whole = ({ name, source, known, groups }: Draft) =>
  name.trim() !== "" && known !== undefined && !(supplied(source) && groups.makes === "each" && wrongMax(groups.max));

/** Creates a field of devices, from Fleet's Device fields, or of flags, from Project settings
 * (design/ui.md). */
export function CreateField({ on, project, csrf, onClose }: Context & { on: Field["on"] }) {
  const [draft, setDraft] = useState(NEW);
  return (
    <ChangeDialog
      title={on === "device" ? "Create device field" : "Create flag field"}
      project={project}
      onClose={onClose}
      label="Create"
      ready={whole(draft)}
      change={() => operator(project).POST("/v1/fields", { headers: { "X-IoF-CSRF": csrf }, body: creation(on, draft) })}
    >
      <Parts on={on} draft={draft} onChange={setDraft} />
    </ChangeDialog>
  );
}

/** Edits any part of a field (design/fields.md, "Edit a field"). Where it changes whether a
 * device needs a value, the devices and flags that change with it are counted first. */
export function EditField({ field, project, csrf, onClose }: Context & { field: Field }) {
  const { on, name } = field;
  const [draft, setDraft] = useState(() => draftOf(field));
  const edit = edited(field, draft);
  // Someone else's change to the field while the dialog is open is said before saving, which the
  // server would refuse.
  const { data: defined } = useFields(project);
  const now = defined && (definitions(defined, on).find((found) => found.name === name) ?? null);
  const required = draft.known === "required";
  const requires = draft.known !== undefined && required !== field.mustBeKnown;
  const { data: counted, error } = useQuery({
    gcTime: 0,
    refetchInterval: false,
    refetchOnWindowFocus: false,
    queryKey: [PREVIEW, project, "field", name, required],
    enabled: requires,
    queryFn: () =>
      answered(
        operator(project).POST("/v1/fields/{on}/{name}/preview", {
          params: { path: { on, name } },
          headers: { "X-IoF-CSRF": csrf },
          body: { must_be_known: required },
        }),
      ),
  });
  return (
    <ChangeDialog
      title={`Edit ${name}`}
      project={project}
      onClose={onClose}
      label="Save"
      ready={edit !== undefined && whole(draft) && (!requires || counted !== undefined)}
      refused={requires ? error?.message : undefined}
      replaces={now === undefined ? readOf(field) : now && readOf(now)}
      change={() =>
        operator(project).PATCH("/v1/fields/{on}/{name}", {
          params: { path: { on, name } },
          headers: { "X-IoF-CSRF": csrf },
          body: { ...edit, was: readOf(field) },
        })
      }
    >
      <Parts on={on} field={field} draft={draft} onChange={setDraft}>
        {requires && !error && (
          <div role="status" className="mb-3 rounded-md border border-line bg-surface-muted px-3 py-2">
            {counted === undefined ? (
              <p>Counting devices…</p>
            ) : counted.flags.length === 0 ? (
              <p>Saving turns no flag on or off on any device now.</p>
            ) : (
              <>
                <p>
                  Saving changes flags on {count(counted.devices)} {devicesWord(counted.devices)} with no value:
                </p>
                <ul className="mt-1 list-disc pl-5">
                  {counted.flags.map(({ flag, effect }) => {
                    const turned = required ? effect.turns_off : effect.turns_on;
                    return (
                      <li key={flag}>
                        <span className="font-mono">{flag}</span> turns {required ? "off" : "on"} for {count(turned)} {devicesWord(turned)}
                      </li>
                    );
                  })}
                </ul>
                {!required && <p className="mt-1 text-xs text-ink-muted">The project's decision hooks, if any, are asked about each flag first.</p>}
              </>
            )}
          </div>
        )}
      </Parts>
    </ChangeDialog>
  );
}

/** Deletes a field and its values. Remove is for an entry of a list, such as a choice. */
export function DeleteField({ field: { on, name }, project, csrf, onClose }: Context & { field: Field }) {
  return (
    <ChangeDialog
      title={`Delete ${name}`}
      project={project}
      onClose={onClose}
      label="Delete"
      danger
      change={() => operator(project).DELETE("/v1/fields/{on}/{name}", { params: { path: { on, name } }, headers: { "X-IoF-CSRF": csrf } })}
    >
      <p>
        Deletes the {on} field and its value on every {on} that has one.
        {on === "device" && " A field that defines a group can't be deleted."}
      </p>
    </ChangeDialog>
  );
}
