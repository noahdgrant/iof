/** What the command palette finds by part of its name, in the order it shows them. An area
 * exports its own from its `find.ts` and adds it here. */
import { keys, people } from "./access/find.ts";
import { devices } from "./devices/find.ts";
import { flags } from "./flags/find.ts";
import { groups } from "./groups/find.ts";
import { decisionHooks } from "./hooks/find.ts";
import type { Find } from "./palette/find.ts";
import { teams } from "./teams/find.ts";

export const FINDS: Find[] = [flags, devices, groups, teams, people, keys, decisionHooks];
