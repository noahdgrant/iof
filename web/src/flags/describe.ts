/** A flag's settings in words. */
import type { components } from "../api/schema";

export type Flag = components["schemas"]["FlagDetail"];

type Rollout = { in: number; devices: number } | null | undefined;

const off = (value: string) => value === "off" || value === "0%";

/** The targets whose settings turn the flag on, and those whose settings turn it off.
 * A killed or retired flag is on for none, whatever is set. */
function targets({ state, killed, settings, rollouts }: Flag) {
  const on: string[] = [];
  const except: string[] = [];
  if (killed || state === "retired") return { on, except };
  /** A target's name, with its percentage and, where the person may count, how many of
   * its devices are in. */
  const add = (name: string, value: string, rollout?: Rollout) => {
    if (off(value)) except.push(name);
    else if (value === "on") on.push(name);
    else on.push(`${name}: ${value}${rollout ? ` (${rollout.in} of ${rollout.devices} in)` : ""}`);
  };
  if (settings.all_devices !== null) add("All devices", settings.all_devices, rollouts?.all_devices);
  for (const [group, value] of Object.entries(settings.groups)) {
    add(`Group ${group}`, value, rollouts?.groups[group]);
  }
  for (const [device, value] of Object.entries(settings.devices)) add(`Device ${device}`, value);
  return { on, except };
}

/** Whether a setting turns the flag on for any target. */
export const isOn = (flag: Flag) => targets(flag).on.length > 0;

/** Who the flag is on for, in one line. */
export function onFor(flag: Flag): string {
  const { on, except } = targets(flag);
  if (on.length === 0) return "No devices";
  return except.length === 0 ? on.join(", ") : `${on.join(", ")}; except ${except.join(", ")}`;
}
