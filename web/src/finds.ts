/** What the command palette finds by part of its name, in the order it shows them. An area
 * exports its own from its `find.ts` and adds it here. */
import { devices } from "./devices/find.ts";
import { flags } from "./flags/find.ts";
import { groups } from "./groups/find.ts";
import type { Find } from "./palette/find.ts";

export const FINDS: Find[] = [flags, devices, groups];
