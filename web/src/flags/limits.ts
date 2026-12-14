/** A flag's limits: the firmware and hardware its code works on, as the API has them, in
 * words, and as the rows of their form. */
import type { components } from "../api/schema";

export type Limits = components["schemas"]["Limits"];
type FirmwareLimit = components["schemas"]["FirmwareLimit"];

/** A row of the form: one version, or a range of which either end may be open. */
export interface Draft {
  kind: "exact" | "range";
  exact: string;
  min: string;
  max: string;
}

export const BLANK: Draft = { kind: "exact", exact: "", min: "", max: "" };

/** The API's type says a limit is either, which leaves TypeScript no field in common. */
const parts = (limit: FirmwareLimit) => limit as { exact?: string; min?: string; max?: string };

export function limitWords(limit: FirmwareLimit): string {
  const { exact, min, max } = parts(limit);
  if (exact !== undefined) return exact;
  if (min && max) return `${min} to ${max}`;
  return min ? `${min} and later` : `up to ${max}`;
}

export function draftOf(limit: FirmwareLimit): Draft {
  const { exact, min = "", max = "" } = parts(limit);
  return { kind: exact === undefined ? "range" : "exact", exact: exact ?? "", min, max };
}

/** What the form holds, or nothing while a row of it is empty. */
export function limitsOf(drafts: Draft[], hardware: string): Limits | undefined {
  const firmware: FirmwareLimit[] = [];
  for (const draft of drafts) {
    const [exact, min, max] = [draft.exact.trim(), draft.min.trim(), draft.max.trim()];
    if (draft.kind === "exact" ? !exact : !min && !max) return undefined;
    firmware.push(draft.kind === "exact" ? { exact } : { ...(min && { min }), ...(max && { max }) });
  }
  const revisions = hardware.split("\n").map((line) => line.trim()).filter(Boolean);
  return { firmware, hardware: [...new Set(revisions)] };
}

export const limited = ({ firmware = [], hardware = [] }: Limits) => firmware.length > 0 || hardware.length > 0;

/** Whether two say the same, in whatever order. */
export function sameLimits(one: Limits, other: Limits): boolean {
  const said = ({ firmware = [], hardware = [] }: Limits) =>
    JSON.stringify([firmware.map((limit) => JSON.stringify(draftOf(limit))).sort(), [...hardware].sort()]);
  return said(one) === said(other);
}
