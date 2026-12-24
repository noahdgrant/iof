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
  starts_with: "starts with",
  at_least: "is at least",
  below: "is below",
  range: "is in the range",
};

const VERSION_OPS: Op[] = ["at_least", "below", "range"];
const TEXT_OPS: Op[] = ["equals", "not_equals", "in", "not_in", "starts_with"];

/** Whether the test is against a list of values, which its form takes with commas between. */
export const listed = (op: Op): boolean => op === "in" || op === "not_in" || op === "starts_with";

/** Whether the test is against whole values, so a field's choices are what it can be against. */
export const picks = (op: Op): boolean => op === "equals" || op === "not_equals" || op === "in" || op === "not_in";

/** Whether a list can hold the value: the API refuses one with a comma or a space at either end. */
export const listable = (value: string): boolean => !value.includes(",") && value.trim() === value;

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
  // "or" between prefixes would read as the "or" between a group's conditions.
  if (op === "starts_with" && values && values.length > 1) return `${name} starts with one of ${values.join(", ")}`;
  if (listed(op)) return `${name} ${OPS[op]} ${values?.join(", ")}`;
  if (op === "range") return `${name} is from ${min} to ${max}`;
  return `${name} ${OPS[op]} ${value}`;
}

/** What stands between a condition's field and what it is against, on one line. */
const SIGNS: Record<Op, string> = {
  equals: "=",
  not_equals: "!=",
  in: " in ",
  not_in: " not in ",
  starts_with: "^=",
  at_least: ">=",
  below: "<",
  range: " range ",
};

/** The one line that says the condition, as the list of devices is asked by it. */
export function lineOf({ field, op, value, values, min, max }: Condition): string {
  const against = listed(op) ? values?.join(",") : op === "range" ? `${min}..${max}` : value;
  return `${field}${SIGNS[op]}${against}`;
}

/** The condition a line says, or nothing where it says none. The server has the last word. */
export function conditionIn(line: string): Condition | undefined {
  const field = /^[A-Za-z0-9_.-]+/.exec(line)?.[0];
  const rest = line.slice(field?.length);
  const op = (Object.keys(SIGNS) as Op[]).find((each) => rest.startsWith(SIGNS[each]));
  if (field === undefined || op === undefined) return undefined;
  const against = rest.slice(SIGNS[op].length);
  if (op !== "range") return conditionOf({ field, op, value: against, max: "" });
  const [min = "", max = ""] = against.split("..");
  return conditionOf({ field, op, value: min, max });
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

/** The values of a list as its form holds them. */
export const valuesOf = ({ value }: Pick<Draft, "value">): string[] =>
  value
    .split(",")
    .map((each) => each.trim())
    .filter(Boolean);

/** The condition a form holds, or nothing while a part of it is missing. */
export function conditionOf({ field, op, value, max }: Draft): Condition | undefined {
  if (field === "") return undefined;
  if (listed(op)) {
    const values = valuesOf({ value });
    return values.length > 0 ? { field, op, values } : undefined;
  }
  if (op === "range") return value && max ? { field, op, min: value, max } : undefined;
  return value ? { field, op, value } : undefined;
}
