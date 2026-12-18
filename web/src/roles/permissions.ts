/** The permissions a role is made of, in words. The API's names stay beside them, since a
 * refusal and `iof` say those. */
import type { components } from "../api/schema";

export type Permission = components["schemas"]["Permission"];

const WORDS: Record<Permission, string> = {
  "devices.read": "See devices and groups",
  "change-log.read": "See the change log",
  "flags.create": "Create flags, and set their fields",
  "flags.close": "Close and reopen flags",
  "flags.delete": "Delete flags",
  "flags.limits": "Set a flag's firmware and hardware limits",
  "flags.set": "Set a flag for a group or a device",
  "flags.set-all": "Set a flag for all devices",
  "flags.disable": "Disable and enable flags",
  "flags.retry": "Retry a flag on devices that reverted it",
  "flags.owners": "Change a flag's owners",
  "groups.manage": "Create groups, and set what they hold and devices' fields",
  "devices.remove": "Remove devices",
  "devices.request-report": "Request full reports from devices",
  "keys.manage": "Create, change and revoke keys",
  "people.manage": "Set people's access",
  "roles.manage": "Create, change and delete roles",
  "teams.manage": "Create, change and delete teams",
  "flag-templates.manage": "Create, change and delete flag templates",
  "standing-exclusions.manage": "Add and remove standing exclusions",
};

/** What the permission lets a person do. One of a later server is its own name. */
export const permissionWords = (permission: string): string => (WORDS as Record<string, string>)[permission] ?? permission;

const AREAS: { heading: string; starts: string[] }[] = [
  { heading: "Flags", starts: ["flags."] },
  { heading: "Devices and groups", starts: ["devices.", "groups."] },
  { heading: "Project", starts: [""] },
];

/** The permissions under headings, each once and in the order given. */
export function areas(permissions: Permission[]): { heading: string; permissions: Permission[] }[] {
  const left = new Set(permissions);
  return AREAS.map(({ heading, starts }) => {
    const held = [...left].filter((permission) => starts.some((start) => permission.startsWith(start)));
    held.forEach((permission) => left.delete(permission));
    return { heading, permissions: held };
  }).filter((area) => area.permissions.length > 0);
}
