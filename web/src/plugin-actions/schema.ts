/** A plugin action's form and result, made from the JSON Schemas it describes its input and
 * result with, in the subset plugins use (design/plugins.md). Nothing here knows any plugin:
 * the fields come from the schema alone. */

/** One schema of the subset. `{}` is any JSON. */
export interface Schema {
  type?: "object" | "string" | "integer" | "number" | "boolean" | "array";
  enum?: (string | number)[];
  properties?: Record<string, Schema>;
  required?: string[];
  items?: Schema;
  title?: string;
  description?: string;
  default?: unknown;
  format?: string;
  "iof-choices"?: Choices;
}

/** Where a string's choices come from: a reading action of the same plugin, which takes no
 * input, and in its answer the array `list` of objects, each with its `value` and `label`. */
export interface Choices {
  action: string;
  list: string;
  value: string;
  label: string;
}

/** The kind of input a field takes. */
export type Field =
  | { kind: "text" | "flag" | "group" | "json" | "boolean" }
  | { kind: "integer" | "number" }
  | { kind: "choice"; options: (string | number)[] }
  | { kind: "choices"; from: Choices }
  | { kind: "list"; item: Field; itemDefault: Draft }
  | { kind: "object"; fields: Named[] };

/** A field under its name in an object, with its label, its help and its default. */
export interface Named {
  name: string;
  label: string;
  help: string | undefined;
  required: boolean;
  /** Whether a boolean with no default is sent unchecked too. */
  defaulted: boolean;
  field: Field;
  initial: Draft;
}

/** What a field holds as typed: text for text, numbers, choices and JSON; a box's state for a
 * boolean; each item for a list; each field for an object. */
export type Draft = string | boolean | Draft[] | { [name: string]: Draft };

const isObject = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null && !Array.isArray(value);

/** The field a schema makes. */
export function fieldOf(schema: Schema): Field {
  if (schema.enum && schema.enum.length > 0) return { kind: "choice", options: schema.enum };
  switch (schema.type) {
    case "string":
      if (schema["iof-choices"]) return { kind: "choices", from: schema["iof-choices"] };
      return { kind: schema.format === "iof-flag" ? "flag" : schema.format === "iof-group" ? "group" : "text" };
    case "integer":
    case "number":
      return { kind: schema.type };
    case "boolean":
      return { kind: "boolean" };
    case "array": {
      const item = schema.items ?? {};
      return { kind: "list", item: fieldOf(item), itemDefault: initialOf(fieldOf(item), undefined) };
    }
    case "object":
      // One that names no property may hold any, so it is typed as JSON.
      return schema.properties && Object.keys(schema.properties).length > 0 ? { kind: "object", fields: namedOf(schema) } : { kind: "json" };
    default:
      return { kind: "json" };
  }
}

/** What a field holds before anything is typed: its default, or nothing. */
function initialOf(field: Field, given: unknown): Draft {
  switch (field.kind) {
    case "boolean":
      return given === true;
    case "list":
      return Array.isArray(given) ? given.map((each) => initialOf(field.item, each)) : [];
    case "object":
      return Object.fromEntries(
        field.fields.map((each) => [each.name, isObject(given) && given[each.name] !== undefined ? initialOf(each.field, given[each.name]) : each.initial]),
      );
    case "json":
      return given === undefined ? "" : JSON.stringify(given, null, 2);
    default:
      return given === undefined || given === null ? "" : String(given);
  }
}

/** The fields of an object's schema, in the order it names them. */
function namedOf(schema: Schema): Named[] {
  const required = new Set(schema.required ?? []);
  return Object.entries(schema.properties ?? {}).map(([name, each]) => {
    const field = fieldOf(each);
    return {
      name,
      label: each.title ?? name,
      help: each.description,
      required: required.has(name),
      defaulted: each.default !== undefined,
      field,
      initial: initialOf(field, each.default),
    };
  });
}

/** Where an action is offered. */
export type Placement = "project" | "flag";

/** The fields of an action's form. On a flag's page its `flag` is that flag, and no field. */
export function formOf(input: Schema, placement: Placement): Named[] {
  const fields = namedOf(input);
  return placement === "flag" ? fields.filter(({ name }) => name !== "flag") : fields;
}

/** A plugin's attachment as one field of a form, under the title the plugin declares, starting
 * from the value it has, if any. Left blank, nothing is attached. */
export function attachmentOf(name: string, title: string, schema: Schema, value: unknown): Named {
  const field = fieldOf(schema);
  return { name, label: title, help: schema.description, required: false, defaulted: false, field, initial: initialOf(field, value) };
}

/** An attachment's value as its form holds it: none where it is left blank, and what is wrong
 * with what is typed. */
export const attachedOf = (named: Named, draft: Draft | undefined): { value?: unknown; wrong: string[] } => valueOf(named, draft);

/** What each field of a form holds before anything is typed. */
export const draftOf = (fields: Named[]): Record<string, Draft> => Object.fromEntries(fields.map(({ name, initial }) => [name, initial]));

/** A value of a field, or nothing where it is left out, and what is wrong with what is typed. */
interface Taken {
  value?: unknown;
  wrong: string[];
}

const WHOLE = /^-?\d+$/;

/** Whether anything is typed, ticked or added in a draft. */
const filled = (draft: Draft): boolean =>
  typeof draft === "string"
    ? draft.trim() !== ""
    : typeof draft === "boolean"
      ? draft
      : Array.isArray(draft)
        ? draft.length > 0
        : Object.values(draft).some(filled);

