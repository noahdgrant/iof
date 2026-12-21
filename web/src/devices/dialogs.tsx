/** The changes to a device. Each takes the device's ID typed in where the page names none:
 * a person may change a device they may not read, and one can be in a group or have a
 * setting and never have checked in. */
import { useNavigate } from "@tanstack/react-router";
import { useState, type ReactNode } from "react";

import { operator } from "../api/client.ts";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { choicesOn } from "../fields/fields.ts";
import { FieldValue } from "../fields/value.tsx";
import { useFields } from "../lib/reads.ts";
import { setByOperators, type Device } from "./describe.ts";

/** The device's ID: the page's, or one typed in the box to show. */
function useDeviceId(device: Device | undefined): { id: string; box: ReactNode } {
  const [typed, setTyped] = useState("");
  if (device) return { id: device.id, box: null };
  return {
    id: typed.trim(),
    box: (
      <Labelled label="Device ID">
        <input
          data-start
          required
          autoComplete="off"
          spellCheck={false}
          className={`${field} font-mono`}
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
        />
      </Labelled>
    ),
  };
}

/** Removes a device. From its own page, the list takes the page's place. */
export function RemoveDevice({ device, project, csrf, onClose }: Context & { device?: Device }) {
  const { id, box } = useDeviceId(device);
  const navigate = useNavigate();
  const own = device?.flags.filter((flag) => flag.level === "device").map((flag) => flag.name) ?? [];
  return (
    <ChangeDialog
      title={device ? `Delete ${device.id}` : "Delete a device"}
      project={project}
      onClose={onClose}
      label="Delete"
      danger
      ready={id !== ""}
      change={() => operator(project).DELETE("/v1/devices/{id}", { params: { path: { id } }, headers: { "X-IoF-CSRF": csrf } })}
      goTo={device && (() => navigate({ to: "/devices", search: { project } }))}
    >
      {box}
      <p>Removes its record, its own flag settings and its place in every group that lists it. If it checks in again, it is a new device.</p>
      {own.length > 0 && <p className="mt-2 text-warn">It has its own setting for {own.join(", ")}. Without it, the flag's other rules decide.</p>}
    </ChangeDialog>
  );
}

export function RequestReport({ device, project, csrf, onClose }: Context & { device?: Device }) {
  const { id, box } = useDeviceId(device);
  return (
    <ChangeDialog
      title={device ? `Request a full report from ${device.id}` : "Request a full report"}
      project={project}
      onClose={onClose}
      label="Request"
      ready={id !== ""}
      change={() => operator(project).POST("/v1/devices/{id}/report-requests", { params: { path: { id } }, headers: { "X-IoF-CSRF": csrf } })}
    >
      {box}
      <p>The device is asked at its next check-in for everything it knows: its versions, its keys and the state of every flag.</p>
    </ChangeDialog>
  );
}

/** Sets the fields' values an operator sets. Those a device reports are left out, since the
 * server refuses them and keeps them as they are. */
export function SetDeviceFields({ device, project, csrf, onClose }: Context & { device?: Device }) {
  const { id, box } = useDeviceId(device);
  const [given, setGiven] = useState<Record<string, string>>(device ? setByOperators(device) : {});
  const defined = useFields(project);
  const names = defined.data?.device.filter(
    (name) => !defined.data.reported?.includes(name) && !defined.data.connector?.includes(name) && !defined.data.plugin?.includes(name),
  );
  const fields = Object.fromEntries((names ?? []).flatMap((name) => (given[name] ? [[name, given[name]]] : [])));
  return (
    <ChangeDialog
      title={device ? `Set the fields of ${device.id}` : "Set a device's fields"}
      project={project}
      onClose={onClose}
      label="Save"
      ready={id !== "" && names !== undefined && names.length > 0}
      refused={defined.error?.message}
      change={() =>
        operator(project).PUT("/v1/devices/{id}/fields", {
          params: { path: { id } },
          headers: { "X-IoF-CSRF": csrf },
          body: { fields },
        })
      }
    >
      <p className="mb-3 text-ink-muted">
        {device ? "A field left empty has no value." : "These replace every value set on the device. A field left empty has no value."} The values decide which
        groups defined by fields hold it.
      </p>
      {box}
      {names?.length === 0 && <p>The project has no device fields that operators set.</p>}
      {names?.map((name, at) => (
        <Labelled key={name} label={name}>
          <FieldValue
            data-start={(device && at === 0) || undefined}
            value={given[name] ?? ""}
            choices={choicesOn(defined.data, "device")[name]}
            onChange={(value) => setGiven({ ...given, [name]: value })}
          />
        </Labelled>
      ))}
    </ChangeDialog>
  );
}
