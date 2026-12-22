/** Who is signed in and what their role lets them do in a project (design/roles.md). A page
 * offers only what this allows, and the server checks each change again. */
import { useQuery } from "@tanstack/react-query";

import { readSession, type Role, type Session } from "../api/client.ts";

export const useSession = (project: string | undefined) => useQuery({ queryKey: ["session", project], queryFn: () => readSession(project) });

/** Whether the person's role grants the permission. An editor's flag permissions hold only
 * on the flags they own: `mayOnFlag` says whether they hold on one. */
export const may = (session: Session | undefined, permission: string) => session?.permissions.includes(permission) ?? false;

/** Whether they are a project admin here, as a system admin is in every project: who manages
 * what decides every flag's reach, such as groups, webhooks and decision hooks (IOF-240). */
export const admin = (session: Session | undefined) => session?.role === "project_admin";

/** Whether they may make the change the permission names to `flag`: an editor changes only
 * the flags they or one of their teams own, and nothing on another's. */
export const mayOnFlag = (session: Session | undefined, permission: string, flag: { owned?: boolean }) =>
  may(session, permission) && (session?.role !== "editor" || flag.owned === true);

const ROLES: Record<Role, string> = { viewer: "Viewer", editor: "Editor", project_admin: "Project admin" };

/** A role in words, as a list or a form shows it. */
export const roleWords = (role: Role | null) => (role === null ? "No role" : ROLES[role]);

/** Who the person is here: a system admin as one, or else their role in the project. */
export const standing = ({ system_admin, role }: Session): string => (system_admin ? "system admin" : roleWords(role).toLowerCase());
