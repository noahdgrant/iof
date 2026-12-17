/** A flag's settings in words. */
import { hashKey } from "@tanstack/react-query";

import type { components } from "../api/schema";
import { olderGets } from "./lifecycle.ts";
import { picksShort } from "./reach.ts";

export type Flag = components["schemas"]["FlagDetail"];

type Rollout = { in: number; devices: number } | null | undefined;

/** Who a frozen flag is on for. */
const KEPT = "Only devices that had it";

const off = (value: string) => value === "off" || value === "0%";

/** A group at 0% turns the flag on for none of its devices, and leaves them to their other
 * groups (IOF-57), so it is no exception the way off is. */
const zero = (value: string | undefined) => value === "0%";

/** The targets whose settings turn the flag on, and those whose settings turn it off.
 * A disabled flag, or one closed as dropped, is on for none, one closed as kept is on for
 * all, and a frozen one for the devices that had it, whatever is set. */
function targets({ state, disabled, frozen, settings, rollouts }: Flag) {
  const on: string[] = [];
  const except: string[] = [];
  /** Groups at 0%, which turn it on for none. */
  const none: string[] = [];
  if (disabled || state === "dropped") return { on, except, none };
  if (state === "kept") return { on: ["All devices"], except, none };
  if (frozen) return { on: [KEPT], except, none };
  /** A target's name, with its percentage and, where the person may count, how many of
   * the devices IoF knows now it picks. */
  const add = (name: string, value: string, rollout: Rollout, group: boolean) => {
    if (group && zero(value)) none.push(`${name}: ${picksShort(rollout ?? undefined, 0, group)}`);
    else if (off(value)) except.push(name);
    else if (value === "on") on.push(name);
    else on.push(`${name}: ${picksShort(rollout ?? undefined, Number(value.slice(0, -1)), group)}`);
  };
  if (settings.all_devices !== null) add("All devices", settings.all_devices, rollouts?.all_devices, false);
  for (const [group, value] of Object.entries(settings.groups)) {
    add(`Group ${group}`, value, rollouts?.groups[group], true);
  }
  for (const [device, value] of Object.entries(settings.devices)) add(`Device ${device}`, value, undefined, false);
  return { on, except, none };
}

export type Status = "Disabled" | "Frozen" | "On" | "Rolling out" | "Off";

/** Where the flag stands, in one word. */
export function status(flag: Flag): Status {
  if (flag.disabled) return "Disabled";
  if (flag.frozen) return "Frozen";
  if (targets(flag).on.length === 0) return "Off";
  return flag.state === "kept" || flag.settings.all_devices === "on" ? "On" : "Rolling out";
}

/** Whether what decides a flag on its devices is the same in two reads of it. */
export function sameRules(one: Flag, other: Flag): boolean {
  const rules = ({ state, disabled, frozen, limits, settings }: Flag) =>
    hashKey([state, Boolean(disabled), Boolean(frozen), limits, settings]);
  return rules(one) === rules(other);
}

/** Whether the flag is finished rolling out: its settings turn it on for every device, and
 * every device that has it on has confirmed it. It is then ready to close. How many confirmed
 * it does not tell: a device the rules now turn off counts there until it reports again. */
export function rolledOut(
  flag: Flag,
  counts: { on_for: number; on_trial: number; not_yet_reported: number; reverted: { devices: number } } | undefined,
): boolean {
  if (!counts || flag.disabled || flag.frozen || flag.state !== "active") return false;
  const { all_devices: all, groups, devices } = flag.settings;
  const full = (value: string | null) => value === "on" || value === "100%";
  if (!full(all) || ![...Object.values(groups), ...Object.values(devices)].every(full)) return false;
  return counts.on_for > 0 && counts.on_trial === 0 && counts.not_yet_reported === 0 && counts.reverted.devices === 0;
}

/** Who the flag reaches, short enough for a table's cell. A closed flag's settings are
 * unused, so it says what older firmware gets. */
export function targeting(flag: Flag): string {
  if (flag.state !== "active") return olderGets(flag.state, Boolean(flag.disabled));
  if (flag.disabled) return "Off everywhere";
  if (flag.frozen) return KEPT;
  const { all_devices: all, groups, devices } = flag.settings;
  const without = Object.keys(groups).filter((group) => off(groups[group]!) && !zero(groups[group]));
  const except = without.length ? `, not ${without.join(", ")}` : "";
  const atZero = Object.keys(groups)
    .filter((group) => zero(groups[group]))
    .map((group) => `${group} at 0%`);
  if (all === "on") return `All devices${atZero.map((group) => `, ${group}`).join("")}${except}`;
  const parts: string[] = [];
  if (all && !off(all)) parts.push(`${all} of devices`);
  const named = Object.keys(groups).filter((group) => !off(groups[group]!));
  if (named.length || atZero.length) parts.push([...named, ...atZero].join(", "));
  const single = Object.values(devices).filter((value) => !off(value)).length;
  if (single) parts.push(`${single} ${single === 1 ? "device" : "devices"}`);
  return parts.length ? `${parts.join(" + ")}${except}` : "No devices";
}

/** Whether a setting turns the flag on for any target. */
export const isOn = (flag: Flag) => targets(flag).on.length > 0;

/** Who the flag is on for, in one line. */
export function onFor(flag: Flag): string {
  const { on, except, none } = targets(flag);
  if (on.length === 0) return "No devices";
  const listed = [...on, ...none].join(", ");
  return except.length === 0 ? listed : `${listed}; except ${except.join(", ")}`;
}
