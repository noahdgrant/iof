/** What a person or a key may do in the project: its role (design/roles.md), in words. */
import type { Role } from "../api/client.ts";
import type { components } from "../api/schema";
import { roleWords } from "../lib/person.ts";

export type Person = components["schemas"]["Person"];
export type Key = components["schemas"]["Key"];

/** What both are given. */
export type Holder = { role: Role | null; system_admin?: boolean };

/** The roles a project gives, from the least to the most, with what each may do. A system
 * admin is not one of them: it is a person's own setting, made by a system admin. */
export const ROLES: Record<Role, { says: string }> = {
  viewer: { says: "Reads the flags, devices, groups, fields and history." },
  editor: { says: "Also creates flags, and changes those they or one of their teams own." },
  project_admin: { says: "Does everything in the project: every flag, groups, devices, standards, people and keys." },
};

/** Its role, or what stands in for one. */
export function shownRole(holder: Holder & { kind?: Key["kind"] }): string {
  if (holder.system_admin) return "System admin";
  if (holder.kind === "connector") return "Connector";
  return roleWords(holder.role);
}
