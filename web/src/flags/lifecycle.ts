/** A flag is active, or closed with an outcome: kept or dropped (design/lifecycle.md). */
import type { components } from "../api/schema";

export type Lifecycle = components["schemas"]["FlagState"];
export type Outcome = Exclude<Lifecycle, "active">;

export const CLOSED = { kept: "Closed: kept", dropped: "Closed: dropped" } as const;

/** What a device on firmware that still has the flag's check gets from a closed flag. */
export const olderGets = (outcome: Outcome, disabled = false) =>
  outcome === "dropped" || disabled ? "Older firmware gets it off" : "Older firmware gets it on";
