/** What a change reaches, in words, as the preview of it answers. */
import type { components } from "../api/schema";
import { count, devicesWord } from "../lib/count.ts";

export type Preview = components["schemas"]["Preview"];

/** Those a change is about, for a person who may not count them. */
const WHO = {
  all_devices: "every device",
  group: "every device in the group",
  device: "the device",
  reverted: "every device that reverted it",
} as const;

export function reaches({ reach, devices }: Preview): string {
  if (devices === undefined) return `Reaches ${WHO[reach]} at its next check-in.`;
  if (devices === 0) return "Reaches no devices.";
  return `Reaches ${count(devices)} ${devicesWord(devices)} at ${devices === 1 ? "its" : "their"} next check-in.`;
}

/** How many of those a share of `percent` takes in, which a frozen flag's devices do not see
 * until it is unfrozen. */
export function takesIn(preview: Preview, percent: number, frozen = false): string {
  const { devices } = preview;
  if (devices === undefined) return frozen ? "" : reaches(preview);
  const within = preview.in ?? (percent >= 100 ? devices : 0);
  return `Takes in ${count(within)} of ${count(devices)} ${devicesWord(devices)}${frozen ? "" : " at their next check-in"}.`;
}

/** The share typed, a whole number from 0 to 100, or nothing while it is none. */
export function shareTyped(typed: string): number | undefined {
  const percent = Number(typed);
  return typed.trim() !== "" && Number.isInteger(percent) && percent >= 0 && percent <= 100 ? percent : undefined;
}
