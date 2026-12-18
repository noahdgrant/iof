/** A project's standing exclusions, the groups every flag of the project is off for, and what
 * adding or removing one does, in words (IOF-400, design/server.md, "Standing exclusions"). */
import type { components } from "../api/schema";
import { keptOff } from "../flags/kept-off.ts";
import { count, devicesWord } from "../lib/count.ts";

export type StandingExclusion = components["schemas"]["StandingExclusion"];
export type StandingPreview = components["schemas"]["StandingExclusionPreview"];
export type StandingChange = "add" | "remove";

const flagsWord = (flags: number) => (flags === 1 ? "flag" : "flags");

/** What the change does to each flag it turns on or off for some device, with what keeps
 * those devices off before or after it, and whether the flag is closed as kept. */
export function previewed({ flags }: StandingPreview, change: StandingChange): { flag: string; says: string; kept: boolean }[] {
  return flags.map(({ flag, effect, closed_as_kept }) => {
    const turns = change === "add" ? "off" : "on";
    const devices = change === "add" ? effect.turns_off : effect.turns_on;
    const why = change === "add" ? effect.kept_off_after : effect.kept_off_now;
    const says = keptOff(turns, devices, why) ?? `Turns it ${turns} for ${count(devices)} ${devicesWord(devices)}.`;
    return { flag, says, kept: closed_as_kept === true };
  });
}

/** How many devices the group holds, and how many flags the change turns off or on for them. */
export function previewSummary({ devices, flags }: StandingPreview, change: StandingChange): string {
  if (devices === 0) {
    return change === "add"
      ? "The group holds no devices, so no flag changes now. A device that joins it gets every flag off."
      : "The group holds no devices, so no flag changes now.";
  }
  const held = `The group holds ${count(devices)} ${devicesWord(devices)}.`;
  if (flags.length === 0) return `${held} No flag changes for ${devices === 1 ? "it" : "them"} now.`;
  const doing = change === "add" ? "Adding it turns" : "Removing it turns";
  const of = devices === 1 ? "for it at its next check-in" : "for some of them at their next check-in";
  return `${held} ${doing} ${count(flags.length)} ${flagsWord(flags.length)} ${change === "add" ? "off" : "on"} ${of}.`;
}

/** The note the preview gives on the flags closed as kept that an addition reaches, after
 * their names. */
export function keptNote({ flags, note }: NonNullable<StandingPreview["closed_as_kept"]>): string {
  const named = flags.length < 2 ? flags.join("") : `${flags.slice(0, -1).join(", ")} and ${flags.at(-1)}`;
  return `${named} ${flags.length === 1 ? "is" : "are"} closed as kept: ${note}${note.endsWith(".") ? "" : "."}`;
}
