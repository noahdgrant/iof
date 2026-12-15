import { useState } from "react";

import { operator } from "../api/client.ts";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { Choice, field as box, Labelled } from "../components/form.tsx";
import type { Field } from "./fields.ts";

export function CreateField({ project, csrf, onClose }: Context) {
  const [typed, setTyped] = useState("");
  const [on, setOn] = useState<Field["on"]>("device");
  const [holds, setHolds] = useState<"text" | "version">("text");
  const [setBy, setSetBy] = useState<"operators" | "device" | "connector">("operators");
  // A field the connector sets has no default: either answer is wrong for some fields.
  const [known, setKnown] = useState<"optional" | "required" | undefined>("optional");
  const name = typed.trim();
  const device = on === "device";
  const connector = device && setBy === "connector";
  const pickSetBy = (picked: typeof setBy) => {
    setSetBy(picked);
    setKnown(picked === "connector" ? undefined : (known ?? "optional"));
  };
  return (
    <ChangeDialog
      title="Create field"
      project={project}
      onClose={onClose}
      label="Create"
      ready={name !== "" && (!connector || known !== undefined)}
      change={() =>
        operator(project).POST("/v1/fields", {
          headers: { "X-IoF-CSRF": csrf },
          body: {
            on,
            name,
            version: device && holds === "version",
            reported: device && setBy === "device",
            connector,
            must_be_known: device && known === "required",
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
          <Choice label="Set by" value={setBy} onPick={pickSetBy} options={{ operators: "Operators", device: "The device", connector: "The connector, at each check-in" }} />
          <Choice label="A device with no value" value={known} onPick={setKnown} options={{ optional: "Is left out of the field's groups", required: "Also gets off what those groups turn off: the field must be known" }} />
        </>
      )}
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
