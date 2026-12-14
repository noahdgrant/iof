/** A flag is active, or closed with an outcome: kept or dropped (design/lifecycle.md).
 *
 * TEMPORARY: the server does not have these states yet. Until it does, this module stands
 * them on the states it has, and nothing else in the application names those:
 * `made_default` is closed as kept, `retired` closed as dropped, and `active` and
 * `deprecated` are active. The server cannot reopen a `retired` flag, and it does not turn
 * a `made_default` one on for every device as closing as kept will. Delete the mapping
 * when the server has `active`, `kept` and `dropped`. */
import type { components } from "../api/schema";

type ServerState = components["schemas"]["FlagState"];

export type Lifecycle = "active" | "kept" | "dropped";
export type Outcome = Exclude<Lifecycle, "active">;

export function lifecycleOf(state: ServerState | string): Lifecycle {
  return state === "made_default" ? "kept" : state === "retired" ? "dropped" : "active";
}

export const CLOSED = { kept: "Closed: kept", dropped: "Closed: dropped" } as const;

/** What a device on firmware that still has the flag's check gets from a closed flag. */
export const olderGets = (outcome: Outcome, killed = false) =>
  outcome === "dropped" || killed ? "Older firmware gets it off" : "Older firmware gets it on";

/** The body of `PUT /v1/flags/{name}/state` that closes a flag. Closing is never refused
 * for devices that still declare the flag, hence `force`. */
export const closeBody = (outcome: Outcome) =>
  outcome === "kept" ? ({ state: "made_default" } as const) : ({ state: "retired", force: true } as const);

export const REOPEN_BODY = { state: "active" } as const;

export const canReopen = (outcome: Outcome) => outcome === "kept";

/** The server's state for the list to filter by. It takes one, so deprecated flags, which
 * count as active, are left out of the active ones until the server has these states. */
export const serverState = (lifecycle: Lifecycle) =>
  (({ active: "active", kept: "made_default", dropped: "retired" }) as const)[lifecycle];

/** A move between two of the server's states, as the history says it. */
export function moved(from: string | undefined, to: string): string {
  const now = lifecycleOf(to);
  if (now !== "active") return `closed it as ${now}`;
  return from !== undefined && lifecycleOf(from) !== "active" ? "reopened it" : "left it active";
}
