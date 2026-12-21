import type { components } from "../api/schema";

export interface Field {
  on: components["schemas"]["FieldTarget"];
  name: string;
  /** Whether it holds a version, which conditions may compare. */
  version: boolean;
  /** Whether the device reports its value, and no operator sets it. */
  reported: boolean;
  /** Whether the connector sets its value at the device's check-in, and no operator does. */
  connector: boolean;
  /** Whether the project's field source, a plugin, sets its value at the device's check-in, and no operator does. */
  plugin: boolean;
  /** Whether a device with no value for it is kept off what a group of it turns off for some. */
  mustBeKnown: boolean;
  /** Whether a check-in that brings a value of it with no group makes the group `name=value`. */
  makesGroups: boolean;
  /** How many groups it may make, when it is held to some. */
  maxGroups?: number;
  /** The values it may take, in the order they are offered, when it lists them. */
  choices?: string[];
}

/** The project's fields, those of devices first, or only those `on` devices or flags. */
export const definitions = (defined: components["schemas"]["FieldDefinitions"], on?: Field["on"]): Field[] =>
  all(defined).filter((field) => on === undefined || field.on === on);

const all = ({
  device,
  flag,
  versions = [],
  reported = [],
  connector = [],
  plugin = [],
  must_be_known = [],
  makes_groups = {},
  choices = {},
}: components["schemas"]["FieldDefinitions"]): Field[] => [
  ...device.map(
    (name): Field => ({
      on: "device",
      name,
      version: versions.includes(name),
      reported: reported.includes(name),
      connector: connector.includes(name),
      plugin: plugin.includes(name),
      mustBeKnown: must_be_known.includes(name),
      makesGroups: name in makes_groups,
      maxGroups: makes_groups[name]?.max_groups,
      choices: choices.device?.[name],
    }),
  ),
  ...flag.map(
    (name): Field => ({
      on: "flag",
      name,
      version: false,
      reported: false,
      connector: false,
      plugin: false,
      mustBeKnown: false,
      makesGroups: false,
      choices: choices.flag?.[name],
    }),
  ),
];

/** The choices of each field on `on` that lists them, by name. */
export const choicesOn = (defined: components["schemas"]["FieldDefinitions"] | undefined, on: Field["on"]): Record<string, string[]> =>
  defined?.choices?.[on] ?? {};

/** The choices with the typed one added at the end, trimmed; as they were when it is empty or
 * one of them already. */
export const withChoice = (choices: string[], typed: string): string[] => {
  const choice = typed.trim();
  return choice === "" || choices.includes(choice) ? choices : [...choices, choice];
};

/** Who sets a field's values, in words. */
export const SETS: Record<Source, string> = { operators: "Operators", device: "The device", connector: "The connector", plugin: "A plugin" };

/** What groups the field makes, in words. */
export const groupsMade = ({ makesGroups, maxGroups }: Field): string =>
  !makesGroups ? "No" : maxGroups === undefined ? "One for each value" : `One for each value, up to ${maxGroups}`;

/** Who sets a field's values, as a form holds it. */
export type Source = "operators" | "device" | "connector" | "plugin";

/** Whether a field makes groups, and how many, as a form holds them. */
export interface Making {
  makes: "none" | "each";
  /** The most it may make, as typed; empty for no limit. */
  max: string;
}

/** A field as the form that creates or edits it holds it. */
export interface Draft {
  name: string;
  type: "text" | "version";
  source: Source;
  /** Not picked yet for a field the connector or a plugin comes to set: either answer is wrong for some fields. */
  known: "optional" | "required" | undefined;
  groups: Making;
  choices: string[];
}

export const NEW: Draft = { name: "", type: "text", source: "operators", known: "optional", groups: { makes: "none", max: "" }, choices: [] };

export const sourceOf = ({ reported, connector, plugin }: Field): Source => (reported ? "device" : connector ? "connector" : plugin ? "plugin" : "operators");

/** The field as a form starts from it. */
export const draftOf = (field: Field): Draft => ({
  name: field.name,
  type: field.version ? "version" : "text",
  source: sourceOf(field),
  known: field.mustBeKnown ? "required" : "optional",
  groups: { makes: field.makesGroups ? "each" : "none", max: field.maxGroups?.toString() ?? "" },
  choices: field.choices ?? [],
});

/** Whether the connector or a plugin sets the values, so that they can make groups. */
export const supplied = (source: Source): boolean => source === "connector" || source === "plugin";

/** Why the typed limit can't be one, or false. */
export const wrongMax = (max: string): string | false => max.trim() !== "" && !/^[1-9][0-9]*$/.test(max.trim()) && "Give a whole number from 1, or leave it empty for no limit";

/** Every part of the field the draft says, as the API takes it. What its source can't have is left off. */
const parts = ({ name, type, source, known, groups, choices }: Draft) => {
  const makes = supplied(source) && groups.makes === "each";
  return {
    name: name.trim(),
    version: type === "version",
    reported: source === "device",
    connector: source === "connector",
    plugin: source === "plugin",
    must_be_known: known === "required",
    makes_groups: makes,
    max_groups: makes && groups.max.trim() !== "" ? Number(groups.max.trim()) : null,
    choices: source === "operators" ? choices : [],
  };
};

/** The definition the draft makes. */
export const creation = (on: Field["on"], draft: Draft): components["schemas"]["FieldEdit"] & { on: Field["on"]; name: string; max_groups?: number } => {
  const { max_groups: max, choices, makes_groups: makes, ...rest } = parts(draft);
  return { on, ...rest, ...(makes ? { makes_groups: true } : {}), ...(max !== null ? { max_groups: max } : {}), ...(choices.length ? { choices } : {}) };
};

/** The field as it was read, in the terms of an edit's `was`, so an edit made from it is
 * refused once someone else has changed it. */
export const readOf = (field: Field): components["schemas"]["FieldEdit"] => ({
  version: field.version,
  reported: field.reported,
  connector: field.connector,
  plugin: field.plugin,
  must_be_known: field.mustBeKnown,
  makes_groups: field.makesGroups,
  max_groups: field.maxGroups ?? null,
  choices: field.choices ?? [],
});

/** What the draft changes of the field, or nothing when it changes none. */
export const edited = (field: Field, draft: Draft): components["schemas"]["FieldEdit"] | undefined => {
  const [before, after] = [parts(draftOf(field)), parts(draft)];
  const same = (key: string) => JSON.stringify(before[key as keyof typeof before]) === JSON.stringify(after[key as keyof typeof after]);
  const edit: components["schemas"]["FieldEdit"] = Object.fromEntries(Object.entries(after).filter(([key]) => !same(key)));
  // The API asks whether a field must be known when the connector or a plugin comes to set it.
  if (supplied(draft.source) && !supplied(sourceOf(field))) edit.must_be_known = after.must_be_known;
  // A field that makes no groups has no limit to take off.
  if (!after.makes_groups) delete edit.max_groups;
  return Object.keys(edit).length ? edit : undefined;
};
