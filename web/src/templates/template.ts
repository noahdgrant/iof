/** A flag template as the API has it, in words, and as the parts of its form
 * (design/templates.md). */
import type { components } from "../api/schema";
import { count, devicesWord } from "../lib/count.ts";
import { limited, limitWords, type Limits } from "../flags/limits.ts";

export type Template = components["schemas"]["FlagTemplate"];
export type Parts = components["schemas"]["FlagTemplateParts"];
export type Owner = Template["owners"][number];
type Effect = components["schemas"]["FlagEffect"];

/** A setting as the form holds it: none, on, off, or a share typed in percent. */
export interface Serve {
  serve: "none" | "on" | "off" | "percent";
  share: string;
}

export const NO_SETTING: Serve = { serve: "none", share: "10" };

export function serveOf(value: string | null | undefined): Serve {
  if (value === "on" || value === "off") return { serve: value, share: "10" };
  if (value?.endsWith("%")) return { serve: "percent", share: value.slice(0, -1) };
  return NO_SETTING;
}

/** The setting the form says, nothing for none, or `undefined` while its share is not a whole
 * number from 0 to 100. */
export function valueOf({ serve, share }: Serve): string | null | undefined {
  if (serve === "none") return null;
  if (serve !== "percent") return serve;
  const percent = Number(share);
  const whole = share.trim() !== "" && Number.isInteger(percent) && percent >= 0 && percent <= 100;
  return whole ? `${percent}%` : undefined;
}

/** What a template gives a new flag, part by part, in a few words each. */
export function gives(template: Template): string[] {
  const { description, limits, owners, fields, settings } = template;
  const said: string[] = [];
  if (description) said.push(`Description: ${description}`);
  if (limited(limits)) said.push(`Limits: ${limitsWords(limits)}`);
  if (owners.length > 0) said.push(`Owners: ${owners.map(ownerWords).join(", ")}`);
  const values = Object.entries(fields ?? {});
  if (values.length > 0) said.push(`Fields: ${values.map(([name, value]) => `${name} ${value}`).join(", ")}`);
  const all = settings.all_devices;
  if (all) said.push(`All devices: ${all}`);
  for (const [group, value] of Object.entries(settings.groups ?? {})) said.push(`Group ${group}: ${value}`);
  return said;
}

/** An owner by name, or by kind and ID once it is gone. */
export const ownerWords = ({ kind, id, name }: Owner) => name || `${kind} ${id}, which is gone`;

function limitsWords({ firmware = [], hardware = [] }: Limits): string {
  const parts = [];
  if (firmware.length > 0) parts.push(`firmware ${firmware.map(limitWords).join(", ")}`);
  if (hardware.length > 0) parts.push(`hardware ${hardware.join(", ")}`);
  return parts.join("; ");
}

/** Whether the template turns a new flag on for any device, so that decision hooks are asked
 * before the flag is made. */
export function turnsOn({ settings }: Template): boolean {
  const values = [settings.all_devices, ...Object.values(settings.groups ?? {})];
  return values.some((value) => value === "on" || (value?.endsWith("%") === true && value !== "0%"));
}

/** What creating the flag does to devices, as the template's preview counts it: of the devices
 * whose firmware has declared the flag so far, since no other runs it. */
export function creates(effect: Effect | undefined): string {
  if (effect === undefined) return "How many devices it turns on for is shown to those who may read devices.";
  const on = effect.turns_on;
  if (on === 0) return "Turns it on for none of the devices that have declared it so far.";
  return `Turns it on for ${count(on)} ${devicesWord(on)} that ${on === 1 ? "has" : "have"} declared it so far, at ${on === 1 ? "its" : "their"} next check-in.`;
}
