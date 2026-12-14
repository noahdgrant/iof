/** A change log entry about a flag, in words. */
import type { components } from "../api/schema";
import { moved } from "./lifecycle.ts";

export type Entry = components["schemas"]["LogEntry"];

interface Detail {
  scope?: "all" | "group" | "device";
  value?: string;
  group?: string;
  device?: string | null;
  retried?: number;
  settings_cleared?: number;
  state?: string;
  from?: string;
  kind?: string;
  id?: number;
  firmware?: unknown[];
  hardware?: unknown[];
}

/** What the entry did, to follow the name of who did it. `owner` names an owner by kind and ID. */
export function did({ action, detail }: Entry, owner: (kind: string, id: number) => string | undefined): string {
  const given = detail as Detail;
  const target =
    given.scope === "group" ? `group ${given.group}` : given.scope === "device" ? `device ${given.device}` : "all devices";
  switch (action) {
    case "create_flag":
      return "created the flag";
    case "delete_flag":
      return "deleted the flag";
    case "set_setting":
      if (given.value === "unset") return `cleared the setting for ${target}`;
      if (given.value === "on" || given.value === "off") return `turned it ${given.value} for ${target}`;
      return `set it to ${given.value} of ${target}`;
    case "kill":
      return "disabled the flag";
    case "lift_kill":
      return given.settings_cleared ? "enabled the flag, which cleared its settings" : "enabled the flag";
    case "retry": {
      const on = given.device ? given.device : `${given.retried} ${given.retried === 1 ? "device" : "devices"}`;
      return `retried it on ${on}`;
    }
    case "set_limits":
      return given.firmware?.length || given.hardware?.length ? "changed the limits" : "removed the limits";
    case "add_owner":
    case "remove_owner": {
      const named = owner(given.kind ?? "", given.id ?? 0) ?? `${given.kind} ${given.id}`;
      return action === "add_owner" ? `added the owner ${named}` : `removed the owner ${named}`;
    }
    case "import":
      return "imported a file that changed the flag";
    case "set_flag_fields":
      return "changed its fields";
    default:
      // A state change and what a plugin does have no words of their own here.
      return given.state ? moved(given.from, given.state) : action.replaceAll("_", " ");
  }
}
