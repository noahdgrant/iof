/** What the Standards page says of a project, part by part (design/ui.md, "Standards";
 * IOF-404): which devices no flag reaches, what a new flag starts with, who approves turning
 * it on, and how it rolls out. */
import type { components } from "../api/schema";
import { count } from "../lib/count.ts";
import type { ScheduleTemplate } from "../schedules/schedule.ts";

export type StandingExclusion = components["schemas"]["StandingExclusion"];
type Rule = "allow" | "deny";

/** A service or plugin asked before a change that can turn a flag on. */
export interface Asker {
  /** The hook's URL, or the plugin's name. */
  name: string;
  /** The hook's ID; none for a plugin. */
  id?: number;
  timeout_ms: number;
  on_no_answer: Rule;
}

/** What the project's decision hooks are asked about, and what they never are: a change that
 * can only move devices toward off (design/decision-hooks.md, "What is asked about"). */
export const ASKED = [
  "Turning a flag on, or raising its percentage, for any target",
  "Widening a flag's limits",
  "Creating a flag from a template whose settings turn devices on",
  "Enabling or retrying a flag",
  "Closing a flag as kept, or reopening one closed as dropped",
  "Unfreezing a flag",
  "Removing a setting or a device, where its devices then get more of the flag",
  "Removing a standing exclusion, or letting a device out of its group",
];

export const NEVER_ASKED = [
  "Turning a flag off, lowering its percentage, or narrowing its limits",
  "Freezing, disabling or deleting a flag, closing it as dropped, or reopening one closed as kept",
  "Adding a standing exclusion",
  "Groups and their devices, except letting one out of a standing exclusion's group",
  "People, keys, roles, teams, webhooks and decision hooks",
];

const plural = (number: number, one: string, many = `${one}s`) => `${count(number)} ${number === 1 ? one : many}`;

/** The hooks a project's admins see, and the plugins granted as one, as one list. */
export function askers(hooks: { id: number; url: string; timeout_ms: number; on_no_answer: Rule }[], plugins: { plugin: string; timeout_ms: number; on_no_answer: Rule }[]): Asker[] {
  return [
    ...hooks.map(({ id, url, timeout_ms, on_no_answer }) => ({ name: url, id, timeout_ms, on_no_answer })),
    ...plugins.map(({ plugin, timeout_ms, on_no_answer }) => ({ name: `The decision hook of the plugin "${plugin}"`, timeout_ms, on_no_answer })),
  ];
}

/** The line under the Approval heading: how many approve changes, where that is known. */
export function approvalLead(asking: Asker[] | undefined): string {
  const never = "Turning a flag off is never held back.";
  if (asking === undefined) return `Decision hooks can approve each change that can turn a flag on. ${never}`;
  if (asking.length === 0) return `Nothing approves changes yet. ${never}`;
  return `${plural(asking.length, "decision hook")} ${asking.length === 1 ? "approves" : "approve"} each change that can turn a flag on. ${never}`;
}

/** The line under the Standing exclusions heading, with the devices they hold in all where
 * the person is shown it. */
export function exclusionsLead(exclusions: number, held: number | undefined): string {
  const lead =
    "Every flag of the project is off for these groups' devices, a flag made later included, before anything else decides: a freeze, a flag closed as kept, a device's own setting, groups and percentages. While one holds a device that declares a flag, that flag can't be closed as kept.";
  return exclusions > 0 && held !== undefined ? `${lead} Together they hold ${plural(held, "device")}.` : lead;
}

/** What the part says with no exclusion: with no group, to create one first in Groups, which
 * is a link between `before` and `after`; with no `after`, there is no link. */
export function exclusionsEmpty(groups: number | undefined): { before: string; after?: string } {
  if (groups === 0) return { before: "No standing exclusions, and no groups yet. Create a group in", after: "of the devices no flag may ever reach, then add it here." };
  return { before: "No standing exclusions. Every flag reaches every device its settings take in. Add a group here to keep every flag off for its devices for good." };
}

/** How many of the project's open flags an exclusion keeps from closing as kept. */
export const keepsOpen = (flags: number) => plural(flags, "flag");

/** The schedule template a flag template's rollout chooses: one the project has, or the
 * name of one deleted since. */
export type Chosen = { scheduleTemplate: ScheduleTemplate; missing?: undefined } | { scheduleTemplate?: undefined; missing: string };

/** For each flag template, the schedule template whose `chosen_in` names it, as the rollout
 * schedules plugin answers it, or one its `missing` names: the page never reads the plugin's
 * attachment itself. */
export function rolloutOf(scheduleTemplates: ScheduleTemplate[], missing: { name: string; chosen_in: string[] }[] = []): Map<string, Chosen> {
  const chosen = new Map<string, Chosen>();
  for (const scheduleTemplate of scheduleTemplates) {
    for (const template of scheduleTemplate.chosen_in ?? []) chosen.set(template, { scheduleTemplate });
  }
  for (const { name, chosen_in } of missing) {
    for (const template of chosen_in) chosen.set(template, { missing: name });
  }
  return chosen;
}

/** The template without the rollout schedules plugin's rollout, which the Rollout column
 * shows beside what it gives. Any other plugin's attachment stays. */
export function withoutRollout<T extends { attachments?: { plugin: string; name: string }[] | null }>(template: T): T {
  const attachments = template.attachments?.filter(({ plugin, name }) => !(plugin === "rollout-schedules" && name === "rollout"));
  return { ...template, attachments };
}

/** A line of what a template gives, as its label and its value. */
export function labelled(line: string): [string, string] {
  const at = line.indexOf(": ");
  return at < 0 ? ["", line] : [line.slice(0, at), line.slice(at + 2)];
}

/** What the strip at the top of the page says, part by part, or `undefined` where no part
 * has anything set up, which leaves each part to say what to do first. A part the person is
 * not shown, or that is not read yet, is `undefined` and counts as nothing set up. */
export interface Set {
  exclusions: { groups: string[]; held: number | undefined } | undefined;
  required: boolean | undefined;
  templates: number | undefined;
  asking: number | undefined;
  scheduleTemplates: number | undefined;
}

export function summary({ exclusions, required, templates, asking, scheduleTemplates }: Set): [string, string][] | undefined {
  const any = (exclusions?.groups.length ?? 0) > 0 || required === true || (templates ?? 0) > 0 || (asking ?? 0) > 0 || (scheduleTemplates ?? 0) > 0;
  if (!any) return undefined;
  const groups = exclusions?.groups ?? [];
  const never =
    groups.length === 0
      ? "No group"
      : exclusions?.held === undefined
        ? groups.join(", ")
        : `${plural(exclusions.held, "device")} in ${groups.join(", ")}`;
  const start = required ? "A template, always" : (templates ?? 0) > 0 ? "A template, if chosen" : "Nothing: no templates";
  const approved = asking === undefined ? "Not shown to you" : asking === 0 ? "No one: changes take effect at once" : plural(asking, "decision hook");
  const strip: [string, string][] = [
    ["Never on", never],
    ["New flags start from", start],
    ["Approved by", approved],
  ];
  if (scheduleTemplates !== undefined) strip.push(["Rolled out by", plural(scheduleTemplates, "schedule template")]);
  return strip;
}

/** A hook's timeout: `5,000 ms`. */
export const timeout = (milliseconds: number) => `${count(milliseconds)} ms`;
