/** What a change does to devices, in words, as the preview of it answers. */
import type { components } from "../api/schema";
import { count, devicesWord } from "../lib/count.ts";

export type Preview = components["schemas"]["Preview"];
export type Picked = components["schemas"]["Rollout"];

/** Those a change is about, for a person who may not count them. */
const WHO = {
  all_devices: "every device",
  group: "every device in the group",
  device: "the device",
  reverted: "every device that reverted it",
} as const;

const devices = (number: number) => `${count(number)} ${devicesWord(number)}`;

/** How many devices a change turns the flag on and off for at their next check-in, the
 * devices whose flag changes rather than those of its target. */
export function does({ reach, effect }: Preview): string {
  if (effect === undefined) return `Reaches ${WHO[reach]} at its next check-in. How many it turns on and off is shown to those who may read devices.`;
  const { turns_on: on, turns_off: off } = effect;
  if (on === 0 && off === 0) return "No device changes at its next check-in.";
  const when = on + off === 1 ? "at its next check-in" : "at their next check-in";
  if (off === 0) return `Turns it on for ${devices(on)} and off for none ${when}.`;
  if (on === 0) return `Turns it off for ${devices(off)} and on for none ${when}.`;
  return `Turns it on for ${devices(on)} and off for ${devices(off)} ${when}.`;
}

/** What a retry does: those that reverted the flag take it on trial again. */
export function retries({ reach, devices: reverted }: Preview): string {
  if (reverted === undefined) return `Reaches ${WHO[reach]} at its next check-in.`;
  if (reverted === 0) return "No device reverted it, so this retries none.";
  return `Turns it on trial again for ${devices(reverted)} at ${reverted === 1 ? "its" : "their"} next check-in.`;
}

/** What a percentage picks: an exact number of the devices IoF knows now, and only about
 * the share of those to come, since each device's place comes from a hash of its ID. Of all
 * devices it picks among those no group or device setting decides for. 0% and 100% are
 * exact. */
export function picks({ in: taken, devices: of }: Picked, percent: number, group: boolean): string {
  const among = group ? `${devicesWord(of)} in the group` : `remaining ${devicesWord(of)}`;
  const later =
    percent >= 100
      ? "Every device that checks in later gets it."
      : percent <= 0
        ? "No device that checks in later gets it."
        : `About ${percent}% of devices that check in later get it.`;
  return `Picks ${count(taken)} of the ${count(of)} ${among} IoF knows now. ${later}`;
}

/** A share as it is: about the share for those to come, but 0% and 100%, which are exact. */
export const shareWords = (percent: number) => (percent > 0 && percent < 100 ? `about ${percent}%` : `${percent}%`);

/** What a percentage picks, short enough for a table's cell: "about 25%, picks 1 of 4
 * remaining IoF knows now". */
export function picksShort(picked: Picked | undefined, percent: number, group: boolean): string {
  if (picked === undefined) return shareWords(percent);
  return `${shareWords(percent)}, picks ${count(picked.in)} of ${count(picked.devices)} ${group ? "in the group" : "remaining"} IoF knows now`;
}

/** The share typed, a whole number from 0 to 100, or nothing while it is none. */
export function shareTyped(typed: string): number | undefined {
  const percent = Number(typed);
  return typed.trim() !== "" && Number.isInteger(percent) && percent >= 0 && percent <= 100 ? percent : undefined;
}
