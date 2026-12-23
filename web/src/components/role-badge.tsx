/** A role as a badge, one colour for each, wherever a role is shown (design/ui.md, "The look"). */
import type { Role } from "../api/client.ts";
import { roleWords } from "../lib/person.ts";
import { Badge, type Kind } from "./ui/badge.tsx";

const KINDS: Record<Role, Kind> = { viewer: "info", editor: "good", project_admin: "warn" };

/** `role`, or a system admin as one; no role, and what `children` names in its place, such as
 * a connector key, are neutral. */
export function RoleBadge({ role, systemAdmin = false, children }: { role: Role | null; systemAdmin?: boolean; children?: string }) {
  const kind = systemAdmin ? "strong" : role === null ? "neutral" : KINDS[role];
  return <Badge kind={kind}>{children ?? (systemAdmin ? "System admin" : roleWords(role))}</Badge>;
}
