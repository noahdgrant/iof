/** Who is signed in and what their level lets them do in a project (design/roles.md). A page
 * offers only what this allows, and the server checks each change again. */
import { useQuery } from "@tanstack/react-query";

import { readSession, type Level, type Session } from "../api/client.ts";

export const useSession = (project: string | undefined) =>
  useQuery({ queryKey: ["session", project], queryFn: () => readSession(project) });

/** Whether the person's level grants the permission. A member's flag permissions hold only
 * on the flags they own: `mayOnFlag` says whether they hold on one. */
export const may = (session: Session | undefined, permission: string) => session?.permissions.includes(permission) ?? false;

/** Whether they are a project admin here, as a system admin is in every project: who manages
 * what decides every flag's reach, such as groups, webhooks and decision hooks (IOF-240). */
export const admin = (session: Session | undefined) => session?.level === "project_admin";

/** Whether they may make the change the permission names to `flag`: a member changes only
 * the flags they or one of their teams own, and nothing on another's. */
export const mayOnFlag = (session: Session | undefined, permission: string, flag: { owned?: boolean }) =>
  may(session, permission) && (session?.level !== "member" || flag.owned === true);

const LEVELS: Record<Level, string> = { viewer: "Viewer", member: "Member", project_admin: "Project admin" };

/** A level in words, as a list or a form shows it. */
export const levelWords = (level: Level | null) => (level === null ? "No level" : LEVELS[level]);

/** Who the person is here: a system admin as one, or else their level in the project. */
export const standing = ({ system_admin, level }: Session): string => (system_admin ? "system admin" : levelWords(level).toLowerCase());
