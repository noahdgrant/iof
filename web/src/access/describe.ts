/** What a person or a key may do: its role and the two limits on it (design/roles.md), in
 * words and as a form holds it. */
import type { Session } from "../api/client.ts";
import type { components } from "../api/schema";

export type Person = components["schemas"]["Person"];
export type Key = components["schemas"]["Key"];
export type Role = components["schemas"]["RoleDetail"];

/** What both are given. */
export type Holder = Pick<Person, "role" | "groups" | "own_flags" | "install_admin">;

/** Its role, the devices it reaches and the flags it changes. A dash is for what does not apply. */
export function reach(holder: Holder & { kind?: Key["kind"] }): { role: string; devices: string; flags: string } {
  if (holder.install_admin) return { role: "Install admin", devices: "Every device", flags: "Every flag" };
  if (holder.kind === "connector") return { role: "Connector", devices: "Check-ins only", flags: "—" };
  if (holder.role === null) return { role: "No role", devices: "—", flags: "—" };
  return {
    role: holder.role,
    devices: holder.groups ? holder.groups.join(", ") : "Every device",
    flags: holder.own_flags ? "Own flags only" : "Every flag",
  };
}

/** The role's permissions that the person does not hold, without which they may not give it. */
export const lacks = (session: Session, role: Role) => role.permissions.filter((permission) => !session.permissions.includes(permission));

/** A role and its limits as a form holds them. */
export interface Draft {
  role: string;
  /** Whether it is limited to `groups`. */
  limited: boolean;
  groups: string[];
  ownFlags: boolean;
}

/** The form of what `holder` has, within what the person filling it in may give. */
export const draftOf = (session: Session, holder?: Holder): Draft => ({
  role: holder?.role ?? "",
  limited: session.groups !== null || (holder?.groups ?? null) !== null,
  groups: holder?.groups ?? [],
  ownFlags: session.own_flags || (holder?.own_flags ?? false),
});

/** Whether the form is filled in. A limit to no groups is not one the API takes. */
export const whole = ({ role, limited, groups }: Draft) => role !== "" && (!limited || groups.length > 0);

/** The body of `PUT .../access`. */
export const accessOf = ({ role, limited, groups, ownFlags }: Draft) => ({
  role,
  own_flags: ownFlags,
  ...(limited ? { groups } : {}),
});
