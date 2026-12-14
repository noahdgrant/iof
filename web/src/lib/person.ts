/** Who is signed in and what they may do in a project. A page offers only what this allows,
 * and the server checks each change again. */
import { useQuery } from "@tanstack/react-query";

import { readSession, type Session } from "../api/client.ts";

export const useSession = (project: string | undefined) =>
  useQuery({ queryKey: ["session", project], queryFn: () => readSession(project) });

/** Whether the person's role has the permission. They may still be limited to groups. */
export const may = (session: Session | undefined, permission: string) => session?.permissions.includes(permission) ?? false;

/** Whether they are one of the project's admins, not limited to groups: who manages what no
 * permission grants, such as webhooks (IOF-240). */
export const admin = (session: Session | undefined) => session?.role === "admin" && session.groups === null;

/** Whether they have it for every device, which a person limited to groups does not. */
export const mayEverywhere = (session: Session | undefined, permission: string) =>
  session?.groups === null && may(session, permission);

/** Whether they have it limited neither to groups nor to their own flags, which what could
 * widen a person's own reach needs. */
export const mayUnlimited = (session: Session | undefined, permission: string) =>
  mayEverywhere(session, permission) && !session?.own_flags;
