/** A device's state in words. */
import type { components } from "../api/schema";
import type { Kind } from "../components/ui/badge.tsx";

export type Device = components["schemas"]["Device"];
export type DeviceFlag = Device["flags"][number];

const REFUSALS = {
  signature: "no key it holds matches the signature",
  device: "it was made for another device",
  older: "it is older than the one the device holds",
  too_large: "it is too large for the device",
  version: "the device does not read its protocol version",
  malformed: "the device could not read it",
} as const;

/** Why the device refused its latest flag set. */
export const refusalWords = ({ reason }: NonNullable<Device["refusal"]>) => REFUSALS[reason];

export const REVERTS = { reset: "Reset", failure: "Failed its check", lost_contact: "Lost contact" } as const;

export const revertedFlags = (device: Device) => device.flags.filter((flag) => flag.state === "reverted");

/** The worst of what the device reports, as the list's health filter has it. */
export function health(device: Device): { words: string; kind: Kind } {
  if (device.refusal) return { words: "Refused", kind: "crit" };
  if (revertedFlags(device).length > 0) return { words: "Reverted", kind: "crit" };
  return { words: "Healthy", kind: "good" };
}

/** What stands behind the device's health, or what it has yet to apply. */
export function healthDetail(device: Device): string | undefined {
  if (device.refusal) return refusalWords(device.refusal);
  const reverted = revertedFlags(device);
  if (reverted.length > 0) return reverted.map((flag) => flag.name).join(", ");
  const restarts = device.flags.filter((flag) => flag.waiting_for_restart).length;
  if (restarts > 0) return "waiting for a restart";
  const pending = device.flags.filter((flag) => flag.pending).length;
  return pending > 0 ? `${pending} ${pending === 1 ? "change" : "changes"} not applied yet` : undefined;
}

/** What decides: a setting, which may be a percentage that takes the device in or not, or
 * that the flag is closed or frozen. A standing exclusion says which group it is. */
const LEVELS = {
  standing: "A standing exclusion holds it",
  device: "Its own setting",
  group: "The setting of a group it is in",
  all_devices: "The setting for all devices",
  missing_field: "It has no value for a field that must be known",
  closed: "The flag is closed as kept",
  frozen: "The flag is frozen, and the device keeps it",
} as const;

/** Whether the rules turn the flag on for the device, and the one that decides it.
 * `standing` is the standing exclusion that holds the device, as the device's answer names it. */
export function decided({ resolution, level }: DeviceFlag, standing?: string): { on: boolean; why: string } {
  if (level === "standing" && standing !== undefined) return { on: false, why: `The standing exclusion ${standing} holds it` };
  switch (resolution) {
    case "on":
      return { on: true, why: level ? LEVELS[level] : "The flag is on for all devices" };
    case "off":
      if (level === "frozen") return { on: false, why: "The flag is frozen, and the device did not have it" };
      return { on: false, why: level ? LEVELS[level] : "No rule turns it on" };
    case "unsupported":
      return { on: false, why: "Its firmware does not have the flag" };
    case "dropped":
      return { on: false, why: "The flag is closed as dropped" };
    case "disabled":
      return { on: false, why: "The flag is disabled" };
    case "reverted":
      return { on: false, why: "The device reverted it" };
    case "outside_hardware_limits":
      return { on: false, why: "Its hardware is outside the flag's limits" };
    case "outside_firmware_limits":
      return { on: false, why: "Its firmware is outside the flag's limits, or its agent is too old for them" };
  }
}

const STATES = { off: "Off", on_trial: "On trial", confirmed: "Confirmed", reverted: "Reverted" } as const;
const STATE_KINDS = { off: "neutral", on_trial: "warn", confirmed: "good", reverted: "crit" } as const;

/** What the device last reported of the flag, or nothing where it reported none. */
export function reported(flag: DeviceFlag): { words: string; kind: Kind; detail?: string } | undefined {
  if (!flag.state) return undefined;
  const detail =
    flag.state === "reverted" && flag.revert_reason
      ? REVERTS[flag.revert_reason]
      : flag.confirmed_by_condition
        ? "By its condition"
        : undefined;
  return { words: STATES[flag.state], kind: STATE_KINDS[flag.state], detail };
}

/** What the device has yet to do for the flag. */
export function pending(flag: DeviceFlag): string | undefined {
  if (flag.waiting_for_restart) return "Waiting for a restart";
  if (flag.state === "reverted" && flag.retry !== null) return "Retry sent";
  if (!flag.pending) return undefined;
  return decided(flag).on ? "Turns on at its next check-in" : "Turns off at its next check-in";
}

/** The fields' values an operator set, which are those an operator changes. */
export const setByOperators = ({ fields = {}, field_sources = {} }: Device): Record<string, string> =>
  Object.fromEntries(Object.entries(fields).filter(([name]) => (field_sources[name]?.source ?? "operator") === "operator"));