function valueOf(named: Pick<Named, "label" | "required" | "defaulted" | "field">, draft: Draft | undefined): Taken {
  const { label, required, defaulted, field } = named;
  const missing = (): Taken => ({ wrong: required ? [`${label} needs a value.`] : [] });
  switch (field.kind) {
    case "boolean":
      // A box left unticked says no only where no would be sent anyway.
      return draft === true || required || defaulted ? { value: draft === true, wrong: [] } : { wrong: [] };
    case "list": {
      const items = Array.isArray(draft) ? draft : [];
      if (items.length === 0) return required ? { value: [], wrong: [] } : { wrong: [] };
      const taken = items.map((item, at) => valueOf({ label: `${label} ${at + 1}`, required: true, defaulted: true, field: field.item }, item));
      return { value: taken.map(({ value }) => value), wrong: taken.flatMap(({ wrong }) => wrong) };
    }
    case "object": {
      const typed = isObject(draft) ? draft : {};
      const taken = field.fields.map((each) => [each.name, valueOf(each, typed[each.name])] as const);
      const value = Object.fromEntries(taken.filter(([, { value }]) => value !== undefined).map(([name, { value }]) => [name, value]));
      // One left blank and not required is left out whole.
      if (!required && !filled(typed)) return { wrong: [] };
      return { value, wrong: taken.flatMap(([, { wrong }]) => wrong) };
    }
    default:
      break;
  }
  const text = typeof draft === "string" ? draft.trim() : "";
  if (text === "") return missing();
  switch (field.kind) {
    case "integer":
      return WHOLE.test(text) ? { value: Number(text), wrong: [] } : { wrong: [`${label} must be a whole number.`] };
    case "number": {
      const number = Number(text);
      return Number.isFinite(number) ? { value: number, wrong: [] } : { wrong: [`${label} must be a number.`] };
    }
    case "choice":
      return { value: field.options.find((option) => String(option) === text) ?? text, wrong: [] };
    case "json":
      try {
        return { value: JSON.parse(text), wrong: [] };
      } catch {
        return { wrong: [`${label} is not JSON.`] };
      }
    default:
      return { value: text, wrong: [] };
  }
}

/** The body a form sends, with only what is filled in, or what is wrong with it. `flag` is the
 * flag of the page the form is on. */
export function bodyOf(fields: Named[], draft: Record<string, Draft>, flag?: string): { body: Record<string, unknown>; wrong: string[] } {
  const taken = valueOf({ label: "", required: true, defaulted: false, field: { kind: "object", fields } }, draft);
  const body = (taken.value ?? {}) as Record<string, unknown>;
  return { body: flag === undefined ? body : { flag, ...body }, wrong: taken.wrong };
}

/** How a result is shown: words, facts under their labels, a table, a list, or JSON. */
export type View =
  | { kind: "plain"; text: string }
  | { kind: "facts"; facts: { label: string; view: View }[] }
  | { kind: "table"; columns: string[]; rows: View[][] }
  | { kind: "list"; items: string[] }
  | { kind: "json"; text: string };

const scalar = (value: unknown): value is string | number | boolean | null => value === null || ["string", "number", "boolean"].includes(typeof value);

function words(value: string | number | boolean | null): string {
  if (value === null) return "None";
  if (typeof value === "boolean") return value ? "Yes" : "No";
  return String(value);
}

/** The keys of an object as its schema orders them, then any it does not name. */
function keysOf(schema: Schema, values: Record<string, unknown>[]): string[] {
  const named = Object.keys(schema.properties ?? {});
  const others = values.flatMap((value) => Object.keys(value)).filter((key) => !named.includes(key));
  return [...new Set([...named.filter((key) => values.some((value) => value[key] !== undefined)), ...others])];
}

const labelOf = (schema: Schema, key: string) => schema.properties?.[key]?.title ?? key;

/** How a value is shown in a table's cell, where there is no room for facts or tables. */
function cellOf(value: unknown): View {
  if (value === undefined) return { kind: "plain", text: "" };
  if (scalar(value)) return { kind: "plain", text: words(value) };
  if (Array.isArray(value) && value.every((each) => scalar(each))) return { kind: "plain", text: value.map(words).join(", ") };
  return { kind: "json", text: JSON.stringify(value) };
}

/** How a result is shown, by its schema's labels and order where it has them. */
export function viewOf(schema: Schema, value: unknown): View {
  if (scalar(value)) return { kind: "plain", text: words(value) };
  if (Array.isArray(value)) {
    if (value.length === 0) return { kind: "plain", text: "None" };
    if (value.every((each) => scalar(each))) return { kind: "list", items: value.map(words) };
    if (value.every(isObject)) {
      const item = schema.items ?? {};
      const keys = keysOf(item, value);
      return { kind: "table", columns: keys.map((key) => labelOf(item, key)), rows: value.map((row) => keys.map((key) => cellOf(row[key]))) };
    }
  }
  if (isObject(value)) {
    const keys = keysOf(schema, [value]);
    if (keys.length === 0) return { kind: "plain", text: "Nothing" };
    return { kind: "facts", facts: keys.map((key) => ({ label: labelOf(schema, key), view: viewOf(schema.properties?.[key] ?? {}, value[key]) })) };
  }
  return { kind: "json", text: JSON.stringify(value, null, 2) };
}
