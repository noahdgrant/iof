import { useState } from "react";

import { operator } from "../api/client.ts";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { Checked, Choice, field as box, Labelled } from "../components/form.tsx";
import type { Field } from "./fields.ts";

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

export function CreateField({ project, csrf, onClose }: Context) {
  const [typed, setTyped] = useState("");
  const [on, setOn] = useState<Field["on"]>("device");
  const [holds, setHolds] = useState<"text" | "version">("text");
  const [setBy, setSetBy] = useState<"operators" | "device" | "connector" | "plugin">("operators");
  // A field the connector or a plugin sets has no default: either answer is wrong for some fields.
  const [known, setKnown] = useState<"optional" | "required" | undefined>("optional");
  const [groups, setGroups] = useState<Making>({ makes: "none", max: "" });
  const name = typed.trim();
  const device = on === "device";
  const connector = device && setBy === "connector";
  const plugin = device && setBy === "plugin";
  const given = connector || plugin;
  const pickSetBy = (picked: typeof setBy) => {
    setSetBy(picked);
    setKnown(picked === "connector" || picked === "plugin" ? undefined : (known ?? "optional"));
  };
  return (
    <ChangeDialog
      title="Create field"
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
          },
        })
      }
    >
      <Labelled label="Name">
        <input data-start required autoComplete="off" spellCheck={false} className={box} value={typed} onChange={(event) => setTyped(event.target.value)} placeholder="site" />
      </Labelled>
      <Choice label="On" value={on} onPick={setOn} options={{ device: "Devices", flag: "Flags" }} />
      {device && (
        <>
          <Choice label="Holds" value={holds} onPick={setHolds} options={{ text: "Text", version: "A version, which groups can compare" }} />
          <Choice label="Set by" value={setBy} onPick={pickSetBy} options={{ operators: "Operators", device: "The device", connector: "The connector, at each check-in", plugin: "The project's field source, a plugin, at each check-in" }} />
          <Choice label="A device with no value" value={known} onPick={setKnown} options={{ optional: "Is left out of the field's groups", required: "Also gets off what those groups turn off: the field must be known" }} />
          {given && <MakingGroups name={name} given={groups} onChange={setGroups} />}
        </>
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
      title={`Groups of ${name}`}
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

export function RemoveField({ field: { on, name }, project, csrf, onClose }: Context & { field: Field }) {
  return (
    <ChangeDialog
      title={`Remove ${name}`}
      project={project}
      onClose={onClose}
      label="Remove"
      danger
      change={() =>
        operator(project).DELETE("/v1/fields/{on}/{name}", { params: { path: { on, name } }, headers: { "X-IoF-CSRF": csrf } })
      }
    >
      <p>
        Removes the {on} field and its value on every {on} that has one.
        {on === "device" && " A field that defines a group can't be removed."}
      </p>
    </ChangeDialog>
  );
}
