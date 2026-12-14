/** The conditions that define a group by its devices' fields (design/fields.md). */
import type { components } from "../api/schema";

export type Group = components["schemas"]["GroupDetail"];
export type Condition = components["schemas"]["Condition"];
export type Op = Condition["op"];

/** The device's firmware version, which a condition takes beside the custom fields. */
export const FIRMWARE = "firmware.version";

/** Each test of a condition, as its form offers it. */
export const OPS: Record<Op, string> = {
  equals: "is",
  not_equals: "is not",
  in: "is one of",
  not_in: "is none of",
  at_least: "is at least",
  below: "is below",
  range: "is in the range",
};

const VERSION_OPS: Op[] = ["at_least", "below", "range"];
const TEXT_OPS: Op[] = ["equals", "not_equals", "in", "not_in"];

/** The tests a field takes: only a version is compared, and firmware is only compared. */
export function opsOf(field: string, versions: string[]): Op[] {
  if (field === FIRMWARE) return VERSION_OPS;
  return versions.includes(field) ? [...TEXT_OPS, ...VERSION_OPS] : TEXT_OPS;
}

/** The group's conditions, whichever way the API gives them. A group that lists its devices
 * has none. */
export const conditionsOf = ({ match = {}, conditions = [] }: Partial<Group>): Condition[] => [
  ...Object.entries(match).map(([field, value]): Condition => ({ field, op: "equals", value })),
  ...conditions,
];

export function conditionWords({ field, op, value, values, min, max }: Condition): string {
  const name = field === FIRMWARE ? "firmware" : field;
  if (op === "in" || op === "not_in") return `${name} ${OPS[op]} ${values?.join(", ")}`;
  if (op === "range") return `${name} is from ${min} to ${max}`;
  return `${name} ${OPS[op]} ${value}`;
}

/** A condition as its form holds it: `value` is a list's values, with commas between. */
export interface Draft {
  field: string;
  op: Op;
  value: string;
  max: string;
}

export const draftOf = ({ field, op, value, values, min, max }: Condition): Draft => ({
  field,
  op,
  value: values?.join(", ") ?? value ?? min ?? "",
  max: max ?? "",
});

/** The condition a form holds, or nothing while a part of it is missing. */
export function conditionOf({ field, op, value, max }: Draft): Condition | undefined {
  if (field === "") return undefined;
  if (op === "in" || op === "not_in") {
    const values = value.split(",").map((each) => each.trim()).filter(Boolean);
    return values.length > 0 ? { field, op, values } : undefined;
  }
  if (op === "range") return value && max ? { field, op, min: value, max } : undefined;
  return value ? { field, op, value } : undefined;
}

/** The device IDs of a box that takes one a line, each once. */
export const idsIn = (typed: string) => [...new Set(typed.split("\n").map((line) => line.trim()).filter(Boolean))];
