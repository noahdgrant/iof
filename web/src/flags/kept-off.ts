/** What keeps the devices a move turns on off now, or those it turns off off after it, in a
 * sentence (IOF-266, design/lifecycle.md#warnings-before-a-move). */
import type { components } from "../api/schema";
import { count, devicesWord } from "../lib/count.ts";

export type KeptOff = components["schemas"]["KeptOff"];

/** `a`, `a and b`, `a, b and c`. */
const listed = (items: string[]) => (items.length < 2 ? items.join("") : `${items.slice(0, -1).join(", ")} and ${items.at(-1)}`);

/** What keeps some of the devices off, or `undefined` for the flag's closing or freeze, which
 * the move names already. */
function clause(kept: KeptOff): string | undefined {
  const n = count(kept.devices);
  switch (kept.by) {
    case "standing":
      return `${n} that the standing exclusion ${kept.group} holds`;
    case "group":
      return `${n} that ${kept.group}'s ${kept.setting} leaves out`;
    case "device":
      return `${n} by ${kept.devices === 1 ? "its" : "their"} own setting`;
    case "missing_field":
      return `${n} with no value for a field that must be known`;
    case "all_devices":
      return `${n} by the setting for all devices`;
    case "no_setting":
      return `${n} with no setting`;
    case "not_offered":
      return `${n} its limits, disabling or a revert keep off`;
    case "dropped":
    case "frozen":
      return undefined;
  }
}

/** "Turns it on for 93 devices, including 41 in vip-devices and 22 in protected-channels, which
 * are set off." The groups set off are named together, where the largest of them comes, and
 * each other reason in its place, as the server lists them, the most devices first. A device two
 * groups keep off is counted in each. */
export function keptOff(turns: "on" | "off", devices: number, kept: KeptOff[]): string | undefined {
  const setOff = (one: KeptOff) => one.by === "group" && one.setting === "off";
  const off = kept.filter(setOff);
  const clauses: string[] = [];
  for (const one of kept) {
    if (!setOff(one)) {
      const told = clause(one);
      if (told) clauses.push(told);
    } else if (one === off[0]) {
      const named = listed(off.map((group) => `${count(group.devices)} in ${group.group}`));
      clauses.push(`${named}, which ${off.length === 1 ? "is" : "are"} set off`);
    }
  }
  if (clauses.length === 0) return undefined;
  const including = clauses.length === 1 ? clauses[0] : `${clauses.slice(0, -1).join(", ")}, and ${clauses.at(-1)}`;
  return `Turns it ${turns} for ${count(devices)} ${devicesWord(devices)}, including ${including}.`;
}

/** The standing exclusions that keep a flag off on devices that declare it, as its status
 * counts them: "4 devices in lab-rigs and 2 in returns". */
export function heldOff(standing: KeptOff[] | undefined): string | undefined {
  if (!standing || standing.length === 0) return undefined;
  const parts = standing.map(({ group, devices }, at) =>
    at === 0 ? `${count(devices)} ${devicesWord(devices)} in ${group}` : `${count(devices)} in ${group}`,
  );
  return parts.length < 2 ? parts[0] : `${parts.slice(0, -1).join(", ")} and ${parts.at(-1)}`;
}
