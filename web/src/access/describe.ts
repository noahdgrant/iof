/** What a person or a key may do in the project: its level (design/roles.md), in words. */
import type { Level } from "../api/client.ts";
import type { components } from "../api/schema";
import { levelWords } from "../lib/person.ts";

export type Person = components["schemas"]["Person"];
export type Key = components["schemas"]["Key"];

/** What both are given. */
export type Holder = { level: Level | null; system_admin?: boolean };

/** The levels a project gives, from the least to the most, with what each may do. A system
 * admin is not one of them: it is a person's own setting, made by a system admin. */
export const LEVELS: Record<Level, { says: string }> = {
  viewer: { says: "Reads the flags, devices, groups, fields and change log." },
  member: { says: "Also creates flags, and changes those they or one of their teams own." },
  project_admin: { says: "Does everything in the project: every flag, groups, devices, standards, people and keys." },
};

/** Its level, or what stands in for one. */
export function shownLevel(holder: Holder & { kind?: Key["kind"] }): string {
  if (holder.system_admin) return "System admin";
  if (holder.kind === "connector") return "Connector";
  return levelWords(holder.level);
}
