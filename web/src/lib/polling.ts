/** How often a visible page reads what it shows again (design/ui.md, "Keeping pages
 * current"). main.tsx gives it to every query, so a page asks for nothing. A query that is
 * to be read once says `refetchInterval: false`. It rests while the tab is hidden. */
import type { QueryClient } from "@tanstack/react-query";

import type { Session } from "../api/client.ts";

/** The longest a browser's timer waits. It runs one that is to wait longer at once. */
const LONGEST_MS = 2 ** 31 - 1;

/** What the server's configuration says, which each answer about the session holds. */
export function refreshInterval(queries: QueryClient): number | false {
  const [session] = queries.getQueriesData<Session>({ queryKey: ["session"] }).flatMap(([, data]) => data ?? []);
  return session ? Math.min(session.refresh_seconds * 1000, LONGEST_MS) : false;
}
