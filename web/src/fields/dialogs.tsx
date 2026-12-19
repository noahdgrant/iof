import { X } from "lucide-react";
import { useState } from "react";

import { operator } from "../api/client.ts";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { Checked, Choice, field as box, inline, Labelled } from "../components/form.tsx";
import { Button } from "../components/ui/button.tsx";
import { cn } from "../lib/cn.ts";
import { type Field, withChoice } from "./fields.ts";

/** Whether a field makes groups, and how many, as a form holds them. */
interface Making {
  makes: "none" | "each";
  /** The most it may make, as typed; empty for no limit. */
  max: string;
}

/** Why the typed limit can't be one, or false. */
const wrongMax = (max: string): string | false => max.trim() !== "" && !/^[1-9][0-9]*$/.test(max.trim()) && "Give a whole number from 1, or leave it empty for no limit";

/** The members of a request that say whether a field makes groups. */
const making = ({ makes, max }: Making) => ({
  makes_groups: makes === "each",
  ...(makes === "each" && max.trim() !== "" ? { max_groups: Number(max.trim()) } : {}),
});

/** The choice of whether a field makes groups, and its limit. */
function MakingGroups({ name, given, onChange }: { name: string; given: Making; onChange: (making: Making) => void }) {
  const wrong = wrongMax(given.max);
  return (
    <>
      <Choice
        label="Groups"
        value={given.makes}
        onPick={(makes) => onChange({ ...given, makes })}
        options={{ none: "Makes none", each: `Makes one for each value, such as ${name || "site"}=oslo, as devices check in` }}
      />
      {given.makes === "each" && (
        <Checked label="Most groups it makes" wrong={wrong}>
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
function ChoiceList({ choices, onChange, example, note }: { choices: string[]; onChange: (choices: string[]) => void; example: string; note?: string }) {
  const [typed, setTyped] = useState("");
  const added = withChoice(choices, typed);
  const add = () => {
    onChange(added);
    setTyped("");
  };
  return (
    <fieldset className="mb-3">
      <legend className="mb-1 text-xs text-ink-muted">Choices. With none, any text is taken</legend>
      {choices.length > 0 && (
        <ul aria-label="Choices" className="mb-2">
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
          aria-label="Choice to add"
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
        <Button disabled={added === choices} onClick={add}>
          Add choice
        </Button>
      </div>
      {note && <p className="mt-1.5 text-xs text-ink-muted">{note}</p>}
    </fieldset>
  );
}

/** Creates a field of devices, from Fleet's Device fields, or of flags, from Project settings
 * (design/ui.md). */
export function CreateField({ on, project, csrf, onClose }: Context & { on: Field["on"] }) {
  const [typed, setTyped] = useState("");
  const [holds, setHolds] = useState<"text" | "version">("text");
  const [setBy, setSetBy] = useState<"operators" | "device" | "connector" | "plugin">("operators");
  // A field the connector or a plugin sets has no default: either answer is wrong for some fields.
  const [known, setKnown] = useState<"optional" | "required" | undefined>("optional");
  const [groups, setGroups] = useState<Making>({ makes: "none", max: "" });
  const [listed, setListed] = useState<string[]>([]);
  const name = typed.trim();
  const device = on === "device";
  const connector = device && setBy === "connector";
  const plugin = device && setBy === "plugin";
  const given = connector || plugin;
  // IoF does not choose the values a device reports, the connector sends or a plugin supplies.
  const choosing = !device || setBy === "operators";
  const choices = choosing ? listed : [];
  const pickSetBy = (picked: typeof setBy) => {
    setSetBy(picked);
    setKnown(picked === "connector" || picked === "plugin" ? undefined : (known ?? "optional"));
  };
  return (
    <ChangeDialog
      title={device ? "Create device field" : "Create flag field"}
      project={project}
      onClose={onClose}
      label="Create"
      ready={name !== "" && (!given || (known !== undefined && !wrongMax(groups.max)))}
      change={() =>
        operator(project).POST("/v1/fields", {
          headers: { "X-IoF-CSRF": csrf },
          body: {
            on,
            name,
            version: device && holds === "version",
            reported: device && setBy === "device",
            connector,
            plugin,
            must_be_known: device && known === "required",
            ...(given ? making(groups) : {}),
            ...(choices.length ? { choices } : {}),
          },
        })
      }
    >
      <Labelled label="Name">
        <input
          data-start
          required
          autoComplete="off"
          spellCheck={false}
          className={cn(box, "font-mono")}
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
          placeholder={device ? "site" : "ticket"}
        />
      </Labelled>
      {device && (
        <>
          <Choice label="Holds" value={holds} onPick={setHolds} options={{ text: "Text", version: "A version, which groups can compare" }} />
          <Choice label="Set by" value={setBy} onPick={pickSetBy} options={{ operators: "Operators", device: "The device", connector: "The connector, at each check-in", plugin: "The project's field source, a plugin, at each check-in" }} />
          <Choice label="A device with no value" value={known} onPick={setKnown} options={{ optional: "Is left out of the field's groups", required: "Also gets off what those groups turn off: the field must be known" }} />
          {given && <MakingGroups name={name} given={groups} onChange={setGroups} />}
        </>
      )}
      {choosing ? (
        <ChoiceList
          choices={listed}
          onChange={setListed}
          example={device ? "oslo" : "pending"}
          note={device ? "An operator then picks one of them, and IoF refuses any other value." : "Each flag's details, and each template's, then offer them as a list."}
        />
      ) : (
        <p className="mb-3 text-ink-muted">{setBy === "device" ? "A field the device reports" : setBy === "connector" ? "A field the connector sets" : "A field a plugin sets"} takes no choices: IoF does not choose its values.</p>
      )}
    </ChangeDialog>
  );
}

/** Marks a field the connector or a plugin sets as one that makes groups, with a limit or none, or
 * takes the mark off (design/fields.md, "Groups a field makes"). */
export function MakeGroups({ field, project, csrf, onClose }: Context & { field: Field }) {
  const { name } = field;
  const [groups, setGroups] = useState<Making>({ makes: field.makesGroups ? "each" : "none", max: field.maxGroups?.toString() ?? "" });
  return (
    <ChangeDialog
      title={`Edit ${name}`}
      project={project}
      onClose={onClose}
      label="Save"
      ready={!wrongMax(groups.max)}
      change={() =>
        operator(project).PUT("/v1/fields/{on}/{name}/makes-groups", {
          params: { path: { on: "device", name } },
          headers: { "X-IoF-CSRF": csrf },
          body: making(groups),
        })
      }
    >
      <MakingGroups name={name} given={groups} onChange={setGroups} />
      <p className="text-ink-muted">
        {groups.makes === "each"
          ? "A group is made at the check-in that brings a value with no group. One a group IoF did not make already has the name of, or one past the limit, makes none."
          : field.makesGroups
            ? "The groups the field made stay, as ordinary groups whose conditions can change."
            : "IoF makes no group from the field's values."}
      </p>
    </ChangeDialog>
  );
}

/** Gives a field whose values operators set the values it may take, changes them, or takes
 * them off (design/fields.md, "Choices"). The server refuses a list that leaves out a value
 * set already, naming each. */
export function SetChoices({ field, project, csrf, onClose }: Context & { field: Field }) {
  const { on, name } = field;
  const [choices, setChoices] = useState<string[]>(field.choices ?? []);
  const before = field.choices ?? [];
  const changes = choices.length !== before.length || choices.some((choice, at) => choice !== before[at]);
  return (
    <ChangeDialog
      title={`Edit ${name}`}
      project={project}
      onClose={onClose}
      label="Save"
      ready={changes}
      change={() =>
        operator(project).PUT("/v1/fields/{on}/{name}/choices", {
          params: { path: { on, name } },
          headers: { "X-IoF-CSRF": csrf },
          body: { choices },
        })
      }
    >
      <ChoiceList
        choices={choices}
        onChange={setChoices}
        example={on === "device" ? "oslo" : "pending"}
        note={
          choices.length
            ? `A value of the field is one of these, in this order. Each ${on} that has another value must be changed first.`
            : "The field takes any text."
        }
      />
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
      change={() =>
        operator(project).DELETE("/v1/fields/{on}/{name}", { params: { path: { on, name } }, headers: { "X-IoF-CSRF": csrf } })
      }
    >
      <p>
        Deletes the {on} field and its value on every {on} that has one.
        {on === "device" && " A field that defines a group can't be deleted."}
      </p>
    </ChangeDialog>
  );
}
